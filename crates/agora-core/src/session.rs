//! One open conversation: push-to-talk, typed messages, streaming replies spoken sentence by sentence, interrupting,
//! mute and retry, or always-on listening (I just talk; talking over a persona interrupts it). A call can have several
//! personas: in each of my turns, the ones I name (or, if I name nobody, the
//! ones a moderator picks) answer one after another; the next one's reply is prepared while the current one speaks.
//! All state lives in one task; the UI sends commands and gets events.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use tokio::sync::mpsc;

use crate::address;
use crate::audio::{AudioIn, AudioOut, Heard, Listener};
use crate::factory::SpeechEngines;
use crate::llm::request::role_summary;
use crate::llm::{ChatRequest, Completion, LlmClient, LlmError, LlmEvent, Moderator, ModeratorRequest};
use crate::model::{ConversationId, Message, NewMessage, Persona, PersonaId, Role};
use crate::settings::Settings;
use crate::speech::{SentenceSplitter, SpeechEvent, SpeechJob};
use crate::store::Store;
use crate::stt;

/// Everything a session needs, shared by all sessions of the app.
pub struct Services {
    pub store: Arc<Mutex<Store>>,
    pub llm: Arc<dyn LlmClient>,
    pub moderator: Arc<dyn Moderator>,
    pub engines: Arc<dyn SpeechEngines>,
    pub audio_in: Arc<dyn AudioIn>,
    pub audio_out: Arc<dyn AudioOut>,
    /// Always-on microphone.
    pub listener: Arc<dyn Listener>,
    /// Where per-turn latency lines are appended (None: not logged to a file).
    pub latency_log: Option<std::path::PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnState {
    Idle,
    Recording,
    Transcribing,
    /// Deciding who answers (group calls when I named nobody).
    Choosing,
    /// Waiting for this persona's reply (or still generating while muted).
    Thinking(PersonaId),
    Speaking(PersonaId),
}

/// Timings of one turn, from releasing the talk button (or sending a typed message), for the first speaker.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Latency {
    pub transcription: Option<Duration>,
    pub first_text: Option<Duration>,
    pub first_audio: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    State(TurnState),
    /// My message, as stored.
    UserMessage(Message),
    /// More of a persona's reply text.
    AssistantDelta { persona: PersonaId, text: String },
    /// A persona's reply as stored (complete, or cut off by me).
    AssistantDone(Message),
    Error { message: String, retryable: bool },
    /// Speech recognition heard nothing usable.
    NothingHeard,
    Latency(Latency),
    /// Words the voice had to spell out (add them in Preferences → Pronunciations).
    Spelled(Vec<String>),
    /// Always-on listening is now on or off (off also when the microphone could not be opened).
    Listening(bool),
}

enum Msg {
    /// The Session handle was dropped (the call ended).
    Close,
    TalkPressed,
    TalkReleased,
    SendText(String),
    Interrupt,
    SetMuted(bool),
    Retry,
    Listen(bool),
    /// From the always-on microphone (`generation` tells apart listening sessions).
    Heard { generation: u64, heard: Heard },
    /// `from_listener`: an always-on recording (may be the personas' echo).
    Transcribed { turn: u64, result: Result<String, String>, from_listener: bool },
    /// The moderator picked a speaker (`Some`) or finished (`None`).
    Picked { turn: u64, persona: Option<PersonaId> },
    LlmDelta { turn: u64, reply: usize, text: String },
    LlmDone { turn: u64, reply: usize, completion: Completion },
    LlmFailed { turn: u64, reply: usize, error: LlmError },
    Speech { turn: u64, reply: usize, event: SpeechEvent },
}

/// Handle to a running session. Dropping it stops the session (and any reply in progress).
pub struct Session {
    tx: mpsc::UnboundedSender<Msg>,
}

impl Session {
    /// Starts a session for `conversation` on the current tokio runtime.
    pub fn start(
        services: Arc<Services>,
        conversation: ConversationId,
        on_event: impl Fn(SessionEvent) + Send + Sync + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let actor = Actor {
            services,
            conversation,
            on_event: Arc::new(on_event),
            tx: tx.clone(),
            turn_id: 0,
            state: TurnState::Idle,
            recording: false,
            turn: None,
            retry: None,
            listening: false,
            listen_gen: 0,
            user_talking: false,
            deferred: false,
            recent_spoken: String::new(),
            t0: None,
            latency: Latency::default(),
        };
        tokio::spawn(actor.run(rx));
        Self { tx }
    }

    pub fn talk_pressed(&self) {
        let _ = self.tx.send(Msg::TalkPressed);
    }
    pub fn talk_released(&self) {
        let _ = self.tx.send(Msg::TalkReleased);
    }
    pub fn send_text(&self, text: &str) {
        let _ = self.tx.send(Msg::SendText(text.into()));
    }
    pub fn interrupt(&self) {
        let _ = self.tx.send(Msg::Interrupt);
    }
    pub fn set_muted(&self, muted: bool) {
        let _ = self.tx.send(Msg::SetMuted(muted));
    }
    /// Always-on listening on or off (push-to-talk keeps working either way).
    pub fn listen(&self, on: bool) {
        let _ = self.tx.send(Msg::Listen(on));
    }
    /// Asks again after an error (my last message is still stored).
    pub fn retry(&self) {
        let _ = self.tx.send(Msg::Retry);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Close);
    }
}

/// One persona's reply in progress.
struct Reply {
    persona: Persona,
    task: tokio::task::JoinHandle<()>,
    speech: Option<Arc<SpeechJob>>,
    splitter: SentenceSplitter,
    /// Text received so far.
    text: String,
    completion: Option<Completion>,
    speech_done: bool,
    /// Its audio has been queued (it is, or will be next, the one speaking).
    audible: bool,
}

/// My current turn: who answers, and the replies under way.
struct Turn {
    id: u64,
    call: Vec<Persona>,
    /// Stored history when the turn began (ends with my message).
    history: Vec<Message>,
    /// Chosen speakers not started yet.
    queue: VecDeque<PersonaId>,
    /// The moderator is still naming speakers.
    choosing: bool,
    moderator: Option<tokio::task::JoinHandle<()>>,
    /// Replies by start order; index = reply number. Finished ones become None once stored.
    replies: Vec<Option<Reply>>,
    /// Index of the reply whose turn it is to be heard (and stored).
    front: usize,
    /// Complete answers given earlier in this turn, for the next speakers' requests.
    answered: Vec<(PersonaId, String)>,
}

impl Turn {
    fn front(&mut self) -> Option<&mut Reply> {
        self.replies.get_mut(self.front).and_then(Option::as_mut)
    }
    fn is_finished(&self) -> bool {
        !self.choosing && self.queue.is_empty() && self.replies.iter().all(Option::is_none)
    }
}

struct Actor {
    services: Arc<Services>,
    conversation: ConversationId,
    on_event: Arc<dyn Fn(SessionEvent) + Send + Sync>,
    tx: mpsc::UnboundedSender<Msg>,
    /// Increases with every recording or turn; messages from older ones are ignored.
    turn_id: u64,
    state: TurnState,
    recording: bool,
    turn: Option<Turn>,
    /// Speakers still owed an answer after a failed turn: Retry asks them.
    retry: Option<Vec<PersonaId>>,
    /// The always-on microphone is open.
    listening: bool,
    listen_gen: u64,
    /// I'm talking right now (always-on): replies wait until I pause.
    user_talking: bool,
    /// My message is stored but its turn waits for me to finish talking.
    deferred: bool,
    /// What the personas said lately, to recognise their voice coming back through the microphone.
    recent_spoken: String,
    /// When I released the talk button or sent text.
    t0: Option<Instant>,
    latency: Latency,
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        // The actor holds senders itself (for its own tasks, the listener), so the channel never closes on its own:
        // the Session handle sends Close when dropped.
        while let Some(msg) = rx.recv().await {
            if matches!(msg, Msg::Close) {
                break;
            }
            self.handle(msg);
        }
        // The call ended: stop whatever is going on, keeping what was heard; close the microphone.
        self.interrupt_turn();
        if self.recording {
            let _ = self.services.audio_in.stop();
        }
        if self.listening {
            self.services.listener.stop();
        }
    }

    fn emit(&self, e: SessionEvent) {
        (self.on_event)(e);
    }

    fn set_state(&mut self, s: TurnState) {
        if self.state != s {
            self.state = s;
            self.emit(SessionEvent::State(s));
        }
    }

    fn error(&mut self, message: String, retryable: bool) {
        self.emit(SessionEvent::Error { message, retryable });
        if self.turn.is_none() {
            self.set_idle();
        }
    }

    /// Nothing to do: idle, or hearing me if I'm talking (always-on).
    fn set_idle(&mut self) {
        self.set_state(if self.user_talking { TurnState::Recording } else { TurnState::Idle });
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.services.store.lock().unwrap()).unwrap_or_default()
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::TalkPressed => self.talk_pressed(),
            Msg::TalkReleased => self.talk_released(),
            Msg::SendText(text) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    return;
                }
                self.interrupt_turn();
                self.t0 = Some(Instant::now());
                self.latency = Latency::default();
                self.submit(&text);
            }
            Msg::Interrupt => {
                self.interrupt_turn();
                self.set_idle();
            }
            Msg::SetMuted(m) => self.set_muted(m),
            Msg::Listen(on) => self.listen(on),
            Msg::Heard { generation, heard } if generation == self.listen_gen && self.listening => self.heard(heard),
            Msg::Retry => {
                if self.turn.is_none() && !self.recording {
                    self.t0 = Some(Instant::now());
                    self.latency = Latency::default();
                    let speakers = self.retry.take();
                    self.start_turn(speakers);
                }
            }
            Msg::Transcribed { turn, result, from_listener } if turn == self.turn_id => self.transcribed(result, from_listener),
            Msg::Picked { turn, persona } if self.is_current(turn) => self.picked(persona),
            Msg::LlmDelta { turn, reply, text } if self.is_current(turn) => self.delta(reply, &text),
            Msg::LlmDone { turn, reply, completion } if self.is_current(turn) => self.reply_done(reply, completion),
            Msg::LlmFailed { turn, reply, error } if self.is_current(turn) => self.reply_failed(reply, error),
            Msg::Speech { turn, reply, event } if self.is_current(turn) => self.speech_event(reply, event),
            _ => {} // from an older turn
        }
    }

    fn is_current(&self, turn: u64) -> bool {
        self.turn.as_ref().is_some_and(|t| t.id == turn)
    }

    fn talk_pressed(&mut self) {
        if self.recording {
            return;
        }
        self.interrupt_turn();
        self.turn_id += 1; // a transcription still running for an earlier recording is now stale
        let audio_in = self.services.audio_in.clone();
        match tokio::task::block_in_place(|| audio_in.start()) {
            Ok(()) => {
                self.recording = true;
                self.set_state(TurnState::Recording);
            }
            Err(e) => self.error(e.to_string(), false),
        }
    }

    fn talk_released(&mut self) {
        if !self.recording {
            return;
        }
        self.recording = false;
        self.t0 = Some(Instant::now());
        self.latency = Latency::default();
        let audio_in = self.services.audio_in.clone();
        let audio = match tokio::task::block_in_place(|| audio_in.stop()) {
            Ok(a) => a,
            Err(e) => return self.error(e.to_string(), false),
        };
        self.transcribe(audio, false);
    }

    /// Starts transcribing a recording (push-to-talk, or a stretch of speech from the always-on microphone).
    fn transcribe(&mut self, audio: Vec<f32>, from_listener: bool) {
        // Less than a quarter second (an accidental tap), or near-silence: Whisper tends to "hear" phrases like
        // "Thank you." in silence, so don't transcribe it.
        if audio.len() < stt::SAMPLE_RATE as usize / 4 || stt::is_silent(&audio) {
            return self.nothing_heard(!from_listener);
        }
        self.set_state(TurnState::Transcribing);
        let engine = match self.services.engines.stt(&self.settings().stt_model) {
            Ok(e) => e,
            Err(e) => return self.error(e.to_string(), false),
        };
        let hint = stt::hint_from_topic_words(
            &self.call().iter().map(|p| p.topic_words.as_str()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", "),
        );
        let (tx, turn) = (self.tx.clone(), self.turn_id);
        tokio::task::spawn_blocking(move || {
            let result = engine.transcribe(&audio, &hint).map_err(|e| e.to_string());
            let _ = tx.send(Msg::Transcribed { turn, result, from_listener });
        });
    }

    fn transcribed(&mut self, result: Result<String, String>, from_listener: bool) {
        self.latency.transcription = self.t0.map(|t| t.elapsed());
        match result {
            Ok(text) if from_listener && is_echo(&text, &self.recent_spoken) => self.nothing_heard(false),
            Ok(text) if is_speech(&text) => self.submit(text.trim()),
            Ok(_) => self.nothing_heard(!from_listener),
            Err(e) => self.error(e, false),
        }
    }

    /// A recording had nothing to send (`tell`: say so; always-on stays quiet about noise). A message waiting for
    /// me to finish talking gets its answer now.
    fn nothing_heard(&mut self, tell: bool) {
        if tell {
            self.emit(SessionEvent::NothingHeard);
        }
        if self.deferred && !self.user_talking {
            self.deferred = false;
            return self.start_turn(None);
        }
        if self.turn.is_none() {
            self.set_idle();
        }
    }

    fn listen(&mut self, on: bool) {
        if on == self.listening {
            return self.emit(SessionEvent::Listening(on));
        }
        self.listen_gen += 1;
        self.user_talking = false;
        if on {
            let (tx, generation) = (self.tx.clone(), self.listen_gen);
            let listener = self.services.listener.clone();
            let started = tokio::task::block_in_place(|| {
                listener.start(Box::new(move |heard| {
                    let _ = tx.send(Msg::Heard { generation, heard });
                }))
            });
            match started {
                Ok(()) => self.listening = true,
                Err(e) => self.emit(SessionEvent::Error { message: format!("Can't listen: {e}"), retryable: false }),
            }
        } else {
            let listener = self.services.listener.clone();
            tokio::task::block_in_place(|| listener.stop());
            self.listening = false;
            if self.deferred {
                self.deferred = false;
                self.start_turn(None);
            } else if self.turn.is_none() && self.state == TurnState::Recording && !self.recording {
                self.set_state(TurnState::Idle);
            }
        }
        self.emit(SessionEvent::Listening(self.listening));
    }

    /// The always-on microphone heard me start talking, or finish a stretch of speech.
    fn heard(&mut self, heard: Heard) {
        if self.recording {
            return; // push-to-talk is held: that recording wins
        }
        match heard {
            Heard::Started => {
                self.user_talking = true;
                self.interrupt_turn(); // talking over a persona stops it, as in a real call
                self.set_state(TurnState::Recording);
            }
            Heard::Speech(audio) => {
                self.user_talking = false;
                self.t0 = Some(Instant::now());
                self.latency = Latency::default();
                self.transcribe(audio, true);
            }
        }
    }

    /// The personas in this call, in order.
    fn call(&self) -> Vec<Persona> {
        let store = self.services.store.lock().unwrap();
        let Ok(conv) = store.conversation(self.conversation) else { return Vec::new() };
        conv.participants.iter().filter_map(|p| store.persona(*p).ok()).collect()
    }

    /// Stores my message and starts a turn.
    fn submit(&mut self, text: &str) {
        self.retry = None;
        let stored = self.services.store.lock().unwrap().append_message(self.conversation, &NewMessage::user(text));
        match stored {
            Ok(m) => {
                self.emit(SessionEvent::UserMessage(m));
                if self.user_talking {
                    // I've started talking again: answer once I've finished.
                    self.deferred = true;
                    return self.set_idle();
                }
                self.deferred = false;
                self.start_turn(None);
            }
            Err(e) => self.error(e.to_string(), false),
        }
    }

    /// Decides who answers my last message (`speakers` given: exactly them) and starts the first reply.
    fn start_turn(&mut self, speakers: Option<Vec<PersonaId>>) {
        let call = self.call();
        if call.is_empty() {
            return self.error("This conversation has no persona.".into(), false);
        }
        let history = self.services.store.lock().unwrap().messages(self.conversation);
        let history = match history {
            Ok(h) => h,
            Err(e) => return self.error(e.to_string(), false),
        };
        self.turn_id += 1;
        let last_mine = history.iter().rev().find(|m| m.role == Role::User).map(|m| m.text.clone()).unwrap_or_default();
        let named = if call.len() > 1 { address::addressed(&last_mine, &call) } else { Vec::new() };
        let mut turn = Turn {
            id: self.turn_id,
            call: call.clone(),
            history,
            queue: VecDeque::new(),
            choosing: false,
            moderator: None,
            replies: Vec::new(),
            front: 0,
            answered: Vec::new(),
        };
        match speakers {
            Some(s) if !s.is_empty() => turn.queue.extend(s),
            _ if call.len() == 1 => turn.queue.push_back(call[0].id),
            _ if !named.is_empty() => turn.queue.extend(named),
            _ => {
                turn.choosing = true;
                turn.moderator = Some(self.spawn_moderator(&turn));
            }
        }
        let choosing = turn.choosing;
        self.turn = Some(turn);
        if choosing {
            self.set_state(TurnState::Choosing);
        }
        self.start_next();
    }

    fn spawn_moderator(&self, turn: &Turn) -> tokio::task::JoinHandle<()> {
        let name_of = |id: Option<PersonaId>| match id {
            None => "User".to_string(),
            Some(id) => turn.call.iter().find(|p| p.id == id).map_or_else(|| "Someone".into(), |p| p.name.clone()),
        };
        let recent = turn
            .history
            .iter()
            .rev()
            .take(6)
            .rev()
            .map(|m| (name_of(if m.role == Role::User { None } else { m.speaker }), m.text.clone()))
            .collect();
        let request = ModeratorRequest { personas: turn.call.iter().map(|p| (p.name.clone(), role_summary(p))).collect(), recent };
        let ids: Vec<(String, PersonaId)> = turn.call.iter().map(|p| (p.name.clone(), p.id)).collect();
        let mut names = self.services.moderator.choose(request);
        let (tx, id) = (self.tx.clone(), turn.id);
        tokio::spawn(async move {
            while let Some(Ok(name)) = names.next().await {
                if let Some((_, pid)) = ids.iter().find(|(n, _)| *n == name) {
                    let _ = tx.send(Msg::Picked { turn: id, persona: Some(*pid) });
                }
            }
            let _ = tx.send(Msg::Picked { turn: id, persona: None });
        })
    }

    fn picked(&mut self, persona: Option<PersonaId>) {
        let t = self.turn.as_mut().unwrap();
        match persona {
            Some(p) => {
                let already = t.queue.contains(&p) || t.replies.iter().flatten().any(|r| r.persona.id == p) || t.answered.iter().any(|(a, _)| *a == p);
                if !already {
                    t.queue.push_back(p);
                }
            }
            None => {
                t.choosing = false;
                t.moderator = None;
                // Never nobody: the first persona answers if the moderator picked none (or failed).
                if t.replies.is_empty() && t.queue.is_empty() {
                    let first = t.call[0].id;
                    t.queue.push_back(first);
                }
            }
        }
        self.start_next();
        self.finish_turn_if_done();
    }

    /// Starts the next queued speaker if nobody is generating: the first one at once, later ones as soon as the
    /// previous reply's text is complete (it may still be speaking).
    fn start_next(&mut self) {
        let Some(t) = self.turn.as_mut() else { return };
        let busy = t.replies.iter().flatten().any(|r| r.completion.is_none());
        if busy {
            return;
        }
        let Some(pid) = t.queue.pop_front() else { return };
        let Some(persona) = t.call.iter().find(|p| p.id == pid).cloned() else { return self.start_next() };
        let index = t.replies.len();
        let turn = t.id;
        let request = ChatRequest::for_call(&persona, &t.call, &t.history, &t.answered);
        let previous_gate = t.replies.iter().rev().flatten().find_map(|r| r.speech.as_ref().map(|s| s.gate()));
        let settings = self.settings();
        let speech = if settings.muted { None } else { self.speech_job(&persona, &settings, turn, index, previous_gate) };

        let mut stream = self.services.llm.stream(request);
        let tx = self.tx.clone();
        let task = tokio::spawn(async move {
            while let Some(ev) = stream.next().await {
                let msg = match ev {
                    Ok(LlmEvent::TextDelta(text)) => Msg::LlmDelta { turn, reply: index, text },
                    Ok(LlmEvent::Done(completion)) => Msg::LlmDone { turn, reply: index, completion },
                    Err(error) => Msg::LlmFailed { turn, reply: index, error },
                };
                if tx.send(msg).is_err() {
                    return;
                }
            }
        });
        let t = self.turn.as_mut().unwrap();
        t.replies.push(Some(Reply {
            persona: persona.clone(),
            task,
            speech,
            splitter: SentenceSplitter::default(),
            text: String::new(),
            completion: None,
            speech_done: false,
            audible: false,
        }));
        if index == t.front {
            self.set_state(TurnState::Thinking(persona.id));
        }
    }

    /// A speech job for a reply, or None (text only) if the voice can't be loaded.
    fn speech_job(
        &mut self,
        persona: &Persona,
        settings: &Settings,
        turn: u64,
        reply: usize,
        after: Option<crate::speech::Gate>,
    ) -> Option<Arc<SpeechJob>> {
        let engines = &self.services.engines;
        let loaded = engines.tts(&persona.voice).and_then(|tts| Ok((tts, engines.pronouncer(&persona.voice, &settings.pronunciations)?)));
        match loaded {
            Ok((tts, pron)) => {
                let tx = self.tx.clone();
                Some(Arc::new(SpeechJob::start_after(after, tts, persona.voice.speaker, self.services.audio_out.clone(), pron, move |event| {
                    let _ = tx.send(Msg::Speech { turn, reply, event });
                })))
            }
            Err(e) => {
                self.emit(SessionEvent::Error { message: format!("Speaking is off for now: {e}"), retryable: false });
                None
            }
        }
    }

    fn reply_mut(&mut self, index: usize) -> Option<&mut Reply> {
        self.turn.as_mut()?.replies.get_mut(index)?.as_mut()
    }

    fn delta(&mut self, index: usize, text: &str) {
        if index == 0 && self.latency.first_text.is_none() {
            self.latency.first_text = self.t0.map(|t| t.elapsed());
        }
        let Some(r) = self.reply_mut(index) else { return };
        r.text.push_str(text);
        let sentences = r.splitter.push(text);
        if let Some(s) = &r.speech {
            for sentence in sentences {
                s.say(sentence);
            }
        }
        let persona = r.persona.id;
        self.emit(SessionEvent::AssistantDelta { persona, text: text.into() });
    }

    fn reply_done(&mut self, index: usize, completion: Completion) {
        let Some(r) = self.reply_mut(index) else { return };
        if let Some(rest) = r.splitter.finish()
            && let Some(s) = &r.speech
        {
            s.say(rest);
        }
        if let Some(s) = &r.speech {
            s.finish();
        }
        let answer = (r.persona.id, completion.text.clone());
        r.completion = Some(completion);
        self.turn.as_mut().unwrap().answered.push(answer);
        self.start_next();
        self.complete_front();
    }

    fn reply_failed(&mut self, index: usize, error: LlmError) {
        // Nothing of a failed reply is stored. The turn stops as if I had interrupted it (what I heard of the reply
        // being spoken is kept); Retry asks the failed speaker and the ones after it.
        let t = self.turn.as_mut().unwrap();
        let mut owed: Vec<PersonaId> = t.replies.iter().skip(index).flatten().map(|r| r.persona.id).collect();
        owed.extend(t.queue.iter().copied());
        if let Some(Some(r)) = t.replies.get_mut(index) {
            r.task.abort();
            if let Some(s) = &r.speech {
                s.interrupt();
            }
        }
        t.replies[index] = None; // so its partial text isn't stored as heard
        self.interrupt_turn();
        self.retry = Some(owed);
        self.error(error.to_string(), error.retryable());
    }

    fn speech_event(&mut self, index: usize, event: SpeechEvent) {
        match event {
            SpeechEvent::FirstAudio => {
                if index == 0 {
                    self.latency.first_audio = self.t0.map(|t| t.elapsed());
                    self.report_latency();
                }
                let Some(r) = self.reply_mut(index) else { return };
                r.audible = true;
                let p = r.persona.id;
                if self.turn.as_ref().is_some_and(|t| t.front == index) {
                    self.set_state(TurnState::Speaking(p));
                }
            }
            SpeechEvent::AllDone => {
                if let Some(r) = self.reply_mut(index) {
                    r.speech_done = true;
                }
                self.complete_front();
            }
            SpeechEvent::Spelled(words) => self.emit(SessionEvent::Spelled(words)),
            SpeechEvent::Error(e) => self.emit(SessionEvent::Error { message: e, retryable: false }),
        }
    }

    /// Stores replies in speaking order once each is complete and fully spoken (or not being spoken).
    fn complete_front(&mut self) {
        loop {
            let Some(t) = self.turn.as_mut() else { return };
            let Some(r) = t.front() else { break };
            if r.completion.is_none() || !(r.speech.is_none() || r.speech_done) {
                break;
            }
            let r = t.replies[t.front].take().unwrap();
            t.front += 1;
            let first = t.front == 1;
            let c = r.completion.unwrap();
            if first && r.speech.is_none() {
                self.report_latency(); // muted: no audio, report the text timings
            }
            let stored = self
                .services
                .store
                .lock()
                .unwrap()
                .append_message(self.conversation, &NewMessage::assistant(r.persona.id, c.content, &c.text));
            match stored {
                Ok(m) => self.emit(SessionEvent::AssistantDone(m)),
                Err(e) => self.emit(SessionEvent::Error { message: e.to_string(), retryable: false }),
            }
            self.remember_spoken(&c.text);
            // The next reply in line is now the one being heard (or prepared).
            if let Some(next) = self.turn.as_mut().and_then(Turn::front) {
                let (p, audible) = (next.persona.id, next.audible);
                self.set_state(if audible { TurnState::Speaking(p) } else { TurnState::Thinking(p) });
            }
        }
        self.finish_turn_if_done();
    }

    fn remember_spoken(&mut self, text: &str) {
        self.recent_spoken.push(' ');
        self.recent_spoken.push_str(text);
        let excess = self.recent_spoken.len().saturating_sub(3000);
        if excess > 0 {
            let cut = self.recent_spoken.ceil_char_boundary(excess);
            self.recent_spoken.drain(..cut);
        }
    }

    fn finish_turn_if_done(&mut self) {
        if self.turn.as_ref().is_some_and(Turn::is_finished) {
            self.turn = None;
            self.set_idle();
        } else if let Some(t) = &self.turn
            && t.replies.iter().all(Option::is_none)
            && t.choosing
        {
            self.set_state(TurnState::Choosing);
        }
    }

    /// Cuts off the turn: stops audio and requests; stores what I heard of the reply being spoken, nothing of the
    /// ones still waiting.
    fn interrupt_turn(&mut self) {
        let Some(mut t) = self.turn.take() else { return };
        if let Some(m) = t.moderator.take() {
            m.abort();
        }
        let front = t.front;
        for (i, slot) in t.replies.iter_mut().enumerate() {
            let Some(r) = slot.take() else { continue };
            r.task.abort(); // drops the stream, which closes the connection
            let heard = match &r.speech {
                Some(s) => {
                    s.interrupt();
                    s.spoken_text()
                }
                None => r.text.clone(), // muted: what I read is what I got
            };
            if i != front || heard.trim().is_empty() {
                continue; // nothing of it reached me: store nothing
            }
            self.remember_spoken(&heard);
            let stored = self
                .services
                .store
                .lock()
                .unwrap()
                .append_message(self.conversation, &NewMessage::interrupted(r.persona.id, &heard));
            if let Ok(m) = stored {
                self.emit(SessionEvent::AssistantDone(m));
            }
        }
    }

    fn set_muted(&mut self, muted: bool) {
        {
            let store = self.services.store.lock().unwrap();
            let mut s = Settings::load(&store).unwrap_or_default();
            s.muted = muted;
            let _ = s.save(&store);
        }
        if !muted {
            return;
        }
        let Some(t) = self.turn.as_mut() else { return };
        // Keep the text coming, stop the voices; replies will be stored in full.
        let mut front = None;
        for (i, r) in t.replies.iter_mut().enumerate() {
            if let Some(r) = r
                && let Some(s) = r.speech.take()
            {
                s.interrupt();
                if i == t.front {
                    front = Some(r.persona.id);
                }
            }
        }
        if let Some(p) = front {
            self.set_state(TurnState::Thinking(p));
        }
        self.complete_front();
    }

    fn report_latency(&self) {
        let l = self.latency.clone();
        if let Some(path) = &self.services.latency_log {
            let ms = |d: Option<Duration>| d.map_or("-".into(), |d| d.as_millis().to_string());
            let line = format!(
                "{} transcription_ms={} first_text_ms={} first_audio_ms={}\n",
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                ms(l.transcription),
                ms(l.first_text),
                ms(l.first_audio)
            );
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = f.write_all(line.as_bytes());
            }
        }
        self.emit(SessionEvent::Latency(l));
    }
}

/// Whether `text` (heard by the always-on microphone) is mostly the personas' own words coming back from the
/// speakers: at least three words, and most of its word pairs appear in what they said lately.
fn is_echo(text: &str, spoken: &str) -> bool {
    let words = |t: &str| -> Vec<String> {
        t.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
    };
    let (heard, said) = (words(text), words(spoken));
    if heard.len() < 3 {
        return false;
    }
    let pairs: std::collections::HashSet<(&str, &str)> = said.windows(2).map(|w| (w[0].as_str(), w[1].as_str())).collect();
    let found = heard.windows(2).filter(|w| pairs.contains(&(w[0].as_str(), w[1].as_str()))).count();
    found * 10 >= (heard.len() - 1) * 6
}

/// Whisper writes things like "[BLANK_AUDIO]" or "(silence)" when nothing was said.
fn is_speech(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && !(t.starts_with('[') && t.ends_with(']')) && !(t.starts_with('(') && t.ends_with(')'))
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

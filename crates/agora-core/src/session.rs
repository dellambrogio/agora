//! One open conversation: push-to-talk, typed messages, streaming replies spoken sentence by sentence, interrupting,
//! mute and retry. All state lives in one task; the UI sends commands and gets events.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use tokio::sync::mpsc;

use crate::audio::{AudioIn, AudioOut};
use crate::factory::SpeechEngines;
use crate::llm::{ChatRequest, Completion, LlmClient, LlmError, LlmEvent};
use crate::model::{ConversationId, Message, NewMessage, Persona};
use crate::settings::Settings;
use crate::speech::{SentenceSplitter, SpeechEvent, SpeechJob};
use crate::store::Store;
use crate::stt;

/// Everything a session needs, shared by all sessions of the app.
pub struct Services {
    pub store: Arc<Mutex<Store>>,
    pub llm: Arc<dyn LlmClient>,
    pub engines: Arc<dyn SpeechEngines>,
    pub audio_in: Arc<dyn AudioIn>,
    pub audio_out: Arc<dyn AudioOut>,
    /// Where per-turn latency lines are appended (None: not logged to a file).
    pub latency_log: Option<std::path::PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnState {
    Idle,
    Recording,
    Transcribing,
    /// Waiting for Claude's reply (or still generating while muted).
    Thinking,
    Speaking,
}

/// Timings of one turn, from releasing the talk button (or sending a typed message).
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
    /// More of the persona's reply text.
    AssistantDelta(String),
    /// The persona's reply as stored (complete, or cut off by me).
    AssistantDone(Message),
    Error { message: String, retryable: bool },
    /// Speech recognition heard nothing usable.
    NothingHeard,
    Latency(Latency),
    /// Words the voice had to spell out (add them in Preferences → Pronunciations).
    Spelled(Vec<String>),
}

enum Msg {
    TalkPressed,
    TalkReleased,
    SendText(String),
    Interrupt,
    SetMuted(bool),
    Retry,
    Transcribed { turn: u64, result: Result<String, String> },
    LlmDelta { turn: u64, text: String },
    LlmDone { turn: u64, completion: Completion },
    LlmFailed { turn: u64, error: LlmError },
    Speech { turn: u64, event: SpeechEvent },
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
            reply: None,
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
    /// Asks again after an error (my last message is still stored).
    pub fn retry(&self) {
        let _ = self.tx.send(Msg::Retry);
    }
}

/// A reply in progress.
struct Reply {
    turn: u64,
    persona: Persona,
    task: tokio::task::JoinHandle<()>,
    speech: Option<Arc<SpeechJob>>,
    splitter: SentenceSplitter,
    /// Text shown so far.
    text: String,
    completion: Option<Completion>,
    speech_done: bool,
}

struct Actor {
    services: Arc<Services>,
    conversation: ConversationId,
    on_event: Arc<dyn Fn(SessionEvent) + Send + Sync>,
    tx: mpsc::UnboundedSender<Msg>,
    /// Increases with every recording or reply; messages from older ones are ignored.
    turn_id: u64,
    state: TurnState,
    recording: bool,
    reply: Option<Reply>,
    /// When I released the talk button or sent text.
    t0: Option<Instant>,
    latency: Latency,
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        while let Some(msg) = rx.recv().await {
            self.handle(msg);
        }
        // The Session handle was dropped: stop whatever is going on, keeping what was heard.
        self.interrupt_reply();
        if self.recording {
            let _ = self.services.audio_in.stop();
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
        self.set_state(TurnState::Idle);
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
                self.interrupt_reply();
                self.t0 = Some(Instant::now());
                self.latency = Latency::default();
                self.submit(&text);
            }
            Msg::Interrupt => {
                self.interrupt_reply();
                self.set_state(TurnState::Idle);
            }
            Msg::SetMuted(m) => self.set_muted(m),
            Msg::Retry => {
                if self.reply.is_none() && !self.recording {
                    self.t0 = Some(Instant::now());
                    self.latency = Latency::default();
                    self.start_reply();
                }
            }
            Msg::Transcribed { turn, result } if turn == self.turn_id => self.transcribed(result),
            Msg::LlmDelta { turn, text } if self.is_current(turn) => self.delta(&text),
            Msg::LlmDone { turn, completion } if self.is_current(turn) => {
                let r = self.reply.as_mut().unwrap();
                if let Some(rest) = r.splitter.finish()
                    && let Some(s) = &r.speech
                {
                    s.say(rest);
                }
                if let Some(s) = &r.speech {
                    s.finish();
                }
                r.completion = Some(completion);
                self.try_complete();
            }
            Msg::LlmFailed { turn, error } if self.is_current(turn) => {
                // Nothing of a failed reply is stored; my message stays, so "retry" can ask again.
                let r = self.reply.take().unwrap();
                if let Some(s) = &r.speech {
                    s.interrupt();
                }
                self.error(error.to_string(), error.retryable());
            }
            Msg::Speech { turn, event } if self.is_current(turn) => match event {
                SpeechEvent::FirstAudio => {
                    self.latency.first_audio = self.t0.map(|t| t.elapsed());
                    self.set_state(TurnState::Speaking);
                    self.report_latency();
                }
                SpeechEvent::AllDone => {
                    self.reply.as_mut().unwrap().speech_done = true;
                    self.try_complete();
                }
                SpeechEvent::Spelled(words) => self.emit(SessionEvent::Spelled(words)),
                SpeechEvent::Error(e) => self.emit(SessionEvent::Error { message: e, retryable: false }),
            },
            _ => {} // from an older turn
        }
    }

    fn is_current(&self, turn: u64) -> bool {
        self.reply.as_ref().is_some_and(|r| r.turn == turn)
    }

    fn talk_pressed(&mut self) {
        if self.recording {
            return;
        }
        self.interrupt_reply();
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
        // Less than a quarter second (an accidental tap), or near-silence: Whisper tends to "hear" phrases like
        // "Thank you." in silence, so don't transcribe it.
        if audio.len() < stt::SAMPLE_RATE as usize / 4 || stt::is_silent(&audio) {
            self.emit(SessionEvent::NothingHeard);
            return self.set_state(TurnState::Idle);
        }
        self.set_state(TurnState::Transcribing);
        let engine = match self.services.engines.stt(&self.settings().stt_model) {
            Ok(e) => e,
            Err(e) => return self.error(e.to_string(), false),
        };
        let hint = self.persona().map(|p| stt::hint_from_topic_words(&p.topic_words)).unwrap_or_default();
        let (tx, turn) = (self.tx.clone(), self.turn_id);
        tokio::task::spawn_blocking(move || {
            let result = engine.transcribe(&audio, &hint).map_err(|e| e.to_string());
            let _ = tx.send(Msg::Transcribed { turn, result });
        });
    }

    fn transcribed(&mut self, result: Result<String, String>) {
        self.latency.transcription = self.t0.map(|t| t.elapsed());
        match result {
            Ok(text) if is_speech(&text) => self.submit(text.trim()),
            Ok(_) => {
                self.emit(SessionEvent::NothingHeard);
                self.set_state(TurnState::Idle);
            }
            Err(e) => self.error(e, false),
        }
    }

    fn persona(&self) -> Option<Persona> {
        let store = self.services.store.lock().unwrap();
        let conv = store.conversation(self.conversation).ok()?;
        store.persona(*conv.participants.first()?).ok()
    }

    /// Stores my message and asks for a reply.
    fn submit(&mut self, text: &str) {
        let stored = self.services.store.lock().unwrap().append_message(self.conversation, &NewMessage::user(text));
        match stored {
            Ok(m) => {
                self.emit(SessionEvent::UserMessage(m));
                self.start_reply();
            }
            Err(e) => self.error(e.to_string(), false),
        }
    }

    fn start_reply(&mut self) {
        let Some(persona) = self.persona() else { return self.error("This conversation has no persona.".into(), false) };
        let history = self.services.store.lock().unwrap().messages(self.conversation);
        let history = match history {
            Ok(h) => h,
            Err(e) => return self.error(e.to_string(), false),
        };
        self.turn_id += 1;
        let turn = self.turn_id;
        let settings = self.settings();
        let speech = if settings.muted { None } else { self.speech_job(&persona, &settings, turn) };

        let mut stream = self.services.llm.stream(ChatRequest::new(&persona, &history));
        let tx = self.tx.clone();
        let task = tokio::spawn(async move {
            while let Some(ev) = stream.next().await {
                let msg = match ev {
                    Ok(LlmEvent::TextDelta(text)) => Msg::LlmDelta { turn, text },
                    Ok(LlmEvent::Done(completion)) => Msg::LlmDone { turn, completion },
                    Err(error) => Msg::LlmFailed { turn, error },
                };
                if tx.send(msg).is_err() {
                    return;
                }
            }
        });
        self.reply = Some(Reply {
            turn,
            persona,
            task,
            speech,
            splitter: SentenceSplitter::default(),
            text: String::new(),
            completion: None,
            speech_done: false,
        });
        self.set_state(TurnState::Thinking);
    }

    /// A speech job for this reply, or None (text only) if the voice can't be loaded.
    fn speech_job(&mut self, persona: &Persona, settings: &Settings, turn: u64) -> Option<Arc<SpeechJob>> {
        let engines = &self.services.engines;
        let loaded = engines.tts(&persona.voice).and_then(|tts| Ok((tts, engines.pronouncer(&persona.voice, &settings.pronunciations)?)));
        match loaded {
            Ok((tts, pron)) => {
                let tx = self.tx.clone();
                Some(Arc::new(SpeechJob::start(tts, persona.voice.speaker, self.services.audio_out.clone(), pron, move |event| {
                    let _ = tx.send(Msg::Speech { turn, event });
                })))
            }
            Err(e) => {
                self.emit(SessionEvent::Error { message: format!("Speaking is off for now: {e}"), retryable: false });
                None
            }
        }
    }

    fn delta(&mut self, text: &str) {
        if self.latency.first_text.is_none() {
            self.latency.first_text = self.t0.map(|t| t.elapsed());
        }
        let r = self.reply.as_mut().unwrap();
        r.text.push_str(text);
        let sentences = r.splitter.push(text);
        if let Some(s) = &r.speech {
            for sentence in sentences {
                s.say(sentence);
            }
        }
        self.emit(SessionEvent::AssistantDelta(text.into()));
    }

    /// Stores the reply once it is complete and fully spoken (or not being spoken).
    fn try_complete(&mut self) {
        let Some(r) = &self.reply else { return };
        let spoken_or_silent = r.speech.is_none() || r.speech_done;
        if r.completion.is_none() || !spoken_or_silent {
            return;
        }
        let r = self.reply.take().unwrap();
        let c = r.completion.unwrap();
        if r.speech.is_none() {
            self.report_latency(); // muted: no audio, report the text timings
        }
        let stored =
            self.services.store.lock().unwrap().append_message(self.conversation, &NewMessage::assistant(r.persona.id, c.content, &c.text));
        match stored {
            Ok(m) => {
                self.emit(SessionEvent::AssistantDone(m));
                self.set_state(TurnState::Idle);
            }
            Err(e) => self.error(e.to_string(), false),
        }
    }

    /// Cuts off the reply in progress: stops audio and the request, and stores only what I heard.
    fn interrupt_reply(&mut self) {
        let Some(r) = self.reply.take() else { return };
        r.task.abort(); // drops the stream, which closes the connection
        let heard = match &r.speech {
            Some(s) => {
                s.interrupt();
                s.spoken_text()
            }
            None => r.text.clone(), // muted: what I read is what I got
        };
        if heard.trim().is_empty() {
            return; // nothing reached me: store nothing
        }
        let stored =
            self.services.store.lock().unwrap().append_message(self.conversation, &NewMessage::interrupted(r.persona.id, &heard));
        if let Ok(m) = stored {
            self.emit(SessionEvent::AssistantDone(m));
        }
    }

    fn set_muted(&mut self, muted: bool) {
        {
            let store = self.services.store.lock().unwrap();
            let mut s = Settings::load(&store).unwrap_or_default();
            s.muted = muted;
            let _ = s.save(&store);
        }
        if muted && let Some(r) = self.reply.as_mut() {
            // Keep the text coming, stop the voice; the reply will be stored in full.
            if let Some(s) = r.speech.take() {
                s.interrupt();
            }
            self.state = TurnState::Thinking;
            self.emit(SessionEvent::State(TurnState::Thinking));
            self.try_complete();
        }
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

/// Whisper writes things like "[BLANK_AUDIO]" or "(silence)" when nothing was said.
fn is_speech(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && !(t.starts_with('[') && t.ends_with(']')) && !(t.starts_with('(') && t.ends_with(')'))
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

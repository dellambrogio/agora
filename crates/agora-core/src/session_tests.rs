use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc;

use super::*;
use crate::audio::Heard;
use crate::fakes::{FakeAudioIn, FakeAudioOut, FakeEngines, FakeListener, FakeLlm, FakeModerator, Step};
use crate::llm::LlmError;
use crate::model::{PersonaDraft, Role};
use crate::settings::Settings;
use crate::store::Store;

/// 20 July 1969, 20:17 UTC.
const T: i64 = -14_182_940_000;

struct Rig {
    store: Arc<Mutex<Store>>,
    llm: Arc<FakeLlm>,
    moderator: Arc<FakeModerator>,
    engines: Arc<FakeEngines>,
    mic: Arc<FakeAudioIn>,
    out: Arc<FakeAudioOut>,
    ears: Arc<FakeListener>,
    session: Session,
    events: mpsc::UnboundedReceiver<SessionEvent>,
    conversation: i64,
}

fn rig() -> Rig {
    group(&["ML expert"])
}

/// A call with these personas (the first gets topic words).
fn group(names: &[&str]) -> Rig {
    let store = Store::in_memory(|| T).unwrap();
    let ids: Vec<i64> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let topic_words = if i == 0 { "LoRA, PyTorch".into() } else { String::new() };
            store.create_persona(&PersonaDraft { name: (*n).into(), system_prompt: format!("You are the {n}."), topic_words, ..Default::default() }).unwrap().id
        })
        .collect();
    let conversation = store.create_conversation(&ids).unwrap().id;
    let store = Arc::new(Mutex::new(store));
    let (llm, engines) = (Arc::new(FakeLlm::default()), Arc::new(FakeEngines::default()));
    let moderator = Arc::new(FakeModerator::default());
    let (mic, out) = (Arc::new(FakeAudioIn::default()), Arc::new(FakeAudioOut::default()));
    let ears = Arc::new(FakeListener::default());
    let services = Arc::new(Services {
        store: store.clone(),
        llm: llm.clone(),
        moderator: moderator.clone(),
        engines: engines.clone(),
        audio_in: mic.clone(),
        audio_out: out.clone(),
        listener: ears.clone(),
        latency_log: None,
    });
    let (tx, events) = mpsc::unbounded_channel();
    let session = Session::start(services, conversation, move |e| {
        let _ = tx.send(e);
    });
    Rig { store, llm, moderator, engines, mic, out, ears, session, events, conversation }
}

impl Rig {
    /// Waits for an event matching `pred` (other events are skipped) and returns it.
    async fn wait(&mut self, what: &str, pred: impl Fn(&SessionEvent) -> bool) -> SessionEvent {
        let found = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let e = self.events.recv().await.expect("session ended");
                if pred(&e) {
                    return e;
                }
            }
        })
        .await;
        found.unwrap_or_else(|_| panic!("timed out waiting for {what}"))
    }

    async fn wait_done(&mut self) -> crate::model::Message {
        match self.wait("assistant message", |e| matches!(e, SessionEvent::AssistantDone(_))).await {
            SessionEvent::AssistantDone(m) => m,
            _ => unreachable!(),
        }
    }

    async fn wait_queued(&self, n: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while self.out.queued() < n {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("audio queued");
    }

    /// Simulates holding the talk button while saying `transcript`.
    fn say(&self, transcript: &str) {
        *self.engines.stt.transcript.lock().unwrap() = transcript.into();
        // One second of "speech" (loud enough not to count as silence).
        *self.mic.next_recording.lock().unwrap() = (0..16_000).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect();
        self.session.talk_pressed();
        self.session.talk_released();
    }

    /// Turns always-on listening on and waits until it is.
    async fn listen(&mut self) {
        self.session.listen(true);
        self.wait("listening", |e| *e == SessionEvent::Listening(true)).await;
    }

    /// Simulates saying `transcript` with always-on listening: start, then the pause.
    fn speak(&self, transcript: &str) {
        self.engines.stt.queued.lock().unwrap().push_back(transcript.into());
        self.ears.hear(Heard::Started);
        self.ears.hear(Heard::Speech(speech()));
    }

    fn speakers(&self) -> Vec<Option<i64>> {
        self.store.lock().unwrap().messages(self.conversation).unwrap().into_iter().map(|m| m.speaker).collect()
    }

    fn messages(&self) -> Vec<(Role, String)> {
        self.store.lock().unwrap().messages(self.conversation).unwrap().into_iter().map(|m| (m.role, m.text)).collect()
    }
}

/// One second of "speech" (loud enough not to count as silence).
fn speech() -> Vec<f32> {
    (0..16_000).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect()
}

fn reply(texts: &[&'static str]) -> Vec<Step> {
    let mut steps: Vec<Step> = texts.iter().map(|t| Step::Text(t)).collect();
    let full: String = texts.concat();
    steps.push(Step::Done(json!([{ "type": "thinking", "thinking": "", "signature": "s" }, { "type": "text", "text": full }])));
    steps
}

#[tokio::test(flavor = "multi_thread")]
async fn voice_turn_is_transcribed_answered_spoken_and_stored() {
    let mut r = rig();
    r.llm.script(reply(&["Rank sixteen. ", "Start small."]));
    r.say("What rank?");

    let SessionEvent::UserMessage(m) = r.wait("my message", |e| matches!(e, SessionEvent::UserMessage(_))).await else { unreachable!() };
    assert_eq!(m.text, "What rank?");
    assert_eq!(*r.engines.stt.last_hint.lock().unwrap(), "Topics: LoRA, PyTorch.");

    r.wait_queued(2).await;
    assert_eq!(r.engines.tts.said(), vec!["Rank sixteen.", "Start small."]);
    let SessionEvent::Latency(l) = r.wait("latency", |e| matches!(e, SessionEvent::Latency(_))).await else { unreachable!() };
    assert!(l.transcription.is_some() && l.first_text.is_some() && l.first_audio.is_some());

    r.out.complete_all();
    let done = r.wait_done().await;
    assert_eq!(done.text, "Rank sixteen. Start small.");
    assert_eq!(done.content[0]["type"], "thinking", "full content blocks are stored");
    assert_eq!(r.messages().len(), 2);
    r.wait("idle", |e| *e == SessionEvent::State(TurnState::Idle)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupt_while_generating_keeps_only_what_was_heard() {
    let mut r = rig();
    r.llm.script(vec![Step::Text("Rank sixteen. "), Step::Text("Then "), Step::Hold, Step::Text("more.")]);
    r.session.send_text("What rank?");
    r.wait_queued(1).await;
    r.out.complete_next(); // "Rank sixteen." heard

    r.llm.script(reply(&["Sure."]));
    r.say("Wait");
    let done = r.wait_done().await;
    assert_eq!(done.text, "Rank sixteen. [interrupted by user]");
    assert!(done.interrupted);
    assert_eq!(done.content, json!([{ "type": "text", "text": "Rank sixteen. [interrupted by user]" }]));
    assert!(r.out.stopped());
    r.wait("my next message", |e| matches!(e, SessionEvent::UserMessage(m) if m.text == "Wait")).await;
    assert!(r.llm.cancelled.load(std::sync::atomic::Ordering::SeqCst), "the request was cancelled");
}

#[tokio::test(flavor = "multi_thread")]
async fn typed_message_interrupts_while_speaking() {
    let mut r = rig();
    r.llm.script(reply(&["Rank sixteen. ", "Start small."]));
    r.session.send_text("What rank?");
    r.wait_queued(2).await;
    r.out.complete_next(); // first sentence heard, second still playing

    r.llm.script(reply(&["Ok."]));
    r.session.send_text("Wait");
    let done = r.wait_done().await;
    assert_eq!(done.text, "Rank sixteen. [interrupted by user]");
    r.wait_queued(3).await;
    r.out.complete_all();
    assert_eq!(r.wait_done().await.text, "Ok.");
    let texts: Vec<String> = r.messages().into_iter().map(|(_, t)| t).collect();
    assert_eq!(texts, vec!["What rank?", "Rank sixteen. [interrupted by user]", "Wait", "Ok."]);
    // The next request sends the interrupted turn as plain text.
    let last = r.llm.requests.lock().unwrap().last().unwrap().messages.clone();
    assert_eq!(last[1]["content"], json!([{ "type": "text", "text": "Rank sixteen. [interrupted by user]" }]));
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupt_before_anything_was_said_stores_nothing() {
    let mut r = rig();
    r.llm.script(vec![Step::Hold]);
    r.session.send_text("What rank?");
    r.wait("thinking", |e| matches!(e, SessionEvent::State(TurnState::Thinking(_)))).await;
    r.session.interrupt();
    r.wait("idle", |e| *e == SessionEvent::State(TurnState::Idle)).await;
    assert_eq!(r.messages(), vec![(Role::User, "What rank?".into())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn muted_replies_are_not_spoken_and_stored_in_full() {
    let mut r = rig();
    {
        let s = r.store.lock().unwrap();
        Settings { muted: true, ..Settings::load(&s).unwrap() }.save(&s).unwrap();
    }
    r.llm.script(reply(&["Rank sixteen. ", "Start small."]));
    r.session.send_text("What rank?");
    assert_eq!(r.wait_done().await.text, "Rank sixteen. Start small.");
    assert!(r.engines.tts.said().is_empty());
    assert_eq!(r.out.queued(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn muting_mid_reply_stops_the_voice_and_keeps_the_text() {
    let mut r = rig();
    r.llm.script(vec![Step::Text("Rank sixteen. "), Step::Hold, Step::Text("Start small."), Step::Done(json!([{ "type": "text", "text": "Rank sixteen. Start small." }]))]);
    r.session.send_text("What rank?");
    r.wait_queued(1).await;
    r.session.set_muted(true);
    r.wait("thinking", |e| matches!(e, SessionEvent::State(TurnState::Thinking(_)))).await;
    r.llm.release();
    assert_eq!(r.wait_done().await.text, "Rank sixteen. Start small.");
    assert!(r.out.stopped());
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_keep_my_message_and_retry_asks_again() {
    let mut r = rig();
    r.llm.script(vec![Step::Text("Rank "), Step::Fail(LlmError::Overloaded)]);
    r.session.send_text("What rank?");
    let e = r.wait("error", |e| matches!(e, SessionEvent::Error { .. })).await;
    assert_eq!(e, SessionEvent::Error { message: LlmError::Overloaded.to_string(), retryable: true });
    assert_eq!(r.messages(), vec![(Role::User, "What rank?".into())]);

    r.llm.script(reply(&["Rank sixteen."]));
    r.session.retry();
    r.wait_queued(1).await;
    r.out.complete_all();
    assert_eq!(r.wait_done().await.text, "Rank sixteen.");
    assert_eq!(r.llm.request_count(), 2);

    r.llm.script(vec![Step::Fail(LlmError::BadKey)]);
    r.session.send_text("Hello");
    let e = r.wait("error", |e| matches!(e, SessionEvent::Error { .. })).await;
    assert!(matches!(e, SessionEvent::Error { retryable: false, .. }));
}

#[tokio::test(flavor = "multi_thread")]
async fn silence_or_a_tap_is_not_sent() {
    let mut r = rig();
    r.say("[BLANK_AUDIO]");
    r.wait("nothing heard", |e| *e == SessionEvent::NothingHeard).await;
    *r.mic.next_recording.lock().unwrap() = vec![0.0; 100]; // a tap
    r.session.talk_pressed();
    r.session.talk_released();
    r.wait("nothing heard", |e| *e == SessionEvent::NothingHeard).await;
    *r.engines.stt.transcript.lock().unwrap() = "Thank you.".into(); // what Whisper "hears" in silence
    *r.mic.next_recording.lock().unwrap() = vec![0.0005; 32_000]; // two quiet seconds
    r.session.talk_pressed();
    r.session.talk_released();
    r.wait("nothing heard", |e| *e == SessionEvent::NothingHeard).await;
    assert!(r.messages().is_empty());
    assert_eq!(r.llm.request_count(), 0);
}

// --- group calls ---

#[tokio::test(flavor = "multi_thread")]
async fn named_persona_answers_alone_without_a_moderator() {
    let mut r = group(&["Architect", "Therapist"]);
    r.llm.script(reply(&["Breathe slowly."]));
    r.session.send_text("Therapist, how do I calm down?");
    r.wait_queued(1).await;
    r.out.complete_all();
    assert_eq!(r.wait_done().await.speaker, Some(2));
    r.wait("idle", |e| *e == SessionEvent::State(TurnState::Idle)).await;
    assert_eq!(r.moderator.calls(), 0);
    assert_eq!(r.llm.request_count(), 1);
    assert!(r.llm.requests.lock().unwrap()[0].system.starts_with("You are the Therapist."));
}

#[tokio::test(flavor = "multi_thread")]
async fn moderator_picks_speakers_who_answer_in_turn_and_hear_each_other() {
    let mut r = group(&["Architect", "Therapist"]);
    r.moderator.script(&["Therapist", "Architect"]);
    r.llm.script(reply(&["Take a breath. "]));
    r.llm.script(reply(&["Then split the rewrite."]));
    r.session.send_text("I'm stressed about the rewrite.");
    r.wait("choosing", |e| *e == SessionEvent::State(TurnState::Choosing)).await;

    // The architect's reply is prepared while the therapist is still speaking, after the therapist's text.
    r.wait_queued(2).await;
    assert_eq!(r.out.played_texts(), Vec::<String>::new());
    let reqs = r.llm.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2);
    let last = reqs[1].messages.last().unwrap()["content"].clone();
    assert_eq!(last, json!([{ "type": "text", "text": "[User]: I'm stressed about the rewrite." }, { "type": "text", "text": "[Therapist]: Take a breath. " }]));
    assert!(reqs[1].system.contains("You are Architect, in a group voice chat"));

    r.out.complete_next();
    assert_eq!(r.wait_done().await.speaker, Some(2));
    r.wait("architect speaking", |e| *e == SessionEvent::State(TurnState::Speaking(1))).await;
    r.out.complete_next();
    assert_eq!(r.wait_done().await.speaker, Some(1));
    r.wait("idle", |e| *e == SessionEvent::State(TurnState::Idle)).await;
    assert_eq!(r.out.played_texts(), vec!["Take a breath.", "Then split the rewrite."]);
    assert_eq!(r.speakers(), vec![None, Some(2), Some(1)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn moderator_naming_nobody_falls_back_to_the_first_persona() {
    let mut r = group(&["Architect", "Therapist"]);
    r.moderator.script(&[]);
    r.llm.script(reply(&["Hello."]));
    r.session.send_text("Hi");
    r.wait_queued(1).await;
    r.out.complete_all();
    assert_eq!(r.wait_done().await.speaker, Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupting_the_first_speaker_cancels_the_waiting_one() {
    let mut r = group(&["Architect", "Therapist"]);
    r.llm.script(reply(&["One. ", "Two."]));
    r.llm.script(vec![Step::Text("Never heard. "), Step::Hold]);
    r.session.send_text("Both of you, quick thoughts?");
    r.wait_queued(2).await;
    r.out.complete_next(); // "One." heard
    while r.llm.request_count() < 2 {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    r.llm.script(reply(&["Ok."]));
    r.session.send_text("Architect, stop.");
    let done = r.wait_done().await;
    assert_eq!((done.speaker, done.text.as_str()), (Some(1), "One. [interrupted by user]"));
    r.wait("my message", |e| matches!(e, SessionEvent::UserMessage(m) if m.text == "Architect, stop.")).await;
    let texts: Vec<String> = r.messages().into_iter().map(|(_, t)| t).collect();
    assert!(!texts.iter().any(|t| t.contains("Never heard")), "{texts:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn added_persona_takes_part_from_the_next_turn() {
    let mut r = group(&["Architect"]);
    let ther = r.store.lock().unwrap().create_persona(&PersonaDraft { name: "Therapist".into(), ..Default::default() }).unwrap();
    r.store.lock().unwrap().add_participant(r.conversation, ther.id).unwrap();
    r.llm.script(reply(&["Hi."]));
    r.session.send_text("Therapist, are you there?");
    r.wait_queued(1).await;
    r.out.complete_all();
    assert_eq!(r.wait_done().await.speaker, Some(ther.id));
}

#[tokio::test(flavor = "multi_thread")]
async fn failing_speaker_stops_the_turn_and_retry_asks_again() {
    let mut r = group(&["Architect", "Therapist"]);
    r.llm.script(vec![Step::Fail(LlmError::Overloaded)]);
    r.session.send_text("Everyone: thoughts?");
    let e = r.wait("error", |e| matches!(e, SessionEvent::Error { .. })).await;
    assert!(matches!(e, SessionEvent::Error { retryable: true, .. }));
    r.llm.script(reply(&["A."]));
    r.llm.script(reply(&["T."]));
    r.session.retry();
    r.wait_queued(2).await;
    r.out.complete_all();
    r.wait_done().await;
    r.wait_done().await;
    assert_eq!(r.speakers(), vec![None, Some(1), Some(2)]);
}

// --- always-on listening ---

#[tokio::test(flavor = "multi_thread")]
async fn always_on_hears_me_and_answers_when_i_pause() {
    let mut r = rig();
    r.listen().await;
    assert!(r.ears.is_listening());
    r.llm.script(reply(&["Rank sixteen."]));
    r.ears.hear(Heard::Started);
    r.wait("hearing me", |e| *e == SessionEvent::State(TurnState::Recording)).await;
    r.engines.stt.queued.lock().unwrap().push_back("What rank?".into());
    r.ears.hear(Heard::Speech(speech()));
    let SessionEvent::UserMessage(m) = r.wait("my message", |e| matches!(e, SessionEvent::UserMessage(_))).await else { unreachable!() };
    assert_eq!(m.text, "What rank?");
    r.wait_queued(1).await;
    r.out.complete_all();
    assert_eq!(r.wait_done().await.text, "Rank sixteen.");

    r.session.listen(false);
    r.wait("not listening", |e| *e == SessionEvent::Listening(false)).await;
    assert!(!r.ears.is_listening());
}

#[tokio::test(flavor = "multi_thread")]
async fn talking_over_a_persona_interrupts_it() {
    let mut r = rig();
    r.listen().await;
    r.llm.script(reply(&["First sentence here. ", "Second sentence here."]));
    r.speak("Tell me about LoRA.");
    r.wait_queued(2).await;
    r.out.complete_next(); // I heard the first sentence
    r.ears.hear(Heard::Started);
    let cut = r.wait_done().await;
    assert!(cut.interrupted && cut.text.starts_with("First sentence here."), "{cut:?}");
    assert!(r.out.stopped());
    r.wait("hearing me", |e| *e == SessionEvent::State(TurnState::Recording)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn talking_again_before_the_answer_waits_for_me_to_finish() {
    let mut r = rig();
    r.listen().await;
    r.engines.stt.delay_ms.store(150, std::sync::atomic::Ordering::SeqCst);
    r.llm.script(reply(&["Both parts heard."]));
    r.speak("I want to rewrite the backend,");
    r.ears.hear(Heard::Started); // ... and go on before the first part is transcribed
    r.wait("first part", |e| matches!(e, SessionEvent::UserMessage(_))).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.llm.request_count(), 0, "no answer while I'm still talking");
    r.engines.stt.queued.lock().unwrap().push_back("but I'm worried about the data.".into());
    r.ears.hear(Heard::Speech(speech()));
    r.wait_queued(1).await;
    r.out.complete_all();
    r.wait_done().await;
    assert_eq!(r.llm.request_count(), 1, "one answer for both parts");
    let mine: Vec<String> = r.messages().into_iter().filter(|(role, _)| *role == Role::User).map(|(_, t)| t).collect();
    assert_eq!(mine, ["I want to rewrite the backend,", "but I'm worried about the data."]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_personas_own_voice_coming_back_is_ignored() {
    let mut r = rig();
    r.listen().await;
    r.llm.script(reply(&["Start with a small adapter rank."]));
    r.speak("What rank?");
    r.wait_queued(1).await;
    r.out.complete_all();
    r.wait_done().await;
    r.speak("start with a small adapter"); // the speakers' echo, transcribed
    r.wait("back to idle", |e| *e == SessionEvent::State(TurnState::Idle)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.messages().len(), 2, "the echo is not stored as my message");
    assert_eq!(r.llm.request_count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn push_to_talk_still_works_while_listening() {
    let mut r = rig();
    r.listen().await;
    r.llm.script(reply(&["Yes."]));
    r.session.talk_pressed();
    r.ears.hear(Heard::Started); // the always-on mic hears the same words: ignored while the button is held
    r.say("Can you hear me?");
    r.wait_queued(1).await;
    r.out.complete_all();
    r.wait_done().await;
    assert_eq!(r.messages().len(), 2);
}

#[test]
fn echo_needs_three_words_mostly_said_by_the_personas() {
    let said = "Start with a small adapter rank, then measure it.";
    assert!(is_echo("start with a small adapter", said));
    assert!(is_echo("Then measure it.", said));
    assert!(!is_echo("yes", said), "short replies are never echo");
    assert!(!is_echo("start with the data instead", said));
    assert!(!is_echo("What about a bigger model?", said));
}

#[tokio::test(flavor = "multi_thread")]
async fn ending_the_call_closes_the_microphone_and_stops_the_reply() {
    let mut r = rig();
    r.listen().await;
    r.llm.script(vec![Step::Text("Thinking about it. "), Step::Hold]);
    r.speak("What rank?");
    r.wait_queued(1).await;
    let Rig { session, ears, llm, out, .. } = r;
    drop(session);
    tokio::time::timeout(Duration::from_secs(5), async {
        while ears.is_listening() || !llm.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("microphone closed and reply cancelled");
    assert!(out.stopped(), "the voice stops too");
}

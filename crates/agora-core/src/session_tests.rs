use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc;

use super::*;
use crate::fakes::{FakeAudioIn, FakeAudioOut, FakeEngines, FakeLlm, Step};
use crate::llm::LlmError;
use crate::model::{PersonaDraft, Role};
use crate::settings::Settings;
use crate::store::Store;

/// 20 July 1969, 20:17 UTC.
const T: i64 = -14_182_940_000;

struct Rig {
    store: Arc<Mutex<Store>>,
    llm: Arc<FakeLlm>,
    engines: Arc<FakeEngines>,
    mic: Arc<FakeAudioIn>,
    out: Arc<FakeAudioOut>,
    session: Session,
    events: mpsc::UnboundedReceiver<SessionEvent>,
    conversation: i64,
}

fn rig() -> Rig {
    let store = Store::in_memory(|| T).unwrap();
    let p = store
        .create_persona(&PersonaDraft { name: "ML expert".into(), topic_words: "LoRA, PyTorch".into(), ..Default::default() })
        .unwrap();
    let conversation = store.create_conversation(&[p.id]).unwrap().id;
    let store = Arc::new(Mutex::new(store));
    let (llm, engines) = (Arc::new(FakeLlm::default()), Arc::new(FakeEngines::default()));
    let (mic, out) = (Arc::new(FakeAudioIn::default()), Arc::new(FakeAudioOut::default()));
    let services = Arc::new(Services {
        store: store.clone(),
        llm: llm.clone(),
        engines: engines.clone(),
        audio_in: mic.clone(),
        audio_out: out.clone(),
        latency_log: None,
    });
    let (tx, events) = mpsc::unbounded_channel();
    let session = Session::start(services, conversation, move |e| {
        let _ = tx.send(e);
    });
    Rig { store, llm, engines, mic, out, session, events, conversation }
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

    fn messages(&self) -> Vec<(Role, String)> {
        self.store.lock().unwrap().messages(self.conversation).unwrap().into_iter().map(|m| (m.role, m.text)).collect()
    }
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
    r.wait("thinking", |e| *e == SessionEvent::State(TurnState::Thinking)).await;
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
    r.wait("thinking", |e| *e == SessionEvent::State(TurnState::Thinking)).await;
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

//! Stand-in engines for tests: no models, microphone or speakers needed.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::audio::{AudioError, AudioIn, AudioOut, Heard, Listener, OnDone, OnHeard};
use crate::stt::{SpeechToText, SttError};
use crate::tts::{Speech, TextToSpeech, TtsError, Voice};

/// Encodes text as "audio" (one sample per byte) so the fake speaker can tell what was played.
fn encode(text: &str) -> Speech {
    Speech { samples: text.bytes().map(f32::from).collect(), sample_rate: 1 }
}

fn decode(s: &Speech) -> String {
    String::from_utf8(s.samples.iter().map(|b| *b as u8).collect()).unwrap_or_default()
}

#[derive(Default)]
pub struct FakeTts {
    said: Mutex<Vec<String>>,
}

impl FakeTts {
    pub fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }
}

impl TextToSpeech for FakeTts {
    fn voices(&self) -> Vec<Voice> {
        vec![Voice { speaker: 0, name: "fake".into() }]
    }
    fn synthesize(&self, text: &str, _speaker: i32) -> Result<Speech, TtsError> {
        self.said.lock().unwrap().push(text.into());
        Ok(encode(text))
    }
}

/// A speaker whose playback the test drives: chunks finish only when the test says so.
#[derive(Default)]
pub struct FakeAudioOut {
    pending: Mutex<VecDeque<(String, OnDone)>>,
    played: Mutex<Vec<String>>,
    received: AtomicUsize,
    stopped: AtomicBool,
}

impl FakeAudioOut {
    /// Number of chunks handed to `play` so far.
    pub fn queued(&self) -> usize {
        self.received.load(Ordering::SeqCst)
    }
    /// Finishes playing the oldest queued chunk.
    pub fn complete_next(&self) -> bool {
        let next = self.pending.lock().unwrap().pop_front();
        match next {
            Some((text, done)) => {
                self.played.lock().unwrap().push(text);
                done(true);
                true
            }
            None => false,
        }
    }
    pub fn complete_all(&self) {
        while self.complete_next() {}
    }
    pub fn played_texts(&self) -> Vec<String> {
        self.played.lock().unwrap().clone()
    }
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

impl AudioOut for FakeAudioOut {
    fn play(&self, speech: Speech, on_done: OnDone) -> Result<(), AudioError> {
        self.pending.lock().unwrap().push_back((decode(&speech), on_done));
        self.received.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn stop_now(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let dropped: Vec<_> = self.pending.lock().unwrap().drain(..).collect();
        for (_, done) in dropped {
            done(false);
        }
    }
}

/// A microphone that "records" whatever the test set.
#[derive(Default)]
pub struct FakeAudioIn {
    pub next_recording: Mutex<Vec<f32>>,
    pub recording: AtomicBool,
}

impl AudioIn for FakeAudioIn {
    fn start(&self) -> Result<(), AudioError> {
        self.recording.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn stop(&self) -> Result<Vec<f32>, AudioError> {
        self.recording.store(false, Ordering::SeqCst);
        Ok(std::mem::take(&mut *self.next_recording.lock().unwrap()))
    }
}

/// An always-on microphone the test speaks into with `hear`.
#[derive(Default)]
pub struct FakeListener {
    on_heard: Mutex<Option<OnHeard>>,
}

impl FakeListener {
    pub fn hear(&self, heard: Heard) {
        if let Some(f) = self.on_heard.lock().unwrap().as_ref() {
            f(heard);
        }
    }
    pub fn is_listening(&self) -> bool {
        self.on_heard.lock().unwrap().is_some()
    }
}

impl Listener for FakeListener {
    fn start(&self, on_heard: OnHeard) -> Result<(), AudioError> {
        *self.on_heard.lock().unwrap() = Some(on_heard);
        Ok(())
    }
    fn stop(&self) {
        *self.on_heard.lock().unwrap() = None;
    }
}

/// Speech recognition that returns set transcripts (queued ones first, then `transcript`) and records the hint it
/// got. `delay_ms` makes it slow.
#[derive(Default)]
pub struct FakeStt {
    pub transcript: Mutex<String>,
    pub queued: Mutex<VecDeque<String>>,
    pub delay_ms: AtomicUsize,
    pub last_hint: Mutex<String>,
}

impl SpeechToText for FakeStt {
    fn transcribe(&self, _audio: &[f32], hint: &str) -> Result<String, SttError> {
        *self.last_hint.lock().unwrap() = hint.into();
        let next = self.queued.lock().unwrap().pop_front();
        std::thread::sleep(std::time::Duration::from_millis(self.delay_ms.load(Ordering::SeqCst) as u64));
        Ok(next.unwrap_or_else(|| self.transcript.lock().unwrap().clone()))
    }
}

// --- language model ---

use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::stream::BoxStream;

use crate::llm::{ChatRequest, Completion, LlmClient, LlmError, LlmEvent};

/// One step of a scripted reply.
#[derive(Clone, Debug)]
pub enum Step {
    Text(&'static str),
    /// Finish with the given content blocks (the text is taken from the Text steps).
    Done(serde_json::Value),
    Fail(LlmError),
    /// Wait until the test calls `FakeLlm::release`.
    Hold,
}

/// A language model that plays back scripted replies, one script per request, and records the requests.
#[derive(Default)]
pub struct FakeLlm {
    scripts: Mutex<VecDeque<Vec<Step>>>,
    pub requests: Mutex<Vec<ChatRequest>>,
    release: Arc<tokio::sync::Notify>,
    /// Set when a stream was dropped before it ended (cancelled).
    pub cancelled: Arc<AtomicBool>,
}

impl FakeLlm {
    pub fn script(&self, steps: Vec<Step>) {
        self.scripts.lock().unwrap().push_back(steps);
    }
    pub fn release(&self) {
        self.release.notify_one();
    }
    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

struct CancelGuard(Arc<AtomicBool>, bool);
impl Drop for CancelGuard {
    fn drop(&mut self) {
        if !self.1 {
            self.0.store(true, Ordering::SeqCst);
        }
    }
}

impl LlmClient for FakeLlm {
    fn stream(&self, request: ChatRequest) -> BoxStream<'static, Result<LlmEvent, LlmError>> {
        self.requests.lock().unwrap().push(request);
        let steps = self.scripts.lock().unwrap().pop_front().unwrap_or_default();
        let release = self.release.clone();
        let guard = CancelGuard(self.cancelled.clone(), false);
        futures_util::stream::unfold((steps.into_iter(), String::new(), release, guard), |(mut it, mut text, release, mut guard)| async move {
            loop {
                match it.next()? {
                    Step::Hold => release.notified().await,
                    Step::Text(t) => {
                        text.push_str(t);
                        return Some((Ok(LlmEvent::TextDelta(t.into())), (it, text, release, guard)));
                    }
                    Step::Done(content) => {
                        guard.1 = true;
                        let c = Completion { content, text: text.clone(), stop_reason: "end_turn".into(), model: "fake".into(), usage: serde_json::Value::Null };
                        return Some((Ok(LlmEvent::Done(c)), (it, text, release, guard)));
                    }
                    Step::Fail(e) => {
                        guard.1 = true;
                        return Some((Err(e), (it, text, release, guard)));
                    }
                }
            }
        })
        .boxed()
    }
}

// --- engines ---

use crate::factory::{EngineError, SpeechEngines};
use crate::model::VoiceRef;
use crate::pronounce::Pronouncer;

/// Fake speech engines; the pronouncer knows every word of `KNOWN`.
#[derive(Default)]
pub struct FakeEngines {
    pub stt: Arc<FakeStt>,
    pub tts: Arc<FakeTts>,
}

const KNOWN: &str = "rank sixteen start small what wait ok sure the a is and of hello take breath then split rewrite one two";

impl SpeechEngines for FakeEngines {
    fn stt(&self, _id: &str) -> Result<Arc<dyn SpeechToText>, EngineError> {
        Ok(self.stt.clone())
    }
    fn tts(&self, _voice: &VoiceRef) -> Result<Arc<dyn TextToSpeech>, EngineError> {
        Ok(self.tts.clone())
    }
    fn pronouncer(&self, _voice: &VoiceRef, user_overrides: &str) -> Result<Arc<Pronouncer>, EngineError> {
        Ok(Arc::new(Pronouncer::new(KNOWN.split_whitespace().map(String::from).collect(), user_overrides)))
    }
}

// --- moderator ---

use crate::llm::{Moderator, ModeratorRequest};

/// A moderator that names scripted speakers (one script per call) and records its requests.
#[derive(Default)]
pub struct FakeModerator {
    picks: Mutex<VecDeque<Vec<String>>>,
    pub requests: Mutex<Vec<ModeratorRequest>>,
}

impl FakeModerator {
    pub fn script(&self, names: &[&str]) {
        self.picks.lock().unwrap().push_back(names.iter().map(|n| n.to_string()).collect());
    }
    pub fn calls(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl Moderator for FakeModerator {
    fn choose(&self, request: ModeratorRequest) -> BoxStream<'static, Result<String, LlmError>> {
        self.requests.lock().unwrap().push(request);
        let names = self.picks.lock().unwrap().pop_front().unwrap_or_default();
        futures_util::stream::iter(names.into_iter().map(Ok)).boxed()
    }
}

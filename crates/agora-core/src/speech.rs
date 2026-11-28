//! Speaking a reply while it streams in: split into sentences, make each sayable, synthesize, queue for playback,
//! and keep track of which sentences were actually heard (for interruptions).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;

use crate::audio::AudioOut;
use crate::pronounce::Pronouncer;
use crate::tts::TextToSpeech;

/// Cuts streamed text into sentences. The very first piece of a reply is cut at its first comma (once it has a few
/// words), so the voice can start before the whole first sentence has arrived.
#[derive(Default)]
pub struct SentenceSplitter {
    buf: String,
    emitted: usize,
}

/// The first piece is cut at a comma only after this many bytes, so it isn't a single word.
const EARLY_CUT_MIN: usize = 20;

impl SentenceSplitter {
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut out = Vec::new();
        while let Some(end) = self.boundary() {
            let s: String = self.buf.drain(..end).collect();
            let s = s.trim().to_string();
            if !s.is_empty() {
                out.push(s);
                self.emitted += 1;
            }
        }
        out
    }

    /// The rest, when the stream has ended.
    pub fn finish(&mut self) -> Option<String> {
        let s = std::mem::take(&mut self.buf).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    /// Byte index just after the next sentence end (including the following whitespace), if one is complete.
    fn boundary(&self) -> Option<usize> {
        let b = self.buf.as_bytes();
        for i in 0..b.len() {
            let c = b[i];
            if c == b'\n' {
                return Some(i + 1);
            }
            if matches!(c, b'.' | b'!' | b'?' | b':' | b';') {
                // Needs whitespace after it (so "0.5" and "e.g." mid-word don't split), and a known next character.
                let next = b.get(i + 1)?;
                if next.is_ascii_whitespace() && !self.is_abbreviation(i) {
                    return Some(i + 2);
                }
            }
        }
        if self.emitted == 0 && self.buf.len() > EARLY_CUT_MIN {
            let from = (EARLY_CUT_MIN..self.buf.len()).find(|i| self.buf.is_char_boundary(*i))?;
            let cut = [", ", "; ", " — "].iter().filter_map(|sep| self.buf[from..].find(sep).map(|p| p + from + sep.len())).min()?;
            return Some(cut);
        }
        None
    }

    fn is_abbreviation(&self, dot: usize) -> bool {
        let before = &self.buf[..=dot];
        ["e.g.", "i.e.", "etc.", "vs.", "Dr.", "Mr.", "Mrs.", "Ms."].iter().any(|a| before.ends_with(a))
    }
}

/// What a speech job reports to its owner.
#[derive(Clone, Debug, PartialEq)]
pub enum SpeechEvent {
    /// The first audio of this reply was queued for playback.
    FirstAudio,
    /// Everything said has been played (after `finish`).
    AllDone,
    /// Words that had to be spelled because the voice didn't know them.
    Spelled(Vec<String>),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Pending,
    Played,
    Dropped,
}

struct Shared {
    sentences: Mutex<Vec<(String, State)>>,
    finished: AtomicBool,
    cancelled: AtomicBool,
    first_audio: AtomicBool,
    all_done_sent: AtomicBool,
    on_event: Box<dyn Fn(SpeechEvent) + Send + Sync>,
}

impl Shared {
    fn check_all_done(&self) {
        let done = self.finished.load(Ordering::SeqCst)
            && self.sentences.lock().unwrap().iter().all(|(_, s)| *s != State::Pending);
        if done && !self.all_done_sent.swap(true, Ordering::SeqCst) && !self.cancelled.load(Ordering::SeqCst) {
            (self.on_event)(SpeechEvent::AllDone);
        }
    }

    fn set(&self, i: usize, state: State) {
        self.sentences.lock().unwrap()[i].1 = state;
        self.check_all_done();
    }
}

/// Opens once a job has queued all its audio (or stopped), so the next speaker's audio can follow it.
#[derive(Clone, Default)]
pub struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn open(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }
    fn wait(&self) {
        let mut open = self.0.0.lock().unwrap();
        while !*open {
            open = self.0.1.wait(open).unwrap();
        }
    }
}

/// Speaks one reply. Sentences are synthesized one after another on a worker thread and queued for playback.
pub struct SpeechJob {
    shared: Arc<Shared>,
    tx: Mutex<Option<mpsc::Sender<usize>>>,
    out: Arc<dyn AudioOut>,
    worker: Mutex<Option<JoinHandle<()>>>,
    done_queuing: Gate,
}

impl SpeechJob {
    pub fn start(
        tts: Arc<dyn TextToSpeech>,
        speaker: i32,
        out: Arc<dyn AudioOut>,
        pronouncer: Arc<Pronouncer>,
        on_event: impl Fn(SpeechEvent) + Send + Sync + 'static,
    ) -> Self {
        Self::start_after(None, tts, speaker, out, pronouncer, on_event)
    }

    /// Like `start`, but this job's audio is queued only after `previous` has queued all of its own, so the two
    /// never interleave. Synthesis starts right away.
    pub fn start_after(
        previous: Option<Gate>,
        tts: Arc<dyn TextToSpeech>,
        speaker: i32,
        out: Arc<dyn AudioOut>,
        pronouncer: Arc<Pronouncer>,
        on_event: impl Fn(SpeechEvent) + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            sentences: Mutex::new(Vec::new()),
            finished: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            first_audio: AtomicBool::new(false),
            all_done_sent: AtomicBool::new(false),
            on_event: Box::new(on_event),
        });
        let (tx, rx) = mpsc::channel::<usize>();
        let (sh, o) = (shared.clone(), out.clone());
        let done_queuing = Gate::default();
        let gate = done_queuing.clone();
        let worker = std::thread::spawn(move || {
            run_worker(rx, &sh, &o, &tts, speaker, &pronouncer, previous);
            gate.open();
        });
        Self { shared, tx: Mutex::new(Some(tx)), out, worker: Mutex::new(Some(worker)), done_queuing }
    }

    /// Opens when this job has queued all its audio or was stopped.
    pub fn gate(&self) -> Gate {
        self.done_queuing.clone()
    }



    /// Queues a sentence to be said.
    pub fn say(&self, sentence: String) {
        if self.shared.cancelled.load(Ordering::SeqCst) || self.shared.finished.load(Ordering::SeqCst) {
            return;
        }
        let i = {
            let mut s = self.shared.sentences.lock().unwrap();
            s.push((sentence, State::Pending));
            s.len() - 1
        };
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(i);
        }
    }

    /// No more sentences will come; `AllDone` follows once the queued ones have played.
    pub fn finish(&self) {
        self.shared.finished.store(true, Ordering::SeqCst);
        self.tx.lock().unwrap().take();
        self.shared.check_all_done();
    }

    /// Stops speaking now: playback stops, nothing more is synthesized.
    pub fn interrupt(&self) {
        self.shared.cancelled.store(true, Ordering::SeqCst);
        self.tx.lock().unwrap().take();
        self.out.stop_now();
    }

    /// The sentences that finished playing, joined: what I actually heard.
    pub fn spoken_text(&self) -> String {
        let s = self.shared.sentences.lock().unwrap();
        s.iter().filter(|(_, st)| *st == State::Played).map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// Waits for the worker thread (tests).
    pub fn join(&self) {
        if let Some(w) = self.worker.lock().unwrap().take() {
            let _ = w.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_worker(
    rx: mpsc::Receiver<usize>,
    sh: &Arc<Shared>,
    out: &Arc<dyn AudioOut>,
    tts: &Arc<dyn TextToSpeech>,
    speaker: i32,
    pronouncer: &Pronouncer,
    mut previous: Option<Gate>,
) {
    for i in rx {
        if sh.cancelled.load(Ordering::SeqCst) {
            break;
        }
        let text = sh.sentences.lock().unwrap()[i].0.clone();
        let spoken = pronouncer.speakable(&text);
        if !spoken.spelled.is_empty() {
            (sh.on_event)(SpeechEvent::Spelled(spoken.spelled));
        }
        let speech = match tts.synthesize(&spoken.text, speaker) {
            Ok(s) => s,
            Err(e) => {
                (sh.on_event)(SpeechEvent::Error(e.to_string()));
                sh.set(i, State::Dropped);
                continue;
            }
        };
        if sh.cancelled.load(Ordering::SeqCst) {
            break;
        }
        if let Some(g) = previous.take() {
            g.wait(); // the previous speaker's audio goes first
            if sh.cancelled.load(Ordering::SeqCst) {
                break;
            }
        }
        let done_sh = sh.clone();
        let on_done = Box::new(move |completed: bool| {
            done_sh.set(i, if completed { State::Played } else { State::Dropped });
        });
        match out.play(speech, on_done) {
            Ok(()) => {
                if !sh.first_audio.swap(true, Ordering::SeqCst) {
                    (sh.on_event)(SpeechEvent::FirstAudio);
                }
            }
            Err(e) => {
                (sh.on_event)(SpeechEvent::Error(e.to_string()));
                sh.set(i, State::Dropped);
            }
        }
    }
}

impl Drop for SpeechJob {
    fn drop(&mut self) {
        self.tx.lock().unwrap().take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeAudioOut, FakeTts};

    fn split_all(chunks: &[&str]) -> Vec<String> {
        let mut s = SentenceSplitter::default();
        let mut out: Vec<String> = chunks.iter().flat_map(|c| s.push(c)).collect();
        out.extend(s.finish());
        out
    }

    #[test]
    fn splits_sentences_across_chunks() {
        assert_eq!(
            split_all(&["Hello the", "re! Use a rate of 0.", "5, e.g. for LoRA. Is it ok", "? Yes"]),
            vec!["Hello there!", "Use a rate of 0.5, e.g. for LoRA.", "Is it ok?", "Yes"]
        );
        assert_eq!(split_all(&["One.\nTwo"]), vec!["One.", "Two"]);
    }

    #[test]
    fn first_sentence_is_emitted_before_the_stream_ends() {
        let mut s = SentenceSplitter::default();
        assert!(s.push("Rank sixteen is a good start").is_empty());
        assert_eq!(s.push(". Then"), vec!["Rank sixteen is a good start."]);
    }

    #[test]
    fn first_piece_is_cut_at_its_first_comma_later_ones_are_not() {
        let mut s = SentenceSplitter::default();
        assert!(s.push("Yes, that").is_empty(), "too short to cut");
        assert_eq!(s.push(" works well, but watch the cost"), vec!["Yes, that works well,"]);
        assert!(s.push(" of it, and the latency").is_empty(), "only the first piece is cut early");
        assert_eq!(s.push(". Done"), vec!["but watch the cost of it, and the latency."]);
    }

    fn pronouncer() -> Arc<Pronouncer> {
        Arc::new(Pronouncer::new(["one", "two", "three"].map(String::from).into(), ""))
    }

    #[test]
    fn plays_sentences_in_order_and_reports_done() {
        let out = Arc::new(FakeAudioOut::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let job = SpeechJob::start(Arc::new(FakeTts::default()), 0, out.clone(), pronouncer(), move |e| ev.lock().unwrap().push(e));
        job.say("One.".into());
        job.say("Two.".into());
        job.finish();
        job.join();
        out.complete_all();
        assert_eq!(out.played_texts(), vec!["One.", "Two."]);
        assert_eq!(job.spoken_text(), "One. Two.");
        assert_eq!(*events.lock().unwrap(), vec![SpeechEvent::FirstAudio, SpeechEvent::AllDone]);
    }

    #[test]
    fn interrupt_keeps_only_what_was_heard() {
        let out = Arc::new(FakeAudioOut::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let job = SpeechJob::start(Arc::new(FakeTts::default()), 0, out.clone(), pronouncer(), move |e| ev.lock().unwrap().push(e));
        job.say("One.".into());
        job.say("Two.".into());
        job.say("Three.".into());
        while out.queued() < 3 {
            std::thread::yield_now();
        }
        out.complete_next(); // "One." played to the end
        job.interrupt(); // the rest is stopped
        job.join();
        assert_eq!(job.spoken_text(), "One.");
        assert!(out.stopped());
        assert!(!events.lock().unwrap().contains(&SpeechEvent::AllDone));
    }

    #[test]
    fn next_speaker_audio_waits_for_the_previous_one() {
        let out = Arc::new(FakeAudioOut::default());
        let first = SpeechJob::start(Arc::new(FakeTts::default()), 0, out.clone(), pronouncer(), |_| {});
        let second = SpeechJob::start_after(Some(first.gate()), Arc::new(FakeTts::default()), 0, out.clone(), pronouncer(), |_| {});
        first.say("One.".into());
        second.say("Three.".into()); // ready early, but must not jump ahead
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(out.queued(), 1, "only the first speaker's audio so far");
        first.say("Two.".into());
        first.finish();
        second.finish();
        first.join();
        second.join();
        out.complete_all();
        assert_eq!(out.played_texts(), vec!["One.", "Two.", "Three."]);
    }

    #[test]
    fn spoken_text_uses_sayable_words_but_tracks_original_sentences() {
        let out = Arc::new(FakeAudioOut::default());
        let tts = Arc::new(FakeTts::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let p = Arc::new(Pronouncer::new(["use", "three", "and", "u's"].map(String::from).into(), ""));
        let job = SpeechJob::start(tts.clone(), 0, out.clone(), p, move |e| ev.lock().unwrap().push(e));
        job.say("Use 3 GPUs and Zq.".into());
        job.finish();
        job.join();
        out.complete_all();
        assert_eq!(tts.said(), vec!["Use three G P U's and Z Q."]);
        assert_eq!(job.spoken_text(), "Use 3 GPUs and Zq.");
        assert!(events.lock().unwrap().iter().any(|e| matches!(e, SpeechEvent::Spelled(_))));
    }
}

//! Always-on listening: the microphone stays open during a call, the personas' own voices are cancelled out of it,
//! and a voice activity detector reports when I start talking and hands over what I said once I pause.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};
use sonora::config::{AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config};

use super::{AudioError, CpalOutput};
use crate::stt::SAMPLE_RATE;

/// What the listener heard.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// I started talking (sure enough to interrupt a persona).
    Started,
    /// I paused: what I said, as 16 kHz mono.
    Speech(Vec<f32>),
}

pub type OnHeard = Box<dyn Fn(Heard) + Send + Sync>;

pub trait Listener: Send + Sync {
    /// Opens the microphone and reports what it hears (replacing an earlier `on_heard` if already listening).
    fn start(&self, on_heard: OnHeard) -> Result<(), AudioError>;
    /// Closes the microphone.
    fn stop(&self);
}

/// A voice activity detector on 16 kHz mono.
pub trait Vad: Send {
    fn accept(&mut self, samples: &[f32]);
    /// Speech is going on right now.
    fn detected(&self) -> bool;
    /// The next finished stretch of speech, if any.
    fn pop_segment(&mut self) -> Option<Vec<f32>>;
}

/// How long speech must go on before it counts as me starting to talk.
pub const START_MS: usize = 250;
/// The same while the speakers are playing (a persona is talking): echo cancellation lets short bursts of their voice
/// through now and then, so interrupting takes a little longer.
pub const START_OVER_MS: usize = 500;

/// Turns a VAD's view into [`Heard`] events.
pub struct Detector<V: Vad> {
    vad: V,
    /// Samples of speech in a row so far.
    run: usize,
    started: bool,
    /// The speakers played during the speech now being detected.
    overlapped: bool,
}

impl<V: Vad> Detector<V> {
    pub fn new(vad: V) -> Self {
        Self { vad, run: 0, started: false, overlapped: false }
    }

    /// `samples`: cleaned microphone audio; `speakers_on`: the speakers are playing (or just stopped).
    pub fn push(&mut self, samples: &[f32], speakers_on: bool) -> Vec<Heard> {
        self.vad.accept(samples);
        let mut out = Vec::new();
        if self.vad.detected() {
            self.run += samples.len();
            self.overlapped |= speakers_on;
            let need = if speakers_on { START_OVER_MS } else { START_MS };
            if !self.started && self.run >= need * SAMPLE_RATE as usize / 1000 {
                self.started = true;
                out.push(Heard::Started);
            }
        } else {
            self.run = 0;
        }
        while let Some(segment) = self.vad.pop_segment() {
            let (started, overlapped) = (self.started, self.overlapped);
            self.started = false;
            self.overlapped = false;
            self.run = 0;
            if !started {
                if overlapped {
                    continue; // a short burst while a persona talked: most likely its echo
                }
                out.push(Heard::Started); // a short phrase: still announce it first
            }
            out.push(Heard::Speech(segment));
        }
        out
    }
}

/// Silero VAD through sherpa-onnx.
pub struct SileroVad {
    vad: sherpa_onnx::VoiceActivityDetector,
    /// sherpa-onnx wants whole windows of this many samples.
    window: usize,
    pending: Vec<f32>,
}

impl SileroVad {
    pub fn load(model: &std::path::Path) -> Result<Self, AudioError> {
        let window = 512;
        let config = sherpa_onnx::VadModelConfig {
            silero_vad: sherpa_onnx::SileroVadModelConfig {
                model: Some(model.to_string_lossy().into_owned()),
                threshold: 0.5,
                // How long a pause ends what I'm saying: shorter answers sooner, longer cuts me off less.
                min_silence_duration: 0.7,
                min_speech_duration: 0.25,
                window_size: window as i32,
                max_speech_duration: 60.0,
            },
            sample_rate: SAMPLE_RATE as i32,
            num_threads: 1,
            ..Default::default()
        };
        let vad = sherpa_onnx::VoiceActivityDetector::create(&config, 90.0)
            .ok_or_else(|| AudioError::Device(format!("cannot load the voice detector {}", model.display())))?;
        Ok(Self { vad, window, pending: Vec::new() })
    }
}

impl Vad for SileroVad {
    fn accept(&mut self, samples: &[f32]) {
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / self.window * self.window;
        if whole > 0 {
            self.vad.accept_waveform(&self.pending[..whole]);
            self.pending.drain(..whole);
        }
    }
    fn detected(&self) -> bool {
        self.vad.detected()
    }
    fn pop_segment(&mut self) -> Option<Vec<f32>> {
        let seg = self.vad.front()?;
        let samples = seg.samples().to_vec();
        self.vad.pop();
        Some(samples)
    }
}

/// WebRTC's audio processing (echo cancellation, noise suppression, high-pass, automatic gain) on the microphone, with what the
/// speakers play as the echo reference. Takes audio at the devices' rates, gives 16 kHz mono.
pub struct EchoCancel {
    apm: AudioProcessing,
    capture: sonora::StreamConfig,
    out: sonora::StreamConfig,
    cap_buf: Vec<f32>,
    ren_buf: Vec<f32>,
    ren_frame: usize,
}

impl EchoCancel {
    pub fn new(capture_rate: u32, render_rate: u32) -> Self {
        Self::with(capture_rate, render_rate, true)
    }

    /// `cancel_echo` false: noise suppression and high-pass only (to compare).
    pub fn with(capture_rate: u32, render_rate: u32, cancel_echo: bool) -> Self {
        let config = Config {
            echo_canceller: cancel_echo.then(EchoCanceller::default),
            noise_suppression: Some(NoiseSuppression::default()),
            high_pass_filter: Some(HighPassFilter::default()),
            // Brings a quiet microphone (a webcam across the desk) up to a level the voice detector can work with.
            gain_controller2: Some(GainController2 { adaptive_digital: Some(AdaptiveDigital::default()), ..Default::default() }),
            ..Default::default()
        };
        let capture = sonora::StreamConfig::new(capture_rate, 1);
        let render = sonora::StreamConfig::new(render_rate, 1);
        let apm = AudioProcessing::builder().config(config).capture_config(capture).render_config(render).build();
        Self {
            apm,
            capture,
            out: sonora::StreamConfig::new(SAMPLE_RATE, 1),
            cap_buf: Vec::new(),
            ren_buf: Vec::new(),
            ren_frame: render.num_frames(),
        }
    }

    /// What the speakers just played (mono, device rate).
    pub fn render(&mut self, samples: &[f32]) {
        self.ren_buf.extend_from_slice(samples);
        let mut scratch = vec![0.0; self.ren_frame];
        while self.ren_buf.len() >= self.ren_frame {
            let frame: Vec<f32> = self.ren_buf.drain(..self.ren_frame).collect();
            let _ = self.apm.process_render_f32(&[&frame], &mut [&mut scratch]);
        }
    }

    /// What the microphone just heard (mono, device rate); returns the cleaned audio at 16 kHz.
    pub fn capture(&mut self, samples: &[f32]) -> Vec<f32> {
        self.cap_buf.extend_from_slice(samples);
        let (n, m) = (self.capture.num_frames(), self.out.num_frames());
        let mut out = Vec::new();
        let mut cleaned = vec![0.0; m];
        while self.cap_buf.len() >= n {
            let frame: Vec<f32> = self.cap_buf.drain(..n).collect();
            let _ = self.apm.set_stream_delay_ms(0); // AEC3 finds the actual delay itself
            if self.apm.process_capture_f32_with_config(&[&frame], &self.capture, &self.out, &mut [&mut cleaned]).is_ok() {
                out.extend_from_slice(&cleaned);
            }
        }
        out
    }
}

struct Running {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<()>,
}

/// Always-on microphone with echo cancellation against [`CpalOutput`] and Silero voice detection.
pub struct CpalListener {
    /// Cancel the speakers' sound out of the microphone (on unless testing).
    pub cancel_echo: bool,
    output: Arc<CpalOutput>,
    vad_model: std::path::PathBuf,
    on_heard: Arc<Mutex<Option<OnHeard>>>,
    running: Mutex<Option<Running>>,
}

impl CpalListener {
    pub fn new(output: Arc<CpalOutput>, vad_model: std::path::PathBuf) -> Self {
        Self { cancel_echo: true, output, vad_model, on_heard: Arc::default(), running: Mutex::new(None) }
    }
}

impl Listener for CpalListener {
    fn start(&self, on_heard: OnHeard) -> Result<(), AudioError> {
        *self.on_heard.lock().unwrap() = Some(on_heard);
        let mut running = self.running.lock().unwrap();
        if running.is_some() {
            return Ok(());
        }
        let vad = SileroVad::load(&self.vad_model)?;
        let tap = self.output.render_tap()?;
        let (stop_tx, stop_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (on_heard, cancel_echo) = (self.on_heard.clone(), self.cancel_echo);
        // cpal streams stay on the thread that made them; the processing runs there too.
        let thread = std::thread::spawn(move || {
            let (mic_tx, mic_rx) = mpsc::channel::<Vec<f32>>();
            let opened = open_mic(mic_tx);
            let (stream, rate) = match opened {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(()));
            tap.enable(true);
            let mut aec = EchoCancel::with(rate, tap.rate, cancel_echo);
            let mut detector = Detector::new(vad);
            // AGORA_LISTEN_DEBUG=1: print sound levels (speakers, microphone, after cleaning) twice a second.
            let mut levels = std::env::var_os("AGORA_LISTEN_DEBUG").map(|_| Levels::default());
            // When the speakers last played something audible; their echo lingers a moment in the room.
            let mut last_played: Option<std::time::Instant> = None;
            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                let Ok(chunk) = mic_rx.recv_timeout(std::time::Duration::from_millis(100)) else { continue };
                let played = tap.take();
                if played.iter().any(|s| s.abs() > 1e-3) {
                    last_played = Some(std::time::Instant::now());
                }
                let speakers_on = last_played.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(400));
                aec.render(&played);
                let clean = aec.capture(&chunk);
                if let Some(l) = levels.as_mut() {
                    l.add(&played, &chunk, &clean, rate);
                }
                for heard in detector.push(&clean, speakers_on) {
                    if let Some(f) = on_heard.lock().unwrap().as_ref() {
                        f(heard);
                    }
                }
            }
            tap.enable(false);
            drop(stream);
        });
        match ready_rx.recv() {
            Ok(Ok(())) => {
                *running = Some(Running { stop: stop_tx, thread });
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(AudioError::Device("audio thread ended".into())),
        }
    }

    fn stop(&self) {
        *self.on_heard.lock().unwrap() = None;
        if let Some(r) = self.running.lock().unwrap().take() {
            let _ = r.stop.send(());
            let _ = r.thread.join();
        }
    }
}

impl Drop for CpalListener {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Sound levels for debugging, printed every half second.
#[derive(Default)]
struct Levels {
    sums: [f64; 3],
    counts: [usize; 3],
    mic_frames: usize,
}

impl Levels {
    fn add(&mut self, played: &[f32], mic: &[f32], clean: &[f32], rate: u32) {
        for (i, s) in [played, mic, clean].iter().enumerate() {
            self.sums[i] += s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
            self.counts[i] += s.len();
        }
        self.mic_frames += mic.len();
        if self.mic_frames >= rate as usize / 2 {
            let db = |i: usize| {
                let rms = (self.sums[i] / self.counts[i].max(1) as f64).sqrt();
                if rms > 0.0 { 20.0 * rms.log10() } else { -120.0 }
            };
            eprintln!("levels dBFS: speakers {:6.1}  mic {:6.1}  cleaned {:6.1}", db(0), db(1), db(2));
            *self = Self::default();
        }
    }
}

/// Opens the default microphone; mono chunks at the device's rate go to `tx`.
fn open_mic(tx: mpsc::Sender<Vec<f32>>) -> Result<(cpal::Stream, u32), AudioError> {
    let d = cpal::default_host().default_input_device().ok_or(AudioError::NoDevice("microphone"))?;
    let cfg = d.default_input_config().map_err(|e| AudioError::Device(e.to_string()))?;
    let (rate, channels, format) = (cfg.sample_rate(), cfg.channels() as usize, cfg.sample_format());
    let config: StreamConfig = cfg.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&d, config, channels, tx),
        SampleFormat::I16 => build::<i16>(&d, config, channels, tx),
        SampleFormat::I32 => build::<i32>(&d, config, channels, tx),
        other => Err(AudioError::Device(format!("unsupported microphone format {other}"))),
    }?;
    Ok((stream, rate))
}

fn build<T>(d: &cpal::Device, config: StreamConfig, channels: usize, tx: mpsc::Sender<Vec<f32>>) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let err = |e: &dyn std::fmt::Display| AudioError::Device(e.to_string());
    let stream = d
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let mono = data.chunks(channels).map(|f| f.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32).collect();
                let _ = tx.send(mono);
            },
            |e| eprintln!("microphone stream error: {e}"),
            None,
        )
        .map_err(|e| err(&e))?;
    stream.play().map_err(|e| err(&e))?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A VAD driven by a script: "is there speech" per accepted chunk, and segments to hand out.
    struct ScriptVad {
        speaking: std::collections::VecDeque<bool>,
        now: bool,
        segments: std::collections::VecDeque<Vec<f32>>,
        end_after: Option<usize>,
        chunks: usize,
    }

    impl Vad for ScriptVad {
        fn accept(&mut self, _: &[f32]) {
            self.now = self.speaking.pop_front().unwrap_or(false);
            self.chunks += 1;
        }
        fn detected(&self) -> bool {
            self.now
        }
        fn pop_segment(&mut self) -> Option<Vec<f32>> {
            if self.end_after == Some(self.chunks) { self.segments.pop_front() } else { None }
        }
    }

    fn vad(speaking: &[bool], end_after: usize) -> ScriptVad {
        ScriptVad { speaking: speaking.iter().copied().collect(), now: false, segments: [vec![0.5; 8]].into(), end_after: Some(end_after), chunks: 0 }
    }

    const CHUNK_MS: usize = 100;

    fn run(d: &mut Detector<ScriptVad>, chunks: usize) -> Vec<Heard> {
        run_over(d, chunks, false)
    }

    fn run_over(d: &mut Detector<ScriptVad>, chunks: usize, speakers_on: bool) -> Vec<Heard> {
        (0..chunks).flat_map(|_| d.push(&vec![0.0; CHUNK_MS * 16], speakers_on)).collect()
    }

    #[test]
    fn started_after_a_quarter_second_then_speech_on_pause() {
        let mut d = Detector::new(vad(&[true, true, true, true, false, false], 6));
        let heard = run(&mut d, 2);
        assert!(heard.is_empty(), "200 ms is not enough: {heard:?}");
        assert_eq!(run(&mut d, 1), vec![Heard::Started]);
        assert_eq!(run(&mut d, 3), vec![Heard::Speech(vec![0.5; 8])]);
    }

    #[test]
    fn a_short_phrase_still_announces_its_start() {
        let mut d = Detector::new(vad(&[true, false, false], 3));
        assert_eq!(run(&mut d, 3), vec![Heard::Started, Heard::Speech(vec![0.5; 8])]);
    }

    #[test]
    fn over_a_persona_it_takes_longer_and_short_bursts_are_dropped() {
        let mut d = Detector::new(vad(&[true, true, true, true, true, true, false], 7));
        assert!(run_over(&mut d, 4, true).is_empty(), "400 ms over the speakers is not enough");
        assert_eq!(run_over(&mut d, 1, true), vec![Heard::Started]);
        assert_eq!(run_over(&mut d, 2, true), vec![Heard::Speech(vec![0.5; 8])]);

        let mut d = Detector::new(vad(&[true, true, true, false, false], 5));
        assert!(run_over(&mut d, 5, true).is_empty(), "a 300 ms burst while a persona talks is echo");
    }

    #[test]
    fn echo_canceller_turns_device_rate_into_16_khz() {
        let mut aec = EchoCancel::new(48_000, 44_100);
        aec.render(&vec![0.0; 4410]);
        let out = aec.capture(&vec![0.0; 4800 + 100]); // 10 frames and a bit
        assert_eq!(out.len(), 1600);
        assert_eq!(aec.capture(&vec![0.0; 380]).len(), 160); // the leftover 100 completes the next frame
    }
}

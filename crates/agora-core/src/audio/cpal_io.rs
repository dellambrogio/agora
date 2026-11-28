use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};

use super::resample::resample;
use super::{AudioError, AudioIn, AudioOut, OnDone};
use crate::stt::SAMPLE_RATE;
use crate::tts::Speech;

fn dev_err(e: impl std::fmt::Display) -> AudioError {
    AudioError::Device(e.to_string())
}

// --- input ---

struct Recording {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<Result<(), AudioError>>,
}

/// Records from the default microphone while push-to-talk is held. The device is opened on `start` and closed on
/// `stop`, so the microphone is only in use while talking.
pub struct CpalInput {
    buf: Arc<Mutex<Vec<f32>>>,
    rate: Arc<Mutex<u32>>,
    current: Mutex<Option<Recording>>,
}

impl CpalInput {
    pub fn new() -> Self {
        Self { buf: Arc::default(), rate: Arc::new(Mutex::new(SAMPLE_RATE)), current: Mutex::new(None) }
    }
}

impl Default for CpalInput {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioIn for CpalInput {
    fn start(&self) -> Result<(), AudioError> {
        let mut current = self.current.lock().unwrap();
        if current.is_some() {
            return Ok(());
        }
        self.buf.lock().unwrap().clear();
        let (stop_tx, stop_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (buf, rate) = (self.buf.clone(), self.rate.clone());
        // cpal streams stay on the thread that made them.
        let thread = std::thread::spawn(move || {
            let device = cpal::default_host().default_input_device().ok_or(AudioError::NoDevice("microphone"));
            let stream = device.and_then(|d| {
                let cfg = d.default_input_config().map_err(dev_err)?;
                *rate.lock().unwrap() = cfg.sample_rate();
                let channels = cfg.channels() as usize;
                let format = cfg.sample_format();
                let config: StreamConfig = cfg.into();
                match format {
                    SampleFormat::F32 => build_input::<f32>(&d, config, channels, buf),
                    SampleFormat::I16 => build_input::<i16>(&d, config, channels, buf),
                    SampleFormat::I32 => build_input::<i32>(&d, config, channels, buf),
                    other => Err(AudioError::Device(format!("unsupported microphone format {other}"))),
                }
            });
            match stream {
                Ok(s) => {
                    let _ = ready_tx.send(Ok(()));
                    let _ = stop_rx.recv();
                    drop(s);
                    Ok(())
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    Err(e)
                }
            }
        });
        match ready_rx.recv() {
            Ok(Ok(())) => {
                *current = Some(Recording { stop: stop_tx, thread });
                Ok(())
            }
            Ok(Err(e)) => Err(AudioError::Device(e)),
            Err(_) => Err(AudioError::Device("audio thread ended".into())),
        }
    }

    fn stop(&self) -> Result<Vec<f32>, AudioError> {
        if let Some(rec) = self.current.lock().unwrap().take() {
            let _ = rec.stop.send(());
            rec.thread.join().map_err(|_| AudioError::Device("audio thread panicked".into()))??;
        }
        let raw = std::mem::take(&mut *self.buf.lock().unwrap());
        Ok(resample(&raw, *self.rate.lock().unwrap(), SAMPLE_RATE))
    }
}

fn build_input<T>(
    d: &cpal::Device,
    config: StreamConfig,
    channels: usize,
    buf: Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let stream = d
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let mut b = buf.lock().unwrap();
                for frame in data.chunks(channels) {
                    b.push(frame.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32);
                }
            },
            |e| eprintln!("microphone stream error: {e}"),
            None,
        )
        .map_err(dev_err)?;
    stream.play().map_err(dev_err)?;
    Ok(stream)
}

// --- output ---

struct Chunk {
    /// Interleaved samples at the device's rate and channel count.
    samples: Vec<f32>,
    pos: usize,
    on_done: Option<OnDone>,
}

#[derive(Default)]
struct Queue {
    chunks: VecDeque<Chunk>,
}

struct Device {
    rate: u32,
    channels: usize,
    _keepalive: mpsc::Sender<()>,
}

/// A copy of what the speakers play (mono, at the device's rate), for echo cancellation. Collects only while enabled.
#[derive(Clone)]
pub struct RenderTap {
    pub rate: u32,
    buf: Arc<Mutex<VecDeque<f32>>>,
    on: Arc<AtomicBool>,
}

impl RenderTap {
    pub fn enable(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            self.buf.lock().unwrap().clear();
        }
    }
    /// Everything played since the last call.
    pub fn take(&self) -> Vec<f32> {
        self.buf.lock().unwrap().drain(..).collect()
    }
}

/// Plays queued speech on the default output device. The stream is opened on first use and kept open (silent when
/// idle), so starting to speak has no device-open delay.
pub struct CpalOutput {
    queue: Arc<Mutex<Queue>>,
    device: Mutex<Option<Device>>,
    tap: Arc<Mutex<VecDeque<f32>>>,
    tap_on: Arc<AtomicBool>,
}

impl CpalOutput {
    pub fn new() -> Self {
        Self { queue: Arc::default(), device: Mutex::new(None), tap: Arc::default(), tap_on: Arc::default() }
    }

    /// The echo reference for always-on listening (opens the output device if needed).
    pub fn render_tap(&self) -> Result<RenderTap, AudioError> {
        let (rate, _) = self.ensure_device()?;
        Ok(RenderTap { rate, buf: self.tap.clone(), on: self.tap_on.clone() })
    }

    fn ensure_device(&self) -> Result<(u32, usize), AudioError> {
        let mut dev = self.device.lock().unwrap();
        if let Some(d) = dev.as_ref() {
            return Ok((d.rate, d.channels));
        }
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (queue, tap) = (self.queue.clone(), Tap { buf: self.tap.clone(), on: self.tap_on.clone() });
        std::thread::spawn(move || {
            let built = (|| {
                let d = cpal::default_host().default_output_device().ok_or(AudioError::NoDevice("speaker"))?;
                let cfg = d.default_output_config().map_err(dev_err)?;
                let (rate, channels, format) = (cfg.sample_rate(), cfg.channels() as usize, cfg.sample_format());
                let config: StreamConfig = cfg.into();
                let stream = match format {
                    SampleFormat::F32 => build_output::<f32>(&d, config, queue, tap.clone()),
                    SampleFormat::I16 => build_output::<i16>(&d, config, queue, tap.clone()),
                    SampleFormat::I32 => build_output::<i32>(&d, config, queue, tap.clone()),
                    other => Err(AudioError::Device(format!("unsupported speaker format {other}"))),
                }?;
                Ok::<_, AudioError>((stream, rate, channels))
            })();
            match built {
                Ok((stream, rate, channels)) => {
                    let _ = ready_tx.send(Ok((rate, channels)));
                    let _ = keep_rx.recv(); // returns when CpalOutput is dropped
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                }
            }
        });
        let (rate, channels) = ready_rx
            .recv()
            .map_err(|_| AudioError::Device("audio thread ended".into()))?
            .map_err(AudioError::Device)?;
        *dev = Some(Device { rate, channels, _keepalive: keep_tx });
        Ok((rate, channels))
    }
}

impl Default for CpalOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioOut for CpalOutput {
    fn play(&self, speech: Speech, on_done: OnDone) -> Result<(), AudioError> {
        let (rate, channels) = self.ensure_device()?;
        let mono = resample(&speech.samples, speech.sample_rate, rate);
        let samples = mono.iter().flat_map(|s| std::iter::repeat_n(*s, channels)).collect();
        self.queue.lock().unwrap().chunks.push_back(Chunk { samples, pos: 0, on_done: Some(on_done) });
        Ok(())
    }

    fn stop_now(&self) {
        let dropped: Vec<Chunk> = self.queue.lock().unwrap().chunks.drain(..).collect();
        for mut c in dropped {
            if let Some(f) = c.on_done.take() {
                f(false);
            }
        }
    }
}

/// The output callback's side of [`RenderTap`].
#[derive(Clone)]
struct Tap {
    buf: Arc<Mutex<VecDeque<f32>>>,
    on: Arc<AtomicBool>,
}

fn build_output<T>(d: &cpal::Device, config: StreamConfig, queue: Arc<Mutex<Queue>>, tap: Tap) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
    f32: FromSample<T>,
{
    let (channels, rate) = (config.channels as usize, config.sample_rate as usize);
    let stream = d
        .build_output_stream(
            config,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut finished = Vec::new();
                match queue.try_lock() {
                    Ok(mut q) => {
                        let mut i = 0;
                        while i < out.len() {
                            let Some(c) = q.chunks.front_mut() else { break };
                            let n = (c.samples.len() - c.pos).min(out.len() - i);
                            for (o, s) in out[i..i + n].iter_mut().zip(&c.samples[c.pos..c.pos + n]) {
                                *o = T::from_sample(*s);
                            }
                            c.pos += n;
                            i += n;
                            if c.pos >= c.samples.len() {
                                finished.extend(q.chunks.pop_front().and_then(|mut c| c.on_done.take()));
                            }
                        }
                        out[i..].fill(T::from_sample(0.0));
                    }
                    Err(_) => out.fill(T::from_sample(0.0)), // being stopped right now: output silence
                }
                if tap.on.load(Ordering::Relaxed)
                    && let Ok(mut b) = tap.buf.try_lock()
                {
                    b.extend(out.chunks(channels).map(|f| f32::from_sample(f[0])));
                    let excess = b.len().saturating_sub(rate * 2); // nobody reading: keep at most 2 s
                    b.drain(..excess);
                }
                for f in finished {
                    f(true);
                }
            },
            |e| eprintln!("speaker stream error: {e}"),
            None,
        )
        .map_err(dev_err)?;
    stream.play().map_err(dev_err)?;
    Ok(stream)
}

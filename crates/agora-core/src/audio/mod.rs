//! Microphone and speakers: the traits the rest of the core uses, and the cpal implementation.

mod cpal_io;
pub mod listen;
pub mod resample;

pub use cpal_io::{CpalInput, CpalOutput, RenderTap};
pub use listen::{CpalListener, Heard, Listener, OnHeard};

use crate::tts::Speech;

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("no {0} device found")]
    NoDevice(&'static str),
    #[error("audio device error: {0}")]
    Device(String),
}

/// Called once per played chunk: `true` if it played to the end, `false` if it was stopped.
pub type OnDone = Box<dyn FnOnce(bool) + Send>;

/// Push-to-talk recording.
pub trait AudioIn: Send + Sync {
    /// Starts recording (a no-op if already recording).
    fn start(&self) -> Result<(), AudioError>;
    /// Stops and returns the recording as 16 kHz mono.
    fn stop(&self) -> Result<Vec<f32>, AudioError>;
}

/// Playback queue.
pub trait AudioOut: Send + Sync {
    /// Queues `speech` after whatever is already queued; `on_done` reports how it ended.
    fn play(&self, speech: Speech, on_done: OnDone) -> Result<(), AudioError>;
    /// Stops at once and drops everything queued (their `on_done` get `false`).
    fn stop_now(&self);
}

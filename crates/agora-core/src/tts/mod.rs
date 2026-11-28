//! Text-to-speech: the trait the rest of the core uses, and its engines.

mod kokoro;
mod piper;

pub use kokoro::{KokoroTts, kokoro_speaker, kokoro_voices};
pub use piper::PiperTts;

#[derive(Debug, thiserror::Error)]
pub enum TtsError {
    #[error("could not load voice model {path}: {reason}")]
    Load { path: String, reason: String },
    #[error("speech synthesis failed for speaker {speaker}")]
    Failed { speaker: i32 },
}

/// One selectable voice of an engine's model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    pub speaker: i32,
    pub name: String,
}

/// Audio produced by an engine: mono f32 samples at `sample_rate`.
#[derive(Clone, Debug)]
pub struct Speech {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// Turns text into audio. Engines are CPU-bound and blocking; callers run them off the UI thread.
pub trait TextToSpeech: Send + Sync {
    fn voices(&self) -> Vec<Voice>;
    fn synthesize(&self, text: &str, speaker: i32) -> Result<Speech, TtsError>;
}

#[cfg(test)]
mod tests {
    #[test]
    fn kokoro_voice_names_are_readable() {
        let v = super::kokoro_voices();
        assert_eq!(v.len(), 28);
        assert_eq!(v[3].name, "Heart, American female");
        assert_eq!(v[11].name, "Adam, American male");
        assert_eq!(v[27].name, "Lewis, British male");
    }
}

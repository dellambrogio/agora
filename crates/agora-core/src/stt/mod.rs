//! Speech-to-text: the trait the rest of the core uses, and its engines.

mod whisper;

pub use whisper::WhisperStt;

/// Sample rate every engine expects: 16 kHz mono f32 in [-1, 1].
pub const SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, thiserror::Error)]
pub enum SttError {
    #[error("could not load speech model {path}: {reason}")]
    Load { path: String, reason: String },
    #[error("transcription failed: {0}")]
    Failed(String),
}

/// Whisper's initial prompt from a persona's topic words ("LoRA, PyTorch"): biases recognition toward them.
pub fn hint_from_topic_words(words: &str) -> String {
    let words: Vec<&str> = words.split([',', '\n']).map(str::trim).filter(|w| !w.is_empty()).collect();
    if words.is_empty() { String::new() } else { format!("Topics: {}.", words.join(", ")) }
}


/// Loudness (RMS) below which a recording counts as silence. Measured: a quiet room is ~0.00003, speech at a
/// normal distance ~0.01 and up.
pub const SILENCE_RMS: f32 = 0.001;

/// Whether a recording is near-silence: its loudest half-second stays below [`SILENCE_RMS`].
pub fn is_silent(audio: &[f32]) -> bool {
    let window = SAMPLE_RATE as usize / 2;
    let loudest = audio
        .chunks(window)
        .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt())
        .fold(0.0, f32::max);
    loudest < SILENCE_RMS
}

/// Turns a finished recording into text. Engines are CPU-bound and blocking; callers run them off the UI thread.
pub trait SpeechToText: Send + Sync {
    /// `audio` is 16 kHz mono. `hint` is text that biases recognition (e.g. topic words), or empty.
    fn transcribe(&self, audio: &[f32], hint: &str) -> Result<String, SttError>;
}

#[cfg(test)]
mod tests {
    #[test]
    fn silence_and_speech_are_told_apart() {
        let quiet: Vec<f32> = (0..16_000).map(|i| 0.0005 * ((i as f32) * 0.3).sin()).collect();
        let mut speech = quiet.clone();
        speech[8000..12000].iter_mut().enumerate().for_each(|(i, s)| *s = 0.1 * (i as f32 * 0.05).sin());
        assert!(super::is_silent(&quiet));
        assert!(!super::is_silent(&speech));
    }

    #[test]
    fn hint_from_topic_words() {
        assert_eq!(super::hint_from_topic_words(" LoRA,PyTorch ,\nKubernetes"), "Topics: LoRA, PyTorch, Kubernetes.");
        assert_eq!(super::hint_from_topic_words(" , "), "");
    }
}

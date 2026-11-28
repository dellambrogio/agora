use std::path::Path;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use super::{SpeechToText, SttError};

/// Whisper (whisper.cpp) with a ggml model file such as `ggml-small.en.bin`.
pub struct WhisperStt {
    ctx: WhisperContext,
    threads: i32,
    /// Shrink the encoder window to the clip length (Whisper always pads to 30 s otherwise): much faster on
    /// short push-to-talk clips.
    pub short_ctx: bool,
}

impl WhisperStt {
    pub fn load(model: &Path) -> Result<Self, SttError> {
        let path = model.to_string_lossy().into_owned();
        let ctx = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
            .map_err(|e| SttError::Load { path, reason: e.to_string() })?;
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8) as i32);
        Ok(Self { ctx, threads, short_ctx: true })
    }
}

impl SpeechToText for WhisperStt {
    fn transcribe(&self, audio: &[f32], hint: &str) -> Result<String, SttError> {
        let mut state = self.ctx.create_state().map_err(|e| SttError::Failed(e.to_string()))?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("en"));
        params.set_n_threads(self.threads);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        if self.short_ctx {
            // 50 encoder frames per second of audio, plus margin; 1500 = the full 30 s window.
            let secs = audio.len() as f32 / super::SAMPLE_RATE as f32;
            params.set_audio_ctx(((secs * 50.0) as i32 + 128).min(1500));
        }
        if !hint.is_empty() {
            params.set_initial_prompt(hint);
        }
        state.full(params, audio).map_err(|e| SttError::Failed(e.to_string()))?;
        let text: Vec<String> = state
            .as_iter()
            .map(|s| s.to_str_lossy().map(|t| t.trim().to_string()).unwrap_or_default())
            .filter(|t| !t.is_empty())
            .collect();
        Ok(text.join(" "))
    }
}

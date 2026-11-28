use std::path::Path;

use sherpa_onnx::{GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig, OfflineTtsVitsModelConfig};

use super::{Speech, TextToSpeech, TtsError, Voice};

/// A Piper voice through sherpa-onnx (VITS), from an extracted `vits-piper-*` folder.
pub struct PiperTts {
    tts: OfflineTts,
    name: String,
}

impl PiperTts {
    /// `lexicon` gives pronunciations (sherpa-onnx 2 no longer uses espeak-ng); None uses the folder's own, if any.
    pub fn load(dir: &Path, lexicon: Option<&Path>) -> Result<Self, TtsError> {
        let fail = |reason: &str| TtsError::Load { path: dir.to_string_lossy().into_owned(), reason: reason.into() };
        let model = std::fs::read_dir(dir)
            .map_err(|e| fail(&e.to_string()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().is_some_and(|x| x == "onnx"))
            .ok_or_else(|| fail("no .onnx model in the folder"))?;
        let name = model.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8) as i32);
        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                vits: OfflineTtsVitsModelConfig {
                    model: s(&model),
                    tokens: s(&dir.join("tokens.txt")),
                    lexicon: lexicon.and_then(s),
                    ..Default::default()
                },
                num_threads: threads,
                ..Default::default()
            },
            max_num_sentences: 1,
            ..Default::default()
        };
        let tts = OfflineTts::create(&config).ok_or_else(|| fail("sherpa-onnx could not create the Piper engine"))?;
        Ok(Self { tts, name })
    }
}

impl TextToSpeech for PiperTts {
    fn voices(&self) -> Vec<Voice> {
        let n = self.tts.num_speakers().max(1);
        (0..n).map(|i| Voice { speaker: i, name: if n == 1 { self.name.clone() } else { format!("{} #{i}", self.name) } }).collect()
    }

    fn synthesize(&self, text: &str, speaker: i32) -> Result<Speech, TtsError> {
        let config = GenerationConfig { sid: speaker, ..Default::default() };
        let audio = self
            .tts
            .generate_with_config(text, &config, None::<fn(&[f32], f32) -> bool>)
            .ok_or(TtsError::Failed { speaker })?;
        Ok(Speech { samples: audio.samples().to_vec(), sample_rate: audio.sample_rate() as u32 })
    }
}

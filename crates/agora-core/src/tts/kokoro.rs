use std::path::Path;

use sherpa_onnx::{GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig, OfflineTtsModelConfig};

use super::{Speech, TextToSpeech, TtsError, Voice};

/// Kokoro through sherpa-onnx, from an extracted `kokoro-multi-lang-v1_0` folder.
pub struct KokoroTts {
    tts: OfflineTts,
}

/// Speaker names of `kokoro-multi-lang-v1_0`, in speaker-id order; only the English ones (ids 0–27) are offered.
const ENGLISH_VOICES: [&str; 28] = [
    "af_alloy", "af_aoede", "af_bella", "af_heart", "af_jessica", "af_kore", "af_nicole", "af_nova", "af_river",
    "af_sarah", "af_sky", "am_adam", "am_echo", "am_eric", "am_fenrir", "am_liam", "am_michael", "am_onyx",
    "am_puck", "am_santa", "bf_alice", "bf_emma", "bf_isabella", "bf_lily", "bm_daniel", "bm_fable", "bm_george",
    "bm_lewis",
];

/// The speaker number of a Kokoro English voice id such as "af_heart".
pub fn kokoro_speaker(id: &str) -> Option<i32> {
    ENGLISH_VOICES.iter().position(|v| *v == id).map(|i| i as i32)
}

/// The English voices, with readable names ("Heart, American female").
pub fn kokoro_voices() -> Vec<Voice> {
    ENGLISH_VOICES
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let accent = if id.starts_with('a') { "American" } else { "British" };
            let gender = if id.as_bytes()[1] == b'f' { "female" } else { "male" };
            let mut name = id[3..].to_string();
            name[..1].make_ascii_uppercase();
            Voice { speaker: i as i32, name: format!("{name}, {accent} {gender}") }
        })
        .collect()
}

impl KokoroTts {
    pub fn load(dir: &Path) -> Result<Self, TtsError> {
        let file = |name: &str| Some(dir.join(name).to_string_lossy().into_owned());
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8) as i32);
        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                kokoro: OfflineTtsKokoroModelConfig {
                    model: file("model.onnx"),
                    voices: file("voices.bin"),
                    tokens: file("tokens.txt"),
                    lexicon: file("lexicon-us-en.txt"),
                    lang: Some("en-us".into()),
                    ..Default::default()
                },
                num_threads: threads,
                ..Default::default()
            },
            max_num_sentences: 1,
            ..Default::default()
        };
        let tts = OfflineTts::create(&config).ok_or_else(|| TtsError::Load {
            path: dir.to_string_lossy().into_owned(),
            reason: "sherpa-onnx could not create the Kokoro engine".into(),
        })?;
        Ok(Self { tts })
    }
}

impl TextToSpeech for KokoroTts {
    fn voices(&self) -> Vec<Voice> {
        kokoro_voices()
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

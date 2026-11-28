//! Builds speech engines from settings and persona voices, loading each model once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::assets::{self, AssetKind, Paths};
use crate::model::VoiceRef;
use crate::pronounce::Pronouncer;
use crate::stt::{SpeechToText, WhisperStt};
use crate::tts::{KokoroTts, TextToSpeech};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown {what}: {id}")]
    Unknown { what: &'static str, id: String },
    #[error("the {0} model is not downloaded yet")]
    NotInstalled(&'static str),
    #[error("{0}")]
    Load(String),
}

/// What the conversation logic needs from the speech engines (real ones, or fakes in tests).
pub trait SpeechEngines: Send + Sync {
    fn stt(&self, id: &str) -> Result<Arc<dyn SpeechToText>, EngineError>;
    fn tts(&self, voice: &VoiceRef) -> Result<Arc<dyn TextToSpeech>, EngineError>;
    /// Turns text into words `voice` can say; `user_overrides` are my "word = spoken" lines.
    fn pronouncer(&self, voice: &VoiceRef, user_overrides: &str) -> Result<Arc<Pronouncer>, EngineError>;
}

/// Loaded engines, shared and cached (models take a second or more to load).
pub struct Engines {
    paths: Paths,
    stt: Mutex<Option<(String, Arc<dyn SpeechToText>)>>,
    tts: Mutex<HashMap<String, Arc<dyn TextToSpeech>>>,
    pronouncers: Mutex<HashMap<String, (String, Arc<Pronouncer>)>>,
}

impl Engines {
    pub fn new(paths: Paths) -> Self {
        Self { paths, stt: Mutex::new(None), tts: Mutex::new(HashMap::new()), pronouncers: Mutex::new(HashMap::new()) }
    }

    /// Drops any engine loaded from model `id` (after the model was deleted or downloaded again).
    pub fn forget(&self, id: &str) {
        let mut stt = self.stt.lock().unwrap();
        if stt.as_ref().is_some_and(|(cid, _)| cid == id) {
            *stt = None;
        }
        self.tts.lock().unwrap().retain(|k, _| !k.ends_with(&format!("/{id}")));
        self.pronouncers.lock().unwrap().retain(|k, _| !k.ends_with(&format!("/{id}")));
    }
}

impl SpeechEngines for Engines {

    /// Speech recognition with the catalog model `id` (e.g. "whisper-small.en").
    fn stt(&self, id: &str) -> Result<Arc<dyn SpeechToText>, EngineError> {
        let mut cached = self.stt.lock().unwrap();
        if let Some((cid, e)) = cached.as_ref()
            && cid == id
        {
            return Ok(e.clone());
        }
        let asset = assets::find(id)
            .filter(|a| a.kind == AssetKind::Whisper)
            .ok_or_else(|| EngineError::Unknown { what: "speech model", id: id.into() })?;
        if !self.paths.is_installed(asset) {
            return Err(EngineError::NotInstalled(asset.label));
        }
        let engine: Arc<dyn SpeechToText> =
            Arc::new(WhisperStt::load(&self.paths.asset(asset)).map_err(|e| EngineError::Load(e.to_string()))?);
        *cached = Some((id.into(), engine.clone()));
        Ok(engine)
    }

    /// The voice engine for a persona's voice.
    fn tts(&self, voice: &VoiceRef) -> Result<Arc<dyn TextToSpeech>, EngineError> {
        let key = format!("{}/{}", voice.engine, voice.model);
        if let Some(e) = self.tts.lock().unwrap().get(&key) {
            return Ok(e.clone());
        }
        let engine: Arc<dyn TextToSpeech> = match voice.engine.as_str() {
            "kokoro" => {
                let asset = assets::find(&voice.model)
                    .filter(|a| a.kind == AssetKind::Kokoro)
                    .ok_or_else(|| EngineError::Unknown { what: "voice model", id: voice.model.clone() })?;
                if !self.paths.is_installed(asset) {
                    return Err(EngineError::NotInstalled(asset.label));
                }
                Arc::new(KokoroTts::load(&self.paths.asset(asset)).map_err(|e| EngineError::Load(e.to_string()))?)
            }
            other => return Err(EngineError::Unknown { what: "voice engine", id: other.into() }),
        };
        self.tts.lock().unwrap().insert(key, engine.clone());
        Ok(engine)
    }

    fn pronouncer(&self, voice: &VoiceRef, user_overrides: &str) -> Result<Arc<Pronouncer>, EngineError> {
        let key = format!("{}/{}", voice.engine, voice.model);
        if let Some((o, p)) = self.pronouncers.lock().unwrap().get(&key)
            && o == user_overrides
        {
            return Ok(p.clone());
        }
        let p = match voice.engine.as_str() {
            "kokoro" => {
                let asset = assets::find(&voice.model)
                    .ok_or_else(|| EngineError::Unknown { what: "voice model", id: voice.model.clone() })?;
                let lexicon = self.paths.asset(asset).join("lexicon-us-en.txt");
                Pronouncer::from_lexicon(&lexicon, user_overrides).map_err(|e| EngineError::Load(e.to_string()))?
            }
            other => return Err(EngineError::Unknown { what: "voice engine", id: other.into() }),
        };
        let p = Arc::new(p);
        self.pronouncers.lock().unwrap().insert(key, (user_overrides.into(), p.clone()));
        Ok(p)
    }
}

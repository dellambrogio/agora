//! Wires the core's services together for the Linux app.

use std::sync::{Arc, Mutex, MutexGuard};

use agora_core::assets::{self, Paths};
use agora_core::audio::{CpalInput, CpalListener, CpalOutput};
use agora_core::factory::Engines;
use agora_core::llm::{ClaudeClient, ClaudeModerator};
use agora_core::secrets::{KeyringStore, SecretStore, UnavailableStore};
use agora_core::session::Services;
use agora_core::store::Store;

pub struct Core {
    /// Runs the core's async work (Claude requests, sessions, downloads).
    pub rt: tokio::runtime::Runtime,
    pub paths: Paths,
    pub services: Arc<Services>,
    pub engines: Arc<Engines>,
    pub secrets: Arc<dyn SecretStore>,
    pub audio_out: Arc<CpalOutput>,
}

impl Core {
    pub fn open() -> Result<Self, String> {
        let paths = Paths::default_for_user().ok_or("no home folder found")?;
        std::fs::create_dir_all(paths.models()).map_err(|e| format!("cannot create {}: {e}", paths.root.display()))?;
        let store = Store::open(&paths.database()).map_err(|e| e.to_string())?;
        // Gallery faces for personas that had none (once).
        if let Err(e) = agora_core::gallery::fill_missing_avatars(&store) {
            eprintln!("could not add the gallery faces: {e}");
        }
        let secrets: Arc<dyn SecretStore> = match KeyringStore::new() {
            Ok(k) => Arc::new(k),
            Err(e) => {
                eprintln!("{e}");
                Arc::new(UnavailableStore)
            }
        };
        let engines = Arc::new(Engines::new(paths.clone()));
        let audio_out = Arc::new(CpalOutput::new());
        let services = Arc::new(Services {
            store: Arc::new(Mutex::new(store)),
            llm: Arc::new(ClaudeClient::new(secrets.clone())),
            moderator: Arc::new(ClaudeModerator::new(secrets.clone())),
            engines: engines.clone(),
            audio_in: Arc::new(CpalInput::new()),
            audio_out: audio_out.clone(),
            listener: Arc::new(CpalListener::new(audio_out.clone(), paths.asset(assets::find(assets::DEFAULT_VAD).expect("in catalog")))),
            latency_log: Some(paths.root.join("latency.log")),
        });
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())?;
        Ok(Self { rt, paths, services, engines, secrets, audio_out })
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.services.store.lock().unwrap()
    }
}

//! agora-core for the Android app, through UniFFI. Kotlin gets one `Agora` object (personas, calls, gallery,
//! settings, models, key) and a `Call` per open call; events come back through callback interfaces it implements.
//! Everything here is a thin translation: the behaviour lives in agora-core, shared with the Linux app.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use agora_core::assets::{self, AssetKind, CATALOG, Paths};
use agora_core::audio::{AudioOut, CpalInput, CpalListener, CpalOutput};
use agora_core::factory::{Engines, SpeechEngines};
use agora_core::gallery::gallery;
use agora_core::llm::{ClaudeClient, ClaudeModerator};
use agora_core::model::{LlmModel, Message, Persona, PersonaDraft, VoiceRef};
use agora_core::secrets::{SecretError, SecretStore, parse_api_key};
use agora_core::session::{Services, Session, SessionEvent, TurnState};
use agora_core::settings::Settings;
use agora_core::store::Store;
use agora_core::tts::kokoro_voices;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum AgoraError {
    #[error("{reason}")]
    Failed { reason: String },
}

fn fail(e: impl std::fmt::Display) -> AgoraError {
    AgoraError::Failed { reason: e.to_string() }
}

type Result<T> = std::result::Result<T, AgoraError>;

// --- what Kotlin implements ---

/// Keeps the API key (Kotlin: encrypted with an Android Keystore key).
#[uniffi::export(with_foreign)]
pub trait KeyVault: Send + Sync {
    fn load(&self) -> Option<String>;
    fn save(&self, key: String) -> bool;
    fn clear(&self);
}

#[uniffi::export(with_foreign)]
pub trait CallObserver: Send + Sync {
    /// Called on a background thread.
    fn on_event(&self, event: CallEvent);
}

#[uniffi::export(with_foreign)]
pub trait DownloadObserver: Send + Sync {
    fn progress(&self, done: u64, total: u64);
    /// `error` is None on success.
    fn finished(&self, error: Option<String>);
}

struct VaultStore(Arc<dyn KeyVault>);

impl SecretStore for VaultStore {
    fn api_key(&self) -> std::result::Result<Option<String>, SecretError> {
        Ok(self.0.load())
    }
    fn set_api_key(&self, key: &str) -> std::result::Result<(), SecretError> {
        let key = parse_api_key(key)?;
        if self.0.save(key) { Ok(()) } else { Err(SecretError::Keyring("could not store the key".into())) }
    }
    fn delete_api_key(&self) -> std::result::Result<(), SecretError> {
        self.0.clear();
        Ok(())
    }
}

// --- records ---

#[derive(uniffi::Record)]
pub struct PersonaInfo {
    pub id: i64,
    pub name: String,
    pub system_prompt: String,
    /// Kokoro speaker number (see `voices`).
    pub speaker: i32,
    /// Claude model id.
    pub model: String,
    pub model_label: String,
    pub topic_words: String,
    /// Picture (PNG), or None for initials.
    pub avatar: Option<Vec<u8>>,
}

impl PersonaInfo {
    fn new(p: &Persona, avatar: Option<Vec<u8>>) -> Self {
        Self {
            id: p.id,
            name: p.name.clone(),
            system_prompt: p.system_prompt.clone(),
            speaker: p.voice.speaker,
            model: p.model.api_id().into(),
            model_label: p.model.label().into(),
            topic_words: p.topic_words.clone(),
            avatar,
        }
    }
}

#[derive(uniffi::Record)]
pub struct PersonaFields {
    pub name: String,
    pub system_prompt: String,
    pub speaker: i32,
    pub model: String,
    pub topic_words: String,
}

impl PersonaFields {
    fn draft(&self) -> PersonaDraft {
        PersonaDraft {
            name: self.name.trim().into(),
            system_prompt: self.system_prompt.trim().into(),
            voice: VoiceRef { speaker: self.speaker, ..VoiceRef::default() },
            model: LlmModel::from_api_id(&self.model).unwrap_or_default(),
            topic_words: self.topic_words.trim().into(),
        }
    }
}

#[derive(uniffi::Record)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

#[derive(uniffi::Record)]
pub struct VoiceInfo {
    pub speaker: i32,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct GalleryItem {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub speaker: i32,
    pub added: bool,
    /// The face (PNG).
    pub avatar: Vec<u8>,
}

#[derive(uniffi::Record)]
pub struct CallSummary {
    pub id: i64,
    pub title: String,
    /// The personas' names, joined.
    pub names: String,
    pub participants: Vec<i64>,
    pub updated_at: i64,
    /// The first persona's picture (PNG), if any.
    pub avatar: Option<Vec<u8>>,
}

#[derive(uniffi::Record)]
pub struct MessageInfo {
    pub id: i64,
    /// None: me.
    pub speaker: Option<i64>,
    pub speaker_name: String,
    pub text: String,
    pub interrupted: bool,
}

#[derive(uniffi::Record)]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    /// "whisper", "kokoro" or "vad".
    pub kind: String,
    pub size: u64,
    pub installed: bool,
    /// Needed to work (downloaded on first start).
    pub required: bool,
}

#[derive(uniffi::Record)]
pub struct SettingsInfo {
    pub stt_model: String,
    pub muted: bool,
    pub pronunciations: String,
    pub hands_free: bool,
}

#[derive(uniffi::Enum)]
pub enum CallState {
    Idle,
    Recording,
    Transcribing,
    Choosing,
    Thinking { persona: i64 },
    Speaking { persona: i64 },
}

impl From<TurnState> for CallState {
    fn from(s: TurnState) -> Self {
        match s {
            TurnState::Idle => Self::Idle,
            TurnState::Recording => Self::Recording,
            TurnState::Transcribing => Self::Transcribing,
            TurnState::Choosing => Self::Choosing,
            TurnState::Thinking(p) => Self::Thinking { persona: p },
            TurnState::Speaking(p) => Self::Speaking { persona: p },
        }
    }
}

#[derive(uniffi::Enum)]
pub enum CallEvent {
    State { state: CallState },
    UserMessage { message: MessageInfo },
    AssistantDelta { persona: i64, text: String },
    AssistantDone { message: MessageInfo },
    Error { message: String, retryable: bool },
    NothingHeard,
    Spelled { words: Vec<String> },
    Listening { on: bool },
    Latency { transcription_ms: Option<u64>, first_text_ms: Option<u64>, first_audio_ms: Option<u64> },
}

// --- the app ---

#[derive(uniffi::Object)]
pub struct Agora {
    rt: tokio::runtime::Runtime,
    paths: Paths,
    services: Arc<Services>,
    engines: Arc<Engines>,
    secrets: Arc<dyn SecretStore>,
    audio_out: Arc<CpalOutput>,
}

impl Agora {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.services.store.lock().unwrap()
    }

    fn names(&self) -> HashMap<i64, String> {
        self.store().personas().unwrap_or_default().into_iter().map(|p| (p.id, p.name)).collect()
    }

    fn message(m: &Message, names: &HashMap<i64, String>) -> MessageInfo {
        MessageInfo {
            id: m.id,
            speaker: m.speaker,
            speaker_name: m.speaker.map_or_else(|| "You".into(), |p| names.get(&p).cloned().unwrap_or_else(|| "Someone".into())),
            text: m.text.clone(),
            interrupted: m.interrupted,
        }
    }
}

#[uniffi::export]
impl Agora {
    /// Opens the app's data in `data_dir` (Kotlin: `filesDir`).
    #[uniffi::constructor]
    pub fn new(data_dir: String, vault: Arc<dyn KeyVault>) -> Result<Arc<Self>> {
        let paths = Paths::new(data_dir);
        std::fs::create_dir_all(paths.models()).map_err(fail)?;
        let store = Store::open(&paths.database()).map_err(fail)?;
        let _ = agora_core::gallery::fill_missing_avatars(&store); // gallery faces for personas without one (once)
        let secrets: Arc<dyn SecretStore> = Arc::new(VaultStore(vault));
        let engines = Arc::new(Engines::new(paths.clone()));
        let audio_out = Arc::new(CpalOutput::new());
        let vad = assets::find(assets::DEFAULT_VAD).map(|a| paths.asset(a)).unwrap_or_default();
        let services = Arc::new(Services {
            store: Arc::new(Mutex::new(store)),
            llm: Arc::new(ClaudeClient::new(secrets.clone())),
            moderator: Arc::new(ClaudeModerator::new(secrets.clone())),
            engines: engines.clone(),
            audio_in: Arc::new(CpalInput::new()),
            audio_out: audio_out.clone(),
            listener: Arc::new(CpalListener::new(audio_out.clone(), vad)),
            latency_log: Some(paths.root.join("latency.log")),
        });
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(fail)?;
        Ok(Arc::new(Self { rt, paths, services, engines, secrets, audio_out }))
    }

    // key

    pub fn has_key(&self) -> bool {
        matches!(self.secrets.api_key(), Ok(Some(_)))
    }
    /// Accepts the key alone or `ANTHROPIC_API_KEY=...`; checks its shape.
    pub fn set_key(&self, raw: String) -> Result<()> {
        self.secrets.set_api_key(&raw).map_err(fail)
    }
    pub fn remove_key(&self) {
        let _ = self.secrets.delete_api_key();
    }

    // personas

    pub fn personas(&self) -> Vec<PersonaInfo> {
        let store = self.store();
        let mut pictures = store.avatars().unwrap_or_default();
        store.personas().unwrap_or_default().iter().map(|p| PersonaInfo::new(p, pictures.remove(&p.id))).collect()
    }
    /// Turns a picked picture (PNG, JPEG, WebP) into an avatar (square PNG), to show and then save.
    pub fn avatar_from_image(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        agora_core::avatar::from_image(&bytes).map_err(fail)
    }
    /// Sets (an avatar from `avatar_from_image`) or removes a persona's picture.
    pub fn set_avatar(&self, id: i64, png: Option<Vec<u8>>) -> Result<()> {
        self.store().set_avatar(id, png.as_deref()).map_err(fail)
    }
    pub fn create_persona(&self, fields: PersonaFields) -> Result<i64> {
        self.store().create_persona(&fields.draft()).map(|p| p.id).map_err(fail)
    }
    pub fn update_persona(&self, id: i64, fields: PersonaFields) -> Result<()> {
        self.store().update_persona(id, &fields.draft()).map(|_| ()).map_err(fail)
    }
    /// Deletes the persona and its conversations.
    pub fn delete_persona(&self, id: i64) -> Result<()> {
        self.store().delete_persona(id).map_err(fail)
    }
    pub fn voices(&self) -> Vec<VoiceInfo> {
        kokoro_voices().into_iter().map(|v| VoiceInfo { speaker: v.speaker, name: v.name }).collect()
    }
    pub fn llm_models(&self) -> Vec<Choice> {
        LlmModel::ALL.iter().map(|m| Choice { id: m.api_id().into(), label: m.label().into() }).collect()
    }
    /// Says `text` in a voice (blocks until the sample is queued: call it off the main thread).
    pub fn play_sample(&self, speaker: i32, text: String) -> Result<()> {
        let voice = VoiceRef { speaker, ..VoiceRef::default() };
        let overrides = Settings::load(&self.store()).map(|s| s.pronunciations).unwrap_or_default();
        let tts = self.engines.tts(&voice).map_err(fail)?;
        let spoken = self.engines.pronouncer(&voice, &overrides).map_err(fail)?.speakable(&text);
        let speech = tts.synthesize(&spoken.text, speaker).map_err(fail)?;
        self.audio_out.play(speech, Box::new(|_| {})).map_err(fail)
    }

    // gallery

    pub fn gallery(&self) -> Vec<GalleryItem> {
        let mine = self.store().personas().unwrap_or_default();
        gallery()
            .iter()
            .enumerate()
            .map(|(i, g)| GalleryItem {
                index: i as u32,
                name: g.name.clone(),
                description: g.description.clone(),
                speaker: g.draft.voice.speaker,
                added: g.is_added(&mine),
                avatar: g.avatar(),
            })
            .collect()
    }
    pub fn add_from_gallery(&self, index: u32) -> Result<i64> {
        let g = gallery().get(index as usize).ok_or_else(|| fail("no such gallery persona"))?;
        g.add_to(&self.store()).map(|p| p.id).map_err(fail)
    }

    // calls (conversations)

    pub fn calls(&self) -> Vec<CallSummary> {
        let store = self.store();
        let pictures = store.avatars().unwrap_or_default();
        store
            .conversations()
            .unwrap_or_default()
            .into_iter()
            .map(|c| CallSummary {
                avatar: c.participants.first().and_then(|p| pictures.get(p)).cloned(),
                names: c.participants.iter().filter_map(|p| store.persona(*p).ok()).map(|p| p.name).collect::<Vec<_>>().join(", "),
                id: c.id,
                title: c.title,
                participants: c.participants,
                updated_at: c.updated_at,
            })
            .collect()
    }
    pub fn create_call(&self, personas: Vec<i64>) -> Result<i64> {
        self.store().create_conversation(&personas).map(|c| c.id).map_err(fail)
    }
    pub fn rename_call(&self, id: i64, title: String) -> Result<()> {
        self.store().rename_conversation(id, title.trim()).map_err(fail)
    }
    pub fn delete_call(&self, id: i64) -> Result<()> {
        self.store().delete_conversation(id).map_err(fail)
    }
    pub fn add_participant(&self, call: i64, persona: i64) -> Result<()> {
        self.store().add_participant(call, persona).map_err(fail)
    }
    pub fn call_personas(&self, call: i64) -> Vec<PersonaInfo> {
        let store = self.store();
        let Ok(c) = store.conversation(call) else { return Vec::new() };
        let mut pictures = store.avatars().unwrap_or_default();
        c.participants.iter().filter_map(|p| store.persona(*p).ok()).map(|p| PersonaInfo::new(&p, pictures.remove(&p.id))).collect()
    }
    pub fn messages(&self, call: i64) -> Vec<MessageInfo> {
        let names = self.names();
        self.store().messages(call).unwrap_or_default().iter().map(|m| Self::message(m, &names)).collect()
    }

    /// Opens a call: events go to `observer` until `Call::end`.
    pub fn start_call(&self, call: i64, observer: Arc<dyn CallObserver>) -> Arc<Call> {
        let _guard = self.rt.enter();
        let store = self.services.store.clone();
        let session = Session::start(self.services.clone(), call, move |e| {
            let names = || -> HashMap<i64, String> {
                store.lock().unwrap().personas().unwrap_or_default().into_iter().map(|p| (p.id, p.name)).collect()
            };
            let event = match e {
                SessionEvent::State(s) => CallEvent::State { state: s.into() },
                SessionEvent::UserMessage(m) => CallEvent::UserMessage { message: Agora::message(&m, &names()) },
                SessionEvent::AssistantDelta { persona, text } => CallEvent::AssistantDelta { persona, text },
                SessionEvent::AssistantDone(m) => CallEvent::AssistantDone { message: Agora::message(&m, &names()) },
                SessionEvent::Error { message, retryable } => CallEvent::Error { message, retryable },
                SessionEvent::NothingHeard => CallEvent::NothingHeard,
                SessionEvent::Spelled(words) => CallEvent::Spelled { words },
                SessionEvent::Listening(on) => CallEvent::Listening { on },
                SessionEvent::Latency(l) => {
                    let ms = |d: Option<std::time::Duration>| d.map(|d| d.as_millis() as u64);
                    CallEvent::Latency {
                        transcription_ms: ms(l.transcription),
                        first_text_ms: ms(l.first_text),
                        first_audio_ms: ms(l.first_audio),
                    }
                }
            };
            observer.on_event(event);
        });
        Arc::new(Call { session: Mutex::new(Some(session)) })
    }

    // settings

    pub fn settings(&self) -> SettingsInfo {
        let s = Settings::load(&self.store()).unwrap_or_default();
        SettingsInfo { stt_model: s.stt_model, muted: s.muted, pronunciations: s.pronunciations, hands_free: s.hands_free }
    }
    pub fn save_settings(&self, s: SettingsInfo) -> Result<()> {
        let settings = Settings { stt_model: s.stt_model, muted: s.muted, pronunciations: s.pronunciations, hands_free: s.hands_free };
        settings.save(&self.store()).map_err(fail)
    }

    // speech models

    pub fn models(&self) -> Vec<ModelInfo> {
        CATALOG
            .iter()
            .map(|a| ModelInfo {
                id: a.id.into(),
                label: a.label.into(),
                kind: match a.kind {
                    AssetKind::Whisper => "whisper",
                    AssetKind::Kokoro => "kokoro",
                    AssetKind::Vad => "vad",
                }
                .into(),
                size: a.size,
                installed: self.paths.is_installed(a),
                required: assets::DEFAULTS.contains(&a.id),
            })
            .collect()
    }
    /// Downloads a model in the background; progress and the outcome go to `observer`.
    pub fn download_model(&self, id: String, observer: Arc<dyn DownloadObserver>) {
        let (paths, engines) = (self.paths.clone(), self.engines.clone());
        self.rt.spawn(async move {
            let Some(asset) = assets::find(&id) else { return observer.finished(Some(format!("unknown model {id}"))) };
            let mut last = 0u64;
            let result = paths
                .download(asset, |done, total| {
                    // About every megabyte is enough for a progress bar.
                    if done - last >= 1 << 20 || done == total {
                        last = done;
                        observer.progress(done, total);
                    }
                })
                .await;
            engines.forget(&id);
            observer.finished(result.err().map(|e| e.to_string()));
        });
    }
    pub fn delete_model(&self, id: String) -> Result<()> {
        let asset = assets::find(&id).ok_or_else(|| fail("unknown model"))?;
        self.engines.forget(&id);
        self.paths.delete(asset).map_err(fail)
    }
}

/// An open call. `end` closes it (microphone off, reply cancelled, what I heard kept).
#[derive(uniffi::Object)]
pub struct Call {
    session: Mutex<Option<Session>>,
}

impl Call {
    fn with(&self, f: impl FnOnce(&Session)) {
        if let Some(s) = self.session.lock().unwrap().as_ref() {
            f(s);
        }
    }
}

#[uniffi::export]
impl Call {
    pub fn talk_pressed(&self) {
        self.with(Session::talk_pressed);
    }
    pub fn talk_released(&self) {
        self.with(Session::talk_released);
    }
    pub fn send_text(&self, text: String) {
        self.with(|s| s.send_text(&text));
    }
    pub fn interrupt(&self) {
        self.with(Session::interrupt);
    }
    pub fn set_muted(&self, muted: bool) {
        self.with(|s| s.set_muted(muted));
    }
    pub fn listen(&self, on: bool) {
        self.with(|s| s.listen(on));
    }
    pub fn retry(&self) {
        self.with(Session::retry);
    }
    pub fn end(&self) {
        self.session.lock().unwrap().take();
    }
}

// --- JNI: things UniFFI can't do ---

/// Called once at startup from Kotlin (`Native.init(context)`), for the parts of the core that call into the JVM:
/// the audio library (cpal lists audio devices through Android's AudioManager, found via `ndk_context`) and the
/// HTTPS client (certificates are checked by Android's verifier).
#[cfg(target_os = "android")]
#[jni::jni_mangle("dev.agora.android.Native")]
pub fn init<'caller>(
    mut unowned_env: jni::EnvUnowned<'caller>,
    _class: jni::objects::JClass<'caller>,
    context: jni::objects::JObject<'caller>,
) {
    use jni::errors::ThrowRuntimeExAndDefault;
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let vm = env.get_java_vm()?;
            // The context must outlive this call: a global reference, kept for the life of the process.
            let global = env.new_global_ref(&context)?;
            // SAFETY: both pointers stay valid for the whole process (the VM, and a leaked global reference).
            unsafe { ndk_context::initialize_android_context(vm.get_raw().cast(), global.into_raw().cast()) };
            rustls_platform_verifier::android::init_with_env(env, context)
        })
        .resolve::<ThrowRuntimeExAndDefault>();
}

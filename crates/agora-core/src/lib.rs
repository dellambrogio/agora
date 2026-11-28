//! Agora core: personas, conversations, Claude client, speech and turn logic. No UI code here.

pub mod address;
pub mod assets;
pub mod audio;
pub mod factory;
pub mod gallery;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
pub mod llm;
pub mod model;
pub mod pronounce;
pub mod prompts;
pub mod secrets;
pub mod session;
pub mod settings;
pub mod speech;
pub mod store;
pub mod stt;
pub mod tts;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

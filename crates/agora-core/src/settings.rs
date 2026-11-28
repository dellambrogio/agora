//! App settings, kept in the database's `settings` table.

use crate::assets::DEFAULT_WHISPER;
use crate::store::{Result, Store};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Catalog id of the Whisper model.
    pub stt_model: String,
    /// Speech output off (text only).
    pub muted: bool,
    /// My own pronunciations, "word = spoken words" per line.
    pub pronunciations: String,
    /// Mic mode: always listening (true) or push-to-talk (false).
    pub hands_free: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { stt_model: DEFAULT_WHISPER.into(), muted: false, pronunciations: String::new(), hands_free: true }
    }
}

impl Settings {
    pub fn load(store: &Store) -> Result<Self> {
        let d = Self::default();
        Ok(Self {
            stt_model: store.setting("stt_model")?.unwrap_or(d.stt_model),
            muted: store.setting("muted")?.map_or(d.muted, |v| v == "true"),
            pronunciations: store.setting("pronunciations")?.unwrap_or(d.pronunciations),
            hands_free: store.setting("hands_free")?.map_or(d.hands_free, |v| v == "true"),
        })
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        store.set_setting("stt_model", &self.stt_model)?;
        store.set_setting("muted", if self.muted { "true" } else { "false" })?;
        store.set_setting("pronunciations", &self.pronunciations)?;
        store.set_setting("hands_free", if self.hands_free { "true" } else { "false" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_then_round_trip() {
        let s = Store::in_memory(|| 0).unwrap();
        assert_eq!(Settings::load(&s).unwrap(), Settings::default());
        let changed = Settings { stt_model: "whisper-base.en".into(), muted: true, pronunciations: "Siobhan = shiv on".into(), hands_free: false };
        changed.save(&s).unwrap();
        assert_eq!(Settings::load(&s).unwrap(), changed);
    }
}

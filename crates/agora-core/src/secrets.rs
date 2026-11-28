//! Where the Anthropic API key lives. Never in the database, logs or config files.

use std::sync::Mutex;

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error(
        "no keyring service is running (Secret Service, e.g. gnome-keyring): start one so the API key can be stored safely"
    )]
    NoKeyring,
    #[error("keyring error: {0}")]
    Keyring(String),
    #[error("that doesn't look like an Anthropic API key (sk-ant-...)")]
    InvalidKey,
}

pub trait SecretStore: Send + Sync {
    fn api_key(&self) -> Result<Option<String>, SecretError>;
    fn set_api_key(&self, key: &str) -> Result<(), SecretError>;
    fn delete_api_key(&self) -> Result<(), SecretError>;
}

/// Cleans up a pasted or piped key with the same rules as `tools/set-key.sh`: accepts the key alone or
/// `ANTHROPIC_API_KEY=...` (optionally with `export` and quotes), drops whitespace, and checks its shape.
pub fn parse_api_key(raw: &str) -> Result<String, SecretError> {
    let line = raw.lines().map(str::trim).find(|l| l.contains("sk-ant-")).unwrap_or("");
    let line = line.strip_prefix("export ").unwrap_or(line).trim();
    let line = line.strip_prefix("ANTHROPIC_API_KEY=").unwrap_or(line);
    let key: String = line.trim_matches(|c| c == '"' || c == '\'').chars().filter(|c| !c.is_whitespace()).collect();
    let valid = key.starts_with("sk-ant-")
        && key.len() > "sk-ant-".len()
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if valid { Ok(key) } else { Err(SecretError::InvalidKey) }
}

/// The system keyring through Secret Service (gnome-keyring, KWallet).
#[cfg(target_os = "linux")]
pub struct KeyringStore {
    store: std::sync::Arc<keyring_core::CredentialStore>,
}

#[cfg(target_os = "linux")]
impl KeyringStore {
    const SERVICE: &str = "agora";
    const USER: &str = "anthropic-api-key";

    pub fn new() -> Result<Self, SecretError> {
        let store = zbus_secret_service_keyring_store::Store::new().map_err(|_| SecretError::NoKeyring)?;
        Ok(Self { store })
    }

    fn entry(&self) -> Result<keyring_core::Entry, SecretError> {
        keyring_core::Entry::new_in_store(&self.store, Self::SERVICE, Self::USER).map_err(map_err)
    }
}

#[cfg(target_os = "linux")]
fn map_err(e: keyring_core::Error) -> SecretError {
    match e {
        keyring_core::Error::NoStorageAccess(_) => SecretError::NoKeyring,
        // The platform error may describe the request, never the secret itself.
        other => SecretError::Keyring(other.to_string()),
    }
}

#[cfg(target_os = "linux")]
impl SecretStore for KeyringStore {
    fn api_key(&self) -> Result<Option<String>, SecretError> {
        match self.entry()?.get_password() {
            Ok(k) => Ok(Some(k)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(map_err(e)),
        }
    }

    fn set_api_key(&self, key: &str) -> Result<(), SecretError> {
        self.entry()?.set_password(&parse_api_key(key)?).map_err(map_err)
    }

    fn delete_api_key(&self) -> Result<(), SecretError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }
}

/// Used when no keyring service is available: every call explains why.
pub struct UnavailableStore;

impl SecretStore for UnavailableStore {
    fn api_key(&self) -> Result<Option<String>, SecretError> {
        Err(SecretError::NoKeyring)
    }
    fn set_api_key(&self, _key: &str) -> Result<(), SecretError> {
        Err(SecretError::NoKeyring)
    }
    fn delete_api_key(&self) -> Result<(), SecretError> {
        Err(SecretError::NoKeyring)
    }
}

/// In-memory store for tests.
#[derive(Default)]
pub struct MemoryStore(Mutex<Option<String>>);

impl SecretStore for MemoryStore {
    fn api_key(&self) -> Result<Option<String>, SecretError> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn set_api_key(&self, key: &str) -> Result<(), SecretError> {
        *self.0.lock().unwrap() = Some(parse_api_key(key)?);
        Ok(())
    }
    fn delete_api_key(&self) -> Result<(), SecretError> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_formats() {
        let k = "sk-ant-api03-abc_DEF-123";
        for raw in [
            k.to_string(),
            format!("  {k}\n"),
            format!("ANTHROPIC_API_KEY={k}"),
            format!("export ANTHROPIC_API_KEY=\"{k}\""),
            format!("# my key\nANTHROPIC_API_KEY='{k}'\n"),
        ] {
            assert_eq!(parse_api_key(&raw).unwrap(), k, "{raw:?}");
        }
    }

    #[test]
    fn rejects_non_keys() {
        for raw in ["", "hello", "sk-ant-", "sk-ant-abc$def", "sk-other-123"] {
            assert!(parse_api_key(raw).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn memory_store_round_trip() {
        let s = MemoryStore::default();
        assert_eq!(s.api_key().unwrap(), None);
        s.set_api_key("ANTHROPIC_API_KEY=sk-ant-x1").unwrap();
        assert_eq!(s.api_key().unwrap().as_deref(), Some("sk-ant-x1"));
        s.delete_api_key().unwrap();
        assert_eq!(s.api_key().unwrap(), None);
    }
}

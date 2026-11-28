//! Speech models: what exists, where it goes, downloading (with progress and a SHA-256 check) and deleting.

use std::io::Write;
use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};

/// Where the app keeps its files. On Linux: `~/.local/share/agora`; on Android the app passes its own folder.
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The platform's data folder (XDG on Linux).
    pub fn default_for_user() -> Option<Self> {
        directories::ProjectDirs::from("", "", "agora").map(|d| Self::new(d.data_dir()))
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("agora.db")
    }

    pub fn models(&self) -> PathBuf {
        self.root.join("models")
    }

    /// Where an installed asset lives (a file, or a folder for archives).
    pub fn asset(&self, a: &Asset) -> PathBuf {
        self.models().join(a.install_name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Whisper,
    Kokoro,
    /// Voice activity detection (always-on listening).
    Vad,
}

/// A downloadable model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asset {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: AssetKind,
    pub url: &'static str,
    /// Download size in bytes, shown before downloading.
    pub size: u64,
    pub sha256: &'static str,
    /// File name, or folder name for a `.tar.bz2` archive (its top folder).
    pub install_name: &'static str,
    pub archive: bool,
}

pub const CATALOG: &[Asset] = &[
    Asset {
        id: "whisper-small.en",
        label: "Whisper small (English): accurate",
        kind: AssetKind::Whisper,
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en.bin",
        size: 487_614_201,
        sha256: "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
        install_name: "ggml-small.en.bin",
        archive: false,
    },
    Asset {
        id: "whisper-base.en",
        label: "Whisper base (English): faster",
        kind: AssetKind::Whisper,
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin",
        size: 147_964_211,
        sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
        install_name: "ggml-base.en.bin",
        archive: false,
    },
    Asset {
        id: "whisper-tiny.en",
        label: "Whisper tiny (English): fastest, least accurate",
        kind: AssetKind::Whisper,
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin",
        size: 77_704_715,
        sha256: "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f",
        install_name: "ggml-tiny.en.bin",
        archive: false,
    },
    Asset {
        id: "kokoro-multi-lang-v1_0",
        label: "Kokoro voices (28 English voices)",
        kind: AssetKind::Kokoro,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-multi-lang-v1_0.tar.bz2",
        size: 349_886_476,
        sha256: "60703707bc05ccd48d60e1eb723f38b07d6e474795a0b6a588d7220400e0f7a4",
        install_name: "kokoro-multi-lang-v1_0",
        archive: true,
    },
    Asset {
        id: "silero-vad",
        label: "Silero voice detector (hears when you talk)",
        kind: AssetKind::Vad,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
        size: 643_854,
        sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
        install_name: "silero_vad.onnx",
        archive: false,
    },
];

/// Whisper small on desktop; base on phones (about 3x faster, see `stt_threads` for the measurements).
#[cfg(not(target_os = "android"))]
pub const DEFAULT_WHISPER: &str = "whisper-small.en";
#[cfg(target_os = "android")]
pub const DEFAULT_WHISPER: &str = "whisper-base.en";
pub const DEFAULT_KOKORO: &str = "kokoro-multi-lang-v1_0";
pub const DEFAULT_VAD: &str = "silero-vad";
/// What the app needs to work: downloaded on first run.
pub const DEFAULTS: [&str; 3] = [DEFAULT_WHISPER, DEFAULT_KOKORO, DEFAULT_VAD];

pub fn find(id: &str) -> Option<&'static Asset> {
    CATALOG.iter().find(|a| a.id == id)
}

/// Marker written into an extracted folder once it is complete.
const COMPLETE: &str = ".agora-complete";

#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("download failed: {0}")]
    Download(String),
    #[error("the downloaded file is damaged (checksum mismatch); please try again")]
    Checksum,
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

impl Paths {
    pub fn is_installed(&self, a: &Asset) -> bool {
        let p = self.asset(a);
        if a.archive { p.join(COMPLETE).is_file() } else { p.is_file() }
    }

    pub fn delete(&self, a: &Asset) -> Result<(), AssetError> {
        let p = self.asset(a);
        if a.archive && p.is_dir() {
            std::fs::remove_dir_all(p)?;
        } else if p.is_file() {
            std::fs::remove_file(p)?;
        }
        Ok(())
    }

    /// Downloads `a` from its URL, checks it and installs it. `progress(done, total)` is called as bytes arrive.
    /// Dropping the future cancels; a partial file is left as `.part` and overwritten next time.
    pub async fn download(&self, a: &Asset, mut progress: impl FnMut(u64, u64)) -> Result<(), AssetError> {
        let dl = self.models().join("downloads");
        std::fs::create_dir_all(&dl)?;
        let file_name = a.url.rsplit('/').next().unwrap_or(a.id);
        let part = dl.join(format!("{file_name}.part"));

        let resp = reqwest::get(a.url).await.map_err(|e| AssetError::Download(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(AssetError::Download(format!("HTTP {}", resp.status())));
        }
        let total = resp.content_length().unwrap_or(a.size);
        let mut out = std::fs::File::create(&part)?;
        let mut hash = Sha256::new();
        let mut done = 0u64;
        let mut body = resp.bytes_stream();
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| AssetError::Download(e.to_string()))?;
            out.write_all(&chunk)?;
            hash.update(&chunk);
            done += chunk.len() as u64;
            progress(done, total);
        }
        out.flush()?;
        drop(out);
        self.install(a, &part, &hex::encode(hash.finalize()))
    }

    /// Checks a downloaded file against the catalog and puts it in place (extracting archives).
    fn install(&self, a: &Asset, file: &Path, sha256: &str) -> Result<(), AssetError> {
        if sha256 != a.sha256 {
            std::fs::remove_file(file)?;
            return Err(AssetError::Checksum);
        }
        let target = self.asset(a);
        if a.archive {
            let staging = self.models().join("downloads").join(format!("{}.extract", a.id));
            if staging.exists() {
                std::fs::remove_dir_all(&staging)?;
            }
            let reader = bzip2::read::BzDecoder::new(std::fs::File::open(file)?);
            tar::Archive::new(reader).unpack(&staging)?;
            let extracted = staging.join(a.install_name);
            std::fs::write(extracted.join(COMPLETE), b"")?;
            self.delete(a)?;
            std::fs::rename(&extracted, &target)?;
            std::fs::remove_dir_all(&staging)?;
            std::fs::remove_file(file)?;
        } else {
            std::fs::rename(file, &target)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("agora-assets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("models/downloads")).unwrap();
        Paths::new(root)
    }

    const FILE: Asset = Asset {
        id: "test-file",
        label: "test",
        kind: AssetKind::Whisper,
        url: "https://example.invalid/test.bin",
        size: 5,
        // sha256("hello")
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        install_name: "test.bin",
        archive: false,
    };

    #[test]
    fn installs_a_good_file_and_rejects_a_damaged_one() {
        let p = temp_paths("file");
        let part = p.models().join("downloads/test.bin.part");

        std::fs::write(&part, b"hellO").unwrap();
        let sha = hex::encode(Sha256::digest(b"hellO"));
        assert!(matches!(p.install(&FILE, &part, &sha), Err(AssetError::Checksum)));
        assert!(!part.exists() && !p.is_installed(&FILE));

        std::fs::write(&part, b"hello").unwrap();
        p.install(&FILE, &part, FILE.sha256).unwrap();
        assert!(p.is_installed(&FILE));
        p.delete(&FILE).unwrap();
        assert!(!p.is_installed(&FILE));
        std::fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn extracts_an_archive_into_its_folder() {
        let p = temp_paths("archive");
        // Build a small .tar.bz2 with a top folder, like the sherpa-onnx releases.
        let part = p.models().join("downloads/voices.tar.bz2.part");
        {
            let enc = bzip2::write::BzEncoder::new(std::fs::File::create(&part).unwrap(), bzip2::Compression::fast());
            let mut tar = tar::Builder::new(enc);
            let mut h = tar::Header::new_gnu();
            h.set_size(3);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, "voices/model.onnx", &b"abc"[..]).unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let sha = hex::encode(Sha256::digest(std::fs::read(&part).unwrap()));
        let asset = Asset { install_name: "voices", archive: true, sha256: Box::leak(sha.into_boxed_str()), ..FILE };
        p.install(&asset, &part, asset.sha256).unwrap();
        assert!(p.is_installed(&asset));
        assert_eq!(std::fs::read(p.asset(&asset).join("model.onnx")).unwrap(), b"abc");
        assert!(!part.exists());
        std::fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn catalog_ids_are_unique_and_defaults_exist() {
        let mut ids: Vec<_> = CATALOG.iter().map(|a| a.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), CATALOG.len());
        assert!(DEFAULTS.iter().all(|id| find(id).is_some()));
    }
}

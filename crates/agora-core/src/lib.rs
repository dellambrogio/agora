//! Agora core: personas, conversations, Claude client, speech and turn logic. No UI code here.

pub mod address;
pub mod assets;
pub mod audio;
pub mod avatar;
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

/// Threads for speech recognition (Whisper). On phones (fast and slow cores mixed) whisper.cpp's threads wait on
/// each other: two was fastest on a Pixel 10 (0.65 s for 4 s of speech, against 1.2 s on four and 3.9 s on eight).
/// `AGORA_STT_THREADS` overrides it (for measuring).
pub fn stt_threads() -> usize {
    env_threads("AGORA_STT_THREADS").unwrap_or(if cfg!(target_os = "android") { 2 } else { desktop_threads() })
}

/// Threads for speech synthesis (Kokoro): on phones the fast cores only (six on a Pixel 10: 1.4 s for 2.8 s of
/// voice, against 3.3 s on all eight). `AGORA_TTS_THREADS` overrides it.
pub fn tts_threads() -> usize {
    env_threads("AGORA_TTS_THREADS").unwrap_or(if cfg!(target_os = "android") { fast_cores() } else { desktop_threads() })
}

fn env_threads(var: &str) -> Option<usize> {
    std::env::var(var).ok()?.parse().ok().filter(|n| *n > 0)
}

fn desktop_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().min(8))
}

/// Cores whose top speed is at least 3/4 of the fastest one's (from sysfs; all cores if unknown).
fn fast_cores() -> usize {
    let all = std::thread::available_parallelism().map_or(4, |n| n.get());
    let max_freq = |c: usize| {
        std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{c}/cpufreq/cpuinfo_max_freq")).ok()?.trim().parse::<u64>().ok()
    };
    let freqs: Vec<u64> = (0..all).filter_map(max_freq).collect();
    match freqs.iter().max() {
        Some(top) if freqs.len() == all => freqs.iter().filter(|f| **f * 4 >= top * 3).count().clamp(1, 8),
        _ => all.min(8),
    }
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

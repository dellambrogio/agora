//! cargo run -p agora-core --example transcribe -- <ggml model> <in.wav> ["hint"]
//! The WAV is converted to 16 kHz mono here (simple linear resampling; good enough for a check).
use std::time::Instant;

use agora_core::stt::{SAMPLE_RATE, SpeechToText, WhisperStt};

unsafe extern "C" {
    fn setlocale(category: i32, locale: *const std::ffi::c_char) -> *mut std::ffi::c_char;
}

fn main() {
    if std::env::var_os("SET_LOCALE").is_some() {
        // What GTK does at startup: use the user's locale (LC_ALL = 6 on glibc).
        unsafe { setlocale(6, c"".as_ptr()) };
    }
    let a: Vec<String> = std::env::args().collect();
    let mut r = hound::WavReader::open(&a[2]).expect("wav");
    let spec = r.spec();
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => r.samples::<i32>().map(|s| s.unwrap() as f32 / (1i64 << (spec.bits_per_sample - 1)) as f32).collect(),
    };
    let mono: Vec<f32> = raw.chunks(spec.channels as usize).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let ratio = spec.sample_rate as f64 / SAMPLE_RATE as f64;
    let n = (mono.len() as f64 / ratio) as usize;
    let audio: Vec<f32> = (0..n).map(|i| {
        let x = i as f64 * ratio; let j = x as usize; let f = (x - j as f64) as f32;
        let b = *mono.get(j + 1).unwrap_or(&mono[j]); mono[j] * (1.0 - f) + b * f
    }).collect();
    // KOKORO=<dir>: also load Kokoro (links sherpa-onnx in, as the app does).
    let _kokoro = std::env::var("KOKORO").ok().map(|d| agora_core::tts::KokoroTts::load(d.as_ref()).expect("kokoro"));
    let t = Instant::now();
    let mut stt = WhisperStt::load(a[1].as_ref()).expect("load");
    stt.short_ctx = std::env::var_os("FULL_CTX").is_none();
    println!("loaded in {:?}", t.elapsed());
    let t = Instant::now();
    let hint = a.get(3).cloned().unwrap_or_default();
    // STACK_KB=2048: run on a thread with that stack size (tokio's blocking threads use 2 MB).
    let text = match std::env::var("STACK_KB").ok().and_then(|v| v.parse::<usize>().ok()) {
        Some(kb) => std::thread::scope(|s| {
            std::thread::Builder::new().stack_size(kb * 1024).spawn_scoped(s, || stt.transcribe(&audio, &hint)).unwrap().join().unwrap()
        }),
        None => stt.transcribe(&audio, &hint),
    }
    .expect("transcribe");
    println!("{:.1} s of audio in {:?}: {text}", n as f32 / SAMPLE_RATE as f32, t.elapsed());
}

//! Always-on listening on the real devices: plays a few sentences through the speakers while the microphone listens,
//! and prints what the listener heard. With nobody talking, any "started" is the speakers' echo getting through.
//!
//! cargo run --release -p agora-core --example listen -- <kokoro dir> <silero_vad.onnx> [--no-aec] [--quiet]
//! --quiet: don't play anything (to talk yourself and check it hears you).
use std::sync::Arc;
use std::time::{Duration, Instant};

use agora_core::audio::{AudioOut, CpalListener, CpalOutput, Heard, Listener};
use agora_core::pronounce::Pronouncer;
use agora_core::tts::{KokoroTts, TextToSpeech};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (dir, vad) = (&a[1], &a[2]);
    let (no_aec, quiet) = (a.iter().any(|x| x == "--no-aec"), a.iter().any(|x| x == "--quiet"));
    let out = Arc::new(CpalOutput::new());
    let mut listener = CpalListener::new(out.clone(), vad.into());
    listener.cancel_echo = !no_aec;
    let t0 = Instant::now();
    listener
        .start(Box::new(move |h| match h {
            Heard::Started => println!("{:6.2} s  started", t0.elapsed().as_secs_f32()),
            Heard::Speech(s) => println!("{:6.2} s  speech, {:.1} s long", t0.elapsed().as_secs_f32(), s.len() as f32 / 16_000.0),
        }))
        .expect("listen");
    println!("listening (echo cancellation {})", if no_aec { "off" } else { "on" });
    if !quiet {
        let tts = KokoroTts::load(dir.as_ref()).expect("kokoro");
        let p = Pronouncer::from_lexicon(&std::path::Path::new(dir).join("lexicon-us-en.txt"), "").expect("lexicon");
        std::thread::sleep(Duration::from_secs(2));
        for text in [
            "Start with a small adapter rank, like sixteen, and measure before you go bigger.",
            "If the validation loss stops improving, you are probably overfitting the small dataset.",
            "A good baseline first will tell you whether fine tuning is worth the cost at all.",
        ] {
            let speech = tts.synthesize(&p.speakable(text).text, 3).expect("speech");
            println!("{:6.2} s  playing: {text}", t0.elapsed().as_secs_f32());
            out.play(speech, Box::new(|_| {})).expect("play");
        }
    }
    std::thread::sleep(Duration::from_secs(if quiet { 15 } else { 22 }));
    listener.stop();
    println!("done");
}

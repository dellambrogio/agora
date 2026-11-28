//! Microphone → Whisper → Kokoro loop, to check audio by ear:
//!   cargo run --release -p agora-core --example mic_loop
//! Press Enter to start talking, Enter again to stop. It plays back what it heard, prints the transcript and timing,
//! then says the transcript in a Kokoro voice. Ctrl+C to quit.
use std::io::BufRead;
use std::sync::mpsc;
use std::time::Instant;

use agora_core::assets::{self, Paths};
use agora_core::audio::{AudioIn, AudioOut, CpalInput, CpalOutput};
use agora_core::model::VoiceRef;
use agora_core::factory::{Engines, SpeechEngines};
use agora_core::stt::SAMPLE_RATE;
use agora_core::tts::Speech;

fn main() {
    let paths = Paths::default_for_user().unwrap();
    let engines = Engines::new(paths);
    let stt = engines.stt(assets::DEFAULT_WHISPER).expect("whisper model");
    let tts = engines.tts(&VoiceRef::default()).expect("kokoro model");
    let (mic, out) = (CpalInput::new(), CpalOutput::new());
    let mut lines = std::io::stdin().lock().lines();
    loop {
        println!("\n[Enter] to talk");
        lines.next();
        mic.start().expect("microphone");
        println!("Recording... [Enter] to stop");
        lines.next();
        let released = Instant::now();
        let audio = mic.stop().expect("microphone");
        println!("{:.1} s recorded", audio.len() as f32 / SAMPLE_RATE as f32);

        let (done_tx, done_rx) = mpsc::channel();
        let tx = done_tx.clone();
        out.play(Speech { samples: audio.clone(), sample_rate: SAMPLE_RATE }, Box::new(move |_| { let _ = tx.send(()); })).unwrap();

        let text = stt.transcribe(&audio, "").expect("transcribe");
        println!("heard ({:?} after release): {text}", released.elapsed());
        done_rx.recv().unwrap();

        if !text.is_empty() {
            let t = Instant::now();
            let speech = tts.synthesize(&format!("You said: {text}"), 3).expect("tts");
            println!("voice ready in {:?}", t.elapsed());
            out.play(speech, Box::new(move |_| { let _ = done_tx.send(()); })).unwrap();
            done_rx.recv().unwrap();
        }
    }
}

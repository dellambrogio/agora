//! cargo run -p agora-core --example speak -- <kokoro dir> <speaker id> <out.wav> "text"
use std::time::Instant;

use agora_core::pronounce::Pronouncer;
use agora_core::tts::{KokoroTts, TextToSpeech};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (dir, speaker, out, text) = (&a[1], a[2].parse().expect("speaker id"), &a[3], &a[4]);
    let t = Instant::now();
    let tts = KokoroTts::load(dir.as_ref()).expect("load");
    println!("loaded in {:?}", t.elapsed());
    let p = Pronouncer::from_lexicon(&std::path::Path::new(dir).join("lexicon-us-en.txt"), "").expect("lexicon");
    let spoken = p.speakable(text);
    println!("says: {}", spoken.text);
    let t = Instant::now();
    let speech = tts.synthesize(&spoken.text, speaker).expect("synthesize");
    let secs = speech.samples.len() as f32 / speech.sample_rate as f32;
    println!("{secs:.1} s of audio in {:?} ({} Hz)", t.elapsed(), speech.sample_rate);
    let spec = hound::WavSpec { channels: 1, sample_rate: speech.sample_rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(out, spec).expect("wav");
    speech.samples.iter().for_each(|s| w.write_sample(*s).unwrap());
    w.finalize().unwrap();
}

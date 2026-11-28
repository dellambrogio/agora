//! cargo run -p agora-core --example speak_piper -- <piper dir> <lexicon or -> <out.wav> "text"
use agora_core::tts::{PiperTts, TextToSpeech};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let lex = (a[2] != "-").then(|| std::path::PathBuf::from(&a[2]));
    let tts = match PiperTts::load(a[1].as_ref(), lex.as_deref()) {
        Ok(t) => t,
        Err(e) => return println!("load failed: {e}"),
    };
    match tts.synthesize(&a[4], 0) {
        Ok(s) => {
            println!("{:.1} s of audio", s.samples.len() as f32 / s.sample_rate as f32);
            let spec = hound::WavSpec { channels: 1, sample_rate: s.sample_rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
            let mut w = hound::WavWriter::create(&a[3], spec).unwrap();
            s.samples.iter().for_each(|x| w.write_sample(*x).unwrap());
            w.finalize().unwrap();
        }
        Err(e) => println!("synthesis failed: {e}"),
    }
}

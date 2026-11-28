//! Sample-rate conversion of whole mono clips.

use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};

/// Resamples a mono clip from `from` Hz to `to` Hz.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let mut r = Fft::<f32>::new(from as usize, to as usize, 1024, 1, FixedSync::Input).expect("valid sample rates");
    let input = vec![samples.to_vec()];
    let adapter = SequentialSliceOfVecs::new(&input, 1, samples.len()).expect("one channel");
    r.process_all(&adapter, samples.len(), None).expect("resampling").take_data()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_length_by_the_rate_ratio_and_keeps_a_tone() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin()).collect();
        let out = resample(&tone, 48_000, 16_000);
        assert!((out.len() as i64 - 16_000).abs() <= 2, "{}", out.len());
        // Compare with the ideal 16 kHz tone away from the edges.
        let err: f32 = (2000..14000)
            .map(|i| (out[i] - (i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin()).abs())
            .fold(0.0, f32::max);
        assert!(err < 0.05, "max error {err}");
        assert_eq!(resample(&tone[..10], 16_000, 16_000), tone[..10]);
    }
}

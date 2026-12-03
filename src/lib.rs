//! Audio analysis primitives. Timestamps are supplied by the playback clock.
use rustfft::{FftPlanner, num_complex::Complex};

pub const BANDS: [(f32, f32); 6] = [
    (20.0, 60.0),
    (60.0, 250.0),
    (250.0, 500.0),
    (500.0, 2000.0),
    (2000.0, 6000.0),
    (6000.0, 20000.0),
];

#[derive(Debug, Clone, Default)]
pub struct Features {
    pub timestamp: f64,
    pub rms: f32,
    pub bands: [f32; 6],
    pub centroid_hz: f32,
    pub spectral_flux: f32,
    pub transient: bool,
    /// Overall RMS relative to the track 90th percentile.
    pub loudness: f32,
    /// Optional normalized activity from an aligned isolated vocal stem.
    pub vocal: Option<f32>,
}

pub struct Analyzer {
    sample_rate: f32,
    size: usize,
    fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
    previous: Vec<f32>,
    window: Vec<f32>,
    data: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    flux_mean: f32,
    last_onset: f64,
}
impl Analyzer {
    pub fn new(sample_rate: u32, size: usize) -> Self {
        assert!(sample_rate > 0 && size >= 4);
        let fft = FftPlanner::new().plan_fft_forward(size);
        let scratch_len = fft.get_inplace_scratch_len();
        Self {
            sample_rate: sample_rate as f32,
            size,
            fft,
            window: (0..size)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (size - 1) as f32).cos())
                .collect(),
            data: vec![Complex::new(0.0, 0.0); size],
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            previous: vec![0.0; size / 2 + 1],
            flux_mean: 0.0,
            last_onset: f64::NEG_INFINITY,
        }
    }
    /// Reset history after seeking, restarting, or switching tracks.
    pub fn reset(&mut self) {
        self.previous.fill(0.0);
        self.flux_mean = 0.0;
        self.last_onset = f64::NEG_INFINITY;
    }
    /// Analyze one complete mono window; timestamp identifies its center in playback time.
    pub fn analyze(&mut self, samples: &[f32], timestamp: f64) -> Features {
        assert_eq!(samples.len(), self.size);
        let rms = (samples.iter().map(|x| x * x).sum::<f32>() / self.size as f32).sqrt();
        for ((bin, &sample), &window) in self.data.iter_mut().zip(samples).zip(&self.window) {
            *bin = Complex::new(sample * window, 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.data, &mut self.scratch);
        let mut result = Features {
            timestamp,
            rms,
            ..Default::default()
        };
        let (mut weighted, mut total) = (0.0, 0.0);
        for (i, bin) in self.data.iter().take(self.size / 2 + 1).enumerate() {
            let magnitude = bin.norm() * 2.0 / self.size as f32;
            let hz = i as f32 * self.sample_rate / self.size as f32;
            for (index, &(low, high)) in BANDS.iter().enumerate() {
                if hz >= low && hz < high {
                    result.bands[index] += magnitude * magnitude;
                }
            }
            weighted += hz * magnitude;
            total += magnitude;
            result.spectral_flux += (magnitude - self.previous[i]).max(0.0);
            self.previous[i] = magnitude;
        }
        for band in &mut result.bands {
            *band = band.sqrt();
        }
        result.centroid_hz = if total > 1e-9 { weighted / total } else { 0.0 };
        let threshold = (self.flux_mean * 2.5).max(0.02);
        result.transient = result.spectral_flux > threshold && timestamp - self.last_onset >= 0.08;
        if result.transient {
            self.last_onset = timestamp;
        }
        self.flux_mean = 0.95 * self.flux_mean + 0.05 * result.spectral_flux;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_is_finite() {
        let f = Analyzer::new(48000, 2048).analyze(&vec![0.0; 2048], 0.0);
        assert_eq!(f.rms, 0.0);
        assert!(!f.transient);
        assert_eq!(f.centroid_hz, 0.0);
    }
    #[test]
    fn sine_localizes_and_has_expected_rms() {
        for rate in [44100, 48000] {
            let samples: Vec<f32> = (0..4096)
                .map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / rate as f32).sin())
                .collect();
            let f = Analyzer::new(rate, 4096).analyze(&samples, 0.0);
            assert!((f.rms - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
            assert!(f.bands[3] > f.bands[2] * 10.0);
            assert!((f.centroid_hz - 1000.0).abs() < 30.0);
        }
    }
    #[test]
    fn sustained_tone_does_not_retrigger() {
        let mut a = Analyzer::new(48000, 2048);
        let s: Vec<f32> = (0..2048)
            .map(|i| (std::f32::consts::TAU * 93.75 * i as f32 / 48000.0).sin())
            .collect();
        assert!(a.analyze(&s, 0.0).transient);
        assert!(!a.analyze(&s, 0.1).transient);
    }
}

use racing_music_viz::{Analyzer, Features};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::{fs::File, io::BufReader, path::Path, sync::Arc, time::Duration};

pub struct Track {
    pub title: String,
    pub samples: Arc<[f32]>,
    pub channels: u16,
    pub rate: u32,
    pub features: Vec<Features>,
    pub hop: usize,
    pub bpm: f32,
    pub confidence: f32,
    pub band_scale: [f32; 6],
    pub rms_scale: f32,
}
impl Track {
    pub fn load(path: &Path) -> Result<Self, String> {
        let decoder = Decoder::new(BufReader::new(File::open(path).map_err(|e| e.to_string())?))
            .map_err(|e| e.to_string())?;
        let channels = decoder.channels();
        let rate = decoder.sample_rate();
        let samples: Vec<f32> = decoder.convert_samples().collect();
        if samples.is_empty() || channels == 0 {
            return Err("File contains no audio".into());
        }
        let mono: Vec<f32> = samples
            .chunks(channels as usize)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect();
        let hop = 512;
        let size = 2048;
        let mut analyzer = Analyzer::new(rate, size);
        let mut features = Vec::new();
        for (i, win) in mono.windows(size).step_by(hop).enumerate() {
            features.push(analyzer.analyze(win, (i * hop + size / 2) as f64 / rate as f64));
        }
        drop(mono);
        let (bpm, confidence) = estimate_tempo(&features, rate, hop);
        let mut rms_values: Vec<f32> = features.iter().map(|f| f.rms).collect();
        rms_values.sort_by(f32::total_cmp);
        let rms_scale = rms_values
            .get(rms_values.len().saturating_mul(9) / 10)
            .copied()
            .unwrap_or(0.0)
            .max(0.0001);
        let mut band_scale = [0.0; 6];
        for band in 0..6 {
            let mut values: Vec<f32> = features.iter().map(|f| f.bands[band]).collect();
            values.sort_by(f32::total_cmp);
            band_scale[band] = values
                .get(values.len().saturating_mul(9) / 10)
                .copied()
                .unwrap_or(0.0)
                .max(0.0001);
        }
        Ok(Self {
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            samples: samples.into(),
            channels,
            rate,
            features,
            hop,
            bpm,
            confidence,
            band_scale,
            rms_scale,
        })
    }
    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / self.channels as f32 / self.rate as f32
    }
    pub fn onset_between(&self, previous: f32, now: f32) -> Option<f64> {
        if now <= previous || now - previous > 0.25 {
            return None;
        }
        self.features
            .iter()
            .skip(((previous * self.rate as f32 / self.hop as f32) as usize).saturating_sub(3))
            .take(((now - previous) * self.rate as f32 / self.hop as f32) as usize + 5)
            .find(|f| f.timestamp > previous as f64 && f.timestamp <= now as f64 && f.transient)
            .map(|f| f.timestamp)
    }
    pub fn at(&self, seconds: f32) -> Features {
        let idx = ((seconds * self.rate as f32 - 1024.0) / self.hop as f32).max(0.0) as usize;
        let mut feature = self.features.get(idx).cloned().unwrap_or_default();
        for i in 0..6 {
            feature.bands[i] = (feature.bands[i] / self.band_scale[i]).max(0.0);
        }
        feature.loudness = feature.rms / self.rms_scale;
        feature
    }
}
fn estimate_tempo(f: &[Features], rate: u32, hop: usize) -> (f32, f32) {
    if f.len() < 10 {
        return (0.0, 0.0);
    }
    let mut best = (0.0, 0.0);
    let mut sum = 0.0;
    for bpm in 80..=190 {
        let lag = (60.0 * rate as f32 / (bpm as f32 * hop as f32)).round() as usize;
        if lag >= f.len() {
            continue;
        }
        let score: f32 = (lag..f.len())
            .map(|i| f[i].spectral_flux * f[i - lag].spectral_flux)
            .sum::<f32>()
            / (f.len() - lag) as f32;
        sum += score;
        if score > best.1 {
            best = (bpm as f32, score);
        }
    }
    (
        best.0,
        if best.1 > 1e-9 {
            ((best.1 / (sum / 111.0).max(1e-9) - 1.0) / 3.0).clamp(0.0, 1.0)
        } else {
            0.0
        },
    )
}
// Playback and analysis share the same decoded samples; seeking only changes the cursor.
struct SharedSamples {
    samples: Arc<[f32]>,
    cursor: usize,
    start: usize,
    channels: u16,
    rate: u32,
}
impl Iterator for SharedSamples {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let sample = self.samples.get(self.cursor).copied()?;
        self.cursor += 1;
        Some(sample)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.samples.len() - self.cursor;
        (remaining, Some(remaining))
    }
}
impl ExactSizeIterator for SharedSamples {}
impl Source for SharedSamples {
    fn current_frame_len(&self) -> Option<usize> {
        Some(self.samples.len() - self.cursor)
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(
            (self.samples.len() - self.start) as f64 / self.channels as f64 / self.rate as f64,
        ))
    }
}
pub struct Player {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    pub sink: Sink,
    pub offset: f32,
    pub volume: f32,
    pub device_name: String,
    device_index: Option<usize>,
}
impl Player {
    pub fn new() -> Result<Self, String> {
        let device = rodio::cpal::default_host()
            .default_output_device()
            .ok_or("No default audio output device")?;
        let name = device
            .name()
            .unwrap_or_else(|_| "Unknown output".to_string());
        let (stream, handle) = OutputStream::try_from_device(&device)
            .map_err(|e| format!("Could not open {name}: {e}"))?;
        let sink = Sink::try_new(&handle).map_err(|e| e.to_string())?;
        Ok(Self {
            _stream: stream,
            handle,
            sink,
            offset: 0.0,
            volume: 0.7,
            device_name: name,
            device_index: None,
        })
    }
    pub fn outputs() -> Result<Vec<rodio::cpal::Device>, String> {
        rodio::cpal::default_host()
            .output_devices()
            .map(|d| d.collect())
            .map_err(|e| e.to_string())
    }
    pub fn next_output(&mut self, track: Option<&Track>) -> Result<(), String> {
        let devices = Self::outputs()?;
        if devices.is_empty() {
            return Err("No audio output devices available".into());
        }
        let current = self.device_index.or_else(|| {
            devices
                .iter()
                .position(|d| d.name().ok().as_deref() == Some(&self.device_name))
        });
        let index = current.map(|i| (i + 1) % devices.len()).unwrap_or(0);
        let device = &devices[index];
        let name = device
            .name()
            .unwrap_or_else(|_| "Unknown output".to_string());
        let (stream, handle) = OutputStream::try_from_device(device)
            .map_err(|e| format!("Could not open {name}: {e}"))?;
        let sink = Sink::try_new(&handle).map_err(|e| e.to_string())?;
        let position = self.position();
        let paused = self.sink.is_paused();
        let mut next = Self {
            _stream: stream,
            handle,
            sink,
            offset: 0.0,
            volume: self.volume,
            device_name: name,
            device_index: None,
        };
        next.device_index = Some(index);
        if let Some(track) = track {
            next.start(track, position, paused)?;
        }
        self.sink.stop();
        *self = next;
        Ok(())
    }
    pub fn start(&mut self, track: &Track, seconds: f32, paused: bool) -> Result<(), String> {
        self.sink.stop();
        self.sink = Sink::try_new(&self.handle).map_err(|e| e.to_string())?;
        let frame = (seconds.clamp(0.0, track.duration()) * track.rate as f32) as usize;
        let start = (frame * track.channels as usize).min(track.samples.len());
        self.offset = start as f32 / track.channels as f32 / track.rate as f32;
        self.sink.set_volume(self.volume);
        if paused {
            self.sink.pause();
        }
        self.sink.append(SharedSamples {
            samples: Arc::clone(&track.samples),
            cursor: start,
            start,
            channels: track.channels,
            rate: track.rate,
        });
        Ok(())
    }
    pub fn position(&self) -> f32 {
        self.offset + self.sink.get_pos().as_secs_f32()
    }
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        self.sink.set_volume(self.volume);
    }
}

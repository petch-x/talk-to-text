//! Microphone capture and conversion to the 16 kHz mono format Lomasub-open expects.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const TARGET_RATE: u32 = 16_000;
pub const MAX_RECORD_SECONDS: f32 = 60.0;

/// A live default-microphone stream. Dropping it stops the capture.
pub struct Recorder {
    stream: Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    error: Arc<Mutex<Option<String>>>,
    sample_rate: u32,
    channels: u16,
}

impl Recorder {
    pub fn start() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "ไม่พบไมโครโฟนในเครื่องนี้".to_owned())?;
        let config = device
            .default_input_config()
            .map_err(|err| format!("เปิดไมโครโฟนไม่สำเร็จ: {err}"))?;
        let sample_format = config.sample_format();
        let sample_rate = config.sample_rate();
        let channels = config.channels();
        let stream_config: StreamConfig = config.config();

        let capacity = (sample_rate as usize)
            .saturating_mul(channels as usize)
            .saturating_mul(MAX_RECORD_SECONDS as usize + 2);
        let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity(capacity)));
        let error = Arc::new(Mutex::new(None::<String>));

        // macOS calls back with f32; the other branches keep common USB microphones working.
        let stream = match sample_format {
            SampleFormat::F32 => build_stream::<f32>(&device, &stream_config, &samples, &error)?,
            SampleFormat::I16 => build_stream::<i16>(&device, &stream_config, &samples, &error)?,
            SampleFormat::U16 => build_stream::<u16>(&device, &stream_config, &samples, &error)?,
            SampleFormat::I32 => build_stream::<i32>(&device, &stream_config, &samples, &error)?,
            SampleFormat::F64 => build_stream::<f64>(&device, &stream_config, &samples, &error)?,
            other => return Err(format!("รูปแบบเสียงจากไมโครโฟนไม่รองรับ: {other}")),
        };
        stream
            .play()
            .map_err(|err| format!("เริ่มบันทึกเสียงไม่สำเร็จ: {err}"))?;

        Ok(Self {
            stream,
            samples,
            error,
            sample_rate,
            channels,
        })
    }

    pub fn samples(&self) -> Arc<Mutex<Vec<f32>>> {
        Arc::clone(&self.samples)
    }

    pub fn duration_secs(&self) -> f32 {
        let frames = self
            .samples
            .lock()
            .map(|samples| samples.len())
            .unwrap_or(0);
        frames as f32 / (self.sample_rate as f32 * self.channels as f32)
    }

    /// Copies the audio captured so far without stopping the stream (used by live typing).
    pub fn snapshot(&self) -> Result<CapturedAudio, String> {
        let samples = self
            .samples
            .lock()
            .map_err(|_| "อ่านข้อมูลเสียงไม่สำเร็จ".to_owned())?
            .clone();
        Ok(CapturedAudio {
            samples,
            channels: self.channels,
            sample_rate: self.sample_rate,
        })
    }

    /// Returns the most recent peak-normalised levels for the waveform display.
    pub fn levels(&self, bars: usize) -> Vec<f32> {
        if bars == 0 {
            return Vec::new();
        }
        let window = Duration::from_millis(1_100);
        let channels = self.channels.max(1) as usize;
        let per_bar =
            ((self.sample_rate as f32 * window.as_secs_f32() / bars as f32) as usize).max(1);
        let frames_wanted = per_bar.saturating_mul(bars);
        // Copy only the visible tail rather than the whole (up to 60 s) take every frame.
        let tail = match self.samples.lock() {
            Ok(samples) => {
                let total_frames = samples.len() / channels;
                let first_frame = total_frames.saturating_sub(frames_wanted);
                samples[first_frame * channels..].to_vec()
            }
            Err(_) => Vec::new(),
        };
        levels_from_samples(&tail, self.sample_rate, self.channels, bars, window)
    }

    pub fn stream_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|error| error.clone())
    }

    pub fn stop(self) -> Result<CapturedAudio, String> {
        let Self {
            stream,
            samples,
            channels,
            sample_rate,
            ..
        } = self;
        drop(stream);
        let samples = samples
            .lock()
            .map_err(|_| "อ่านข้อมูลเสียงไม่สำเร็จ".to_owned())?
            .clone();
        Ok(CapturedAudio {
            samples,
            channels,
            sample_rate,
        })
    }
}

#[derive(Debug)]
pub struct CapturedAudio {
    pub samples: Vec<f32>,
    pub channels: u16,
    pub sample_rate: u32,
}

impl CapturedAudio {
    pub fn duration_secs(&self) -> f32 {
        self.samples.len() as f32 / (self.sample_rate as f32 * self.channels as f32)
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    samples: &Arc<Mutex<Vec<f32>>>,
    error: &Arc<Mutex<Option<String>>>,
) -> Result<Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let sink = Arc::clone(samples);
    let errors = Arc::clone(error);
    device
        .build_input_stream(
            *config,
            move |input: &[T], _| {
                if let Ok(mut sink) = sink.lock() {
                    sink.extend(input.chunks_exact(channels).map(|frame| {
                        let sum: f32 = frame.iter().map(|&sample| f32::from_sample(sample)).sum();
                        sum / channels as f32
                    }));
                }
            },
            move |err| {
                if let Ok(mut slot) = errors.lock() {
                    *slot = Some(format!("ไมโครโฟนมีปัญหา: {err}"));
                }
            },
            None,
        )
        .map_err(|err| format!("เปิดไมโครโฟนไม่สำเร็จ: {err}"))
}

/// Turns the last part of a recording into bars in 0.0..=1.0 for the UI.
fn levels_from_samples(
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    bars: usize,
    window: Duration,
) -> Vec<f32> {
    if bars == 0 {
        return Vec::new();
    }
    let channels = channels.max(1) as usize;
    let frames = samples.len() / channels;
    let per_bar = ((sample_rate as f32 * window.as_secs_f32() / bars as f32) as usize).max(1);
    let start = frames.saturating_sub(per_bar * bars);

    let mut levels = Vec::with_capacity(bars);
    let mut peak = 0.0_f32;
    for bar in 0..bars {
        let from = start + bar * per_bar;
        let to = (from + per_bar).min(frames);
        let mut energy = 0.0_f32;
        let mut count = 0usize;
        for frame in from..to {
            let sample = samples[frame * channels];
            energy += sample * sample;
            count += 1;
        }
        let rms = if count == 0 {
            0.0
        } else {
            (energy / count as f32).sqrt()
        };
        // Speech RMS is typically 0.01..0.15; sqrt makes quiet syllables visible.
        let level = (rms * 8.0).sqrt().clamp(0.0, 1.0);
        peak = peak.max(level);
        levels.push(level);
    }
    // Keep the meter full-height for quiet talkers without hiding pauses completely.
    let normaliser = peak.max(0.35);
    for level in &mut levels {
        *level = (*level / normaliser).clamp(0.0, 1.0);
    }
    levels
}

/// Downmixes to mono and resamples to 16 kHz with a band-limited FFT resampler.
pub fn prepare_audio(captured: &CapturedAudio) -> Result<Vec<f32>, String> {
    if captured.channels == 0 || captured.sample_rate == 0 {
        return Err("อุปกรณ์ไมโครโฟนส่งข้อมูลมาไม่ครบ".to_owned());
    }
    let channels = captured.channels as usize;
    let frames = captured.samples.len() / channels;
    if frames == 0 {
        return Err("ไม่ได้บันทึกเสียง กรุณาลองใหม่อีกครั้ง".to_owned());
    }

    let mono: Vec<f32> = captured
        .samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();

    if captured.sample_rate == TARGET_RATE {
        return Ok(mono);
    }

    let mut resampler = Fft::<f32>::new(
        captured.sample_rate as usize,
        TARGET_RATE as usize,
        1024,
        1,
        FixedSync::Both,
    )
    .map_err(|err| format!("เตรียมตัวแปลงความละเอียดเสียงไม่สำเร็จ: {err}"))?;
    let input_len = mono.len();
    let input = InterleavedSlice::new(&mono, 1, input_len)
        .map_err(|err| format!("เตรียมข้อมูลเสียงไม่สำเร็จ: {err}"))?;
    let output = resampler
        .process_all(&input, input_len, None)
        .map_err(|err| format!("แปลงความละเอียดเสียงไม่สำเร็จ: {err}"))?;
    Ok(output.take_data())
}

/// Rejects empty takes and rooms with no audible speech before running the model.
pub fn has_speech(pcm_16k: &[f32]) -> bool {
    if pcm_16k.len() < (TARGET_RATE as usize / 4) {
        return false;
    }
    let frame_len = TARGET_RATE as usize / 50; // 20 ms
    let active_frames = pcm_16k
        .chunks(frame_len)
        .filter(|frame| {
            let rms = (frame.iter().map(|sample| sample * sample).sum::<f32>()
                / frame.len() as f32)
                .sqrt();
            rms > 0.0015
        })
        .count();
    // ~200 ms of sound: ignores a mouse click or a breath, accepts a short "ครับ".
    active_frames >= 10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, seconds: f32, frequency: f32) -> Vec<f32> {
        let count = (rate as f32 * seconds) as usize;
        (0..count)
            .map(|i| (std::f32::consts::TAU * frequency * i as f32 / rate as f32).sin() * 0.4)
            .collect()
    }

    fn captured(samples: Vec<f32>, channels: u16, sample_rate: u32) -> CapturedAudio {
        CapturedAudio {
            samples,
            channels,
            sample_rate,
        }
    }

    #[test]
    fn resamples_48k_to_16k_preserving_length_and_tone() {
        let source = tone(48_000, 1.0, 440.0);
        let out = prepare_audio(&captured(source, 1, 48_000)).unwrap();
        assert!((out.len() as i32 - 16_000).abs() < 80, "len={}", out.len());
        let rms = (out.iter().map(|s| s * s).sum::<f32>() / out.len() as f32).sqrt();
        // A 0.4-amplitude sine has RMS ~0.283. It should survive the conversion.
        assert!((rms - 0.283).abs() < 0.025, "rms={rms}");
        // Dominant zero crossings confirm the tone was not shifted by an octave.
        let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((430..=450).contains(&crossings), "crossings={crossings}");
    }

    #[test]
    fn resamples_44k_and_stereo_downmix() {
        let mono = tone(44_100, 0.5, 440.0);
        let stereo: Vec<f32> = mono.iter().flat_map(|&s| [s, s]).collect();
        let out = prepare_audio(&captured(stereo, 2, 44_100)).unwrap();
        assert!((out.len() as i32 - 8_000).abs() < 80, "len={}", out.len());
        let peak = out.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!((0.32..=0.46).contains(&peak), "peak={peak}");
    }

    #[test]
    fn passthrough_16k_mono_and_empty_input() {
        let pcm = tone(16_000, 0.3, 300.0);
        let out = prepare_audio(&captured(pcm.clone(), 1, 16_000)).unwrap();
        assert_eq!(out, pcm);
        assert!(prepare_audio(&captured(vec![], 1, 48_000)).is_err());
    }

    #[test]
    fn speech_gate_ignores_silence_and_short_clicks() {
        assert!(!has_speech(&vec![0.0; 16_000]));
        assert!(!has_speech(&tone(16_000, 0.1, 440.0)));
        let quiet_noise: Vec<f32> = (0..16_000)
            .map(|i| ((i * 7919 % 1000) as f32 / 1000.0 - 0.5) * 0.001)
            .collect();
        assert!(!has_speech(&quiet_noise));
        assert!(has_speech(&tone(16_000, 0.4, 300.0)));
    }

    #[test]
    fn meter_levels_stay_in_range_and_show_sound() {
        let silent = vec![0.0_f32; 48_000];
        let levels = levels_from_samples(&silent, 48_000, 1, 32, Duration::from_millis(1000));
        assert_eq!(levels.len(), 32);
        assert!(levels.iter().all(|&v| v == 0.0));

        let loud = tone(48_000, 0.5, 300.0);
        let levels = levels_from_samples(&loud, 48_000, 1, 32, Duration::from_millis(500));
        assert!(levels.iter().all(|&v| (0.0..=1.0).contains(&v)));
        assert!(
            levels.iter().any(|&v| v > 0.8),
            "no audible bar: {levels:?}"
        );
    }
}

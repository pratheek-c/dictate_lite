//! Microphone capture via `cpal`, resampled to 16 kHz mono and encoded as a
//! 16-bit PCM WAV buffer in memory.
//!
//! The stream only exists while dictation is active, so idle CPU is zero.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Target sample rate that every OpenAI-compatible transcription endpoint accepts.
pub const TARGET_RATE: u32 = 16_000;

/// Live microphone recording. Dropping it stops and releases the device.
pub struct Recorder {
    _stream: cpal::Stream,
    buffer: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    overflow: Arc<AtomicBool>,
    /// Guard so we can tell the user a mic ran away.
    max_samples: usize,
}

impl Recorder {
    /// Open the default input device. Returns a readable error on failure.
    pub fn start() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or("no microphone found — plug one in and restart")?;

        let supported = device
            .default_input_config()
            .map_err(|e| format!("microphone unavailable: {e}"))?;
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let sample_rate = config.sample_rate.0;
        let channels = config.channels as usize;

        let buffer = Arc::new(Mutex::new(Vec::with_capacity(
            (sample_rate as usize) * 4,
        )));
        // 10 minutes at the source rate is far beyond any sane dictation.
        let max_samples = (sample_rate as usize) * channels * 60 * 10;
        let overflow = Arc::new(AtomicBool::new(false));

        let err_fn = |err| eprintln!("[dictate_lite] audio stream error: {err}");

        let stream = match sample_format {
            SampleFormat::F32 => {
                Self::build::<f32>(&device, &config, channels, buffer.clone(), overflow.clone(), max_samples, err_fn)
            }
            SampleFormat::I16 => {
                Self::build::<i16>(&device, &config, channels, buffer.clone(), overflow.clone(), max_samples, err_fn)
            }
            SampleFormat::U16 => {
                Self::build::<u16>(&device, &config, channels, buffer.clone(), overflow.clone(), max_samples, err_fn)
            }
            other => return Err(format!("unsupported microphone sample format: {other:?}")),
        }?;

        stream.play().map_err(|e| format!("could not start microphone: {e}"))?;

        Ok(Self {
            _stream: stream,
            buffer,
            sample_rate,
            overflow,
            max_samples,
        })
    }

    fn build<T>(
        device: &cpal::Device,
        config: &StreamConfig,
        channels: usize,
        buffer: Arc<Mutex<Vec<f32>>>,
        overflow: Arc<AtomicBool>,
        max_samples: usize,
        err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
    ) -> Result<cpal::Stream, String>
    where
        T: cpal::SizedSample,
        f32: cpal::FromSample<T>,
    {
        device
            .build_input_stream(
                config,
                move |data: &[T], _| {
                    if overflow.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(mut buf) = buffer.try_lock() else {
                        // A lock is held while encoding; drop this callback rather than block audio.
                        return;
                    };
                    if buf.len() >= max_samples {
                        overflow.store(true, Ordering::Relaxed);
                        return;
                    }
                    // Down-mix to mono to cut memory and bandwidth in half.
                    buf.extend(
                        data.chunks(channels)
                            .map(|frame| frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32),
                    );
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("could not open microphone: {e}"))
    }

    /// Stop capturing and return a 16 kHz mono WAV file (in memory).
    pub fn finish(self) -> Result<Vec<u8>, String> {
        // Dropping the stream first releases the device; the buffer is ours to keep.
        let (buffer, sample_rate, overflow, max_samples) = {
            let Self {
                _stream,
                buffer,
                sample_rate,
                overflow,
                max_samples,
            } = self;
            drop(_stream);
            (buffer, sample_rate, overflow, max_samples)
        };

        let samples = buffer.lock().map(|b| b.clone()).unwrap_or_default();

        if overflow.load(Ordering::Relaxed) || samples.len() >= max_samples {
            return Err("recording was too long (over 10 minutes) and was discarded".into());
        }
        if samples.len() < (sample_rate as usize) / 10 {
            return Err("recording was too short — hold the key a moment longer".into());
        }

        let resampled = resample_linear(&samples, sample_rate, TARGET_RATE);
        Ok(encode_wav_16(&resampled, TARGET_RATE))
    }
}

/// Linear-interpolation resampler. Good enough for speech at 16 kHz and very cheap.
fn resample_linear(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos as usize;
        let frac = (pos - idx as f64) as f32;
        let a = input.get(idx).copied().unwrap_or(0.0);
        let b = input.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}

/// Encode f32 samples as a 16-bit PCM mono WAV.
fn encode_wav_16(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);

    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());

    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

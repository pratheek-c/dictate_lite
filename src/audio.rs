//! Microphone capture via `cpal`.
//!
//! Two modes:
//!
//! * **buffered** (`start`) — keeps 16 kHz mono samples in memory and returns an
//!   in-memory WAV on `finish()`, for HTTP transcription endpoints.
//! * **streaming** (`start_streaming`) — forwards ~100 ms chunks of mono `f32`
//!   at the *device* rate to a consumer thread, which does the resampling and
//!   PCM encoding off the audio thread.
//!
//! The stream only exists while dictation is active, so idle CPU is zero. The
//! realtime callback does the minimum: downmix, level meter, hand off a buffer.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// Target sample rate that every OpenAI-compatible HTTP transcription endpoint accepts.
pub const TARGET_RATE: u32 = 16_000;

/// Longest recording we will buffer before giving up (HTTP path).
pub const MAX_RECORDING_SECS: usize = 10 * 60;

/// Cartesia realtime STT accepts 8 kHz – 48 kHz natively; avoid lossy resampling
/// whenever the microphone's hardware rate is already in range.
pub fn streaming_rate_for(input_rate: u32) -> u32 {
    if (8_000..=48_000).contains(&input_rate) {
        input_rate
    } else {
        48_000
    }
}

/// Live microphone recording. Dropping it stops and releases the device.
pub struct Recorder {
    _stream: cpal::Stream,
    buffer: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    overflow: Arc<AtomicBool>,
    level: Arc<AtomicU32>,
    /// Optional real-time mono `f32` chunk sink at the device sample rate.
    chunk_tx: Option<Sender<Vec<f32>>>,
}

impl Recorder {
    /// Open the default input device and buffer audio in memory for HTTP upload.
    pub fn start(
        level: Arc<AtomicU32>,
        on_error: impl Fn(String) + Send + 'static,
    ) -> Result<Self, String> {
        Self::start_inner(level, None, Box::new(on_error))
    }

    /// Open the default input device and stream ~100 ms mono `f32` chunks at the
    /// microphone's native rate. Resampling/encoding happens on the consumer.
    pub fn start_streaming(
        level: Arc<AtomicU32>,
        chunk_tx: Sender<Vec<f32>>,
        on_error: impl Fn(String) + Send + 'static,
    ) -> Result<Self, String> {
        Self::start_inner(level, Some(chunk_tx), Box::new(on_error))
    }

    /// Sample rate (Hz) of the chunk stream handed to `chunk_tx`.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn start_inner(
        level: Arc<AtomicU32>,
        chunk_tx: Option<Sender<Vec<f32>>>,
        on_error: Box<dyn Fn(String) + Send>,
    ) -> Result<Self, String> {
        level.store(0.0f32.to_bits(), Ordering::Relaxed);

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

        // Pre-allocated so the realtime callback never grows the buffer.
        let buffer = Arc::new(Mutex::new(Vec::with_capacity(sample_rate as usize)));
        let overflow = Arc::new(AtomicBool::new(false));
        let callback_tx = chunk_tx.clone();

        let err_fn = move |err: cpal::StreamError| {
            crate::dlog!("[audio] stream error: {err}");
            on_error(format!("microphone stream stopped: {err}"));
        };

        let stream = match sample_format {
            SampleFormat::F32 => Self::build::<f32>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx.clone(),
                sample_rate,
                err_fn,
            ),
            SampleFormat::I16 => Self::build::<i16>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx.clone(),
                sample_rate,
                err_fn,
            ),
            SampleFormat::U16 => Self::build::<u16>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx.clone(),
                sample_rate,
                err_fn,
            ),
            SampleFormat::I8 => Self::build::<i8>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx.clone(),
                sample_rate,
                err_fn,
            ),
            SampleFormat::U8 => Self::build::<u8>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx.clone(),
                sample_rate,
                err_fn,
            ),
            SampleFormat::I32 => Self::build::<i32>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx.clone(),
                sample_rate,
                err_fn,
            ),
            SampleFormat::U32 => Self::build::<u32>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx.clone(),
                sample_rate,
                err_fn,
            ),
            SampleFormat::F64 => Self::build::<f64>(
                &device,
                &config,
                channels,
                buffer.clone(),
                overflow.clone(),
                level.clone(),
                callback_tx,
                sample_rate,
                err_fn,
            ),
            other => return Err(format!("unsupported microphone sample format: {other:?}")),
        }?;

        stream
            .play()
            .map_err(|e| format!("could not start microphone: {e}"))?;

        Ok(Self {
            _stream: stream,
            buffer,
            sample_rate,
            overflow,
            level,
            chunk_tx,
        })
    }

    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn build<T>(
        device: &cpal::Device,
        config: &StreamConfig,
        channels: usize,
        buffer: Arc<Mutex<Vec<f32>>>,
        overflow: Arc<AtomicBool>,
        level: Arc<AtomicU32>,
        chunk_tx: Option<Sender<Vec<f32>>>,
        sample_rate: u32,
        err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
    ) -> Result<cpal::Stream, String>
    where
        T: cpal::SizedSample,
        f32: cpal::FromSample<T>,
    {
        let channels = channels.max(1);
        let chunk_samples = (sample_rate as usize / 10).max(160); // ~100 ms
                                                                  // Swap target so the audio Vec keeps its capacity across chunks.
        let mut scratch: Vec<f32> = Vec::with_capacity(chunk_samples * 2);

        device
            .build_input_stream(
                config,
                move |data: &[T], _| {
                    if overflow.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(mut buf) = buffer.try_lock() else {
                        // The consumer is draining; dropping one callback is
                        // cheaper than blocking the audio thread.
                        return;
                    };

                    let mut sum_sq = 0.0f32;
                    let mut frames = 0usize;
                    for frame in data.chunks(channels) {
                        let mono = frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>()
                            / channels as f32;
                        sum_sq += mono * mono;
                        frames += 1;
                        buf.push(mono);
                    }
                    if frames > 0 {
                        let rms = (sum_sq / frames as f32).sqrt();
                        // Boost conversational mic levels (~0.02..0.25 RMS) into a responsive 0..1 curve.
                        let normalized = (rms * 5.5).sqrt().clamp(0.0, 1.0);
                        let prev = f32::from_bits(level.load(Ordering::Relaxed));
                        let smoothed = if normalized > prev {
                            prev * 0.35 + normalized * 0.65
                        } else {
                            prev * 0.72 + normalized * 0.28
                        };
                        level.store(smoothed.to_bits(), Ordering::Relaxed);
                    }

                    if let Some(ref tx) = chunk_tx {
                        if buf.len() >= chunk_samples {
                            scratch.clear();
                            scratch.append(&mut buf);
                            let _ = tx.send(std::mem::take(&mut scratch));
                        }
                    } else if buf.len() >= sample_rate as usize * MAX_RECORDING_SECS {
                        overflow.store(true, Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("could not open microphone: {e}"))
    }

    /// Discard the recording and release the microphone.
    pub fn cancel(self) {
        self.level.store(0.0f32.to_bits(), Ordering::Relaxed);
        drop(self._stream);
        drop(self.chunk_tx);
    }

    /// Stop a streaming recording, flush any tail audio (<100 ms) into the sink,
    /// and close the channel so the WebSocket thread flushes and sends `{"type":"close"}`.
    pub fn finish_streaming(self) {
        let Self {
            _stream,
            buffer,
            level,
            chunk_tx,
            ..
        } = self;
        level.store(0.0f32.to_bits(), Ordering::Relaxed);
        drop(_stream);

        if let Some(tx) = chunk_tx {
            let tail = buffer
                .lock()
                .map(|mut b| std::mem::take(&mut *b))
                .unwrap_or_default();
            if !tail.is_empty() {
                let _ = tx.send(tail);
            }
            drop(tx);
        }
    }

    /// Stop capturing and return a 16 kHz mono WAV file (in memory).
    pub fn finish(self) -> Result<Vec<u8>, String> {
        // Dropping the stream first releases the device; the buffer is ours to keep.
        let (buffer, sample_rate, overflow) = {
            let Self {
                _stream,
                buffer,
                sample_rate,
                overflow,
                level,
                chunk_tx,
                ..
            } = self;
            level.store(0.0f32.to_bits(), Ordering::Relaxed);
            drop(_stream);
            drop(chunk_tx);
            (buffer, sample_rate, overflow)
        };

        let samples = buffer
            .lock()
            .map(|mut b| std::mem::take(&mut *b))
            .unwrap_or_default();

        if overflow.load(Ordering::Relaxed)
            || samples.len() >= sample_rate as usize * MAX_RECORDING_SECS
        {
            return Err("recording was too long (over 10 minutes) and was discarded".into());
        }
        if samples.len() < (sample_rate as usize) / 10 {
            return Err("recording was too short — hold the key a moment longer".into());
        }

        // Silence has to be rejected *before* upload: Whisper-family models
        // invent fluent text when handed a silent clip.
        let Some((first, last)) = speech_bounds(&samples) else {
            return Err("no speech detected — nothing was recorded".into());
        };
        let speech_secs = (last - first + 1) as f32 / sample_rate.max(1) as f32;
        if speech_secs < 0.15 {
            return Err("recording was too short — hold the key a moment longer".into());
        }

        let trimmed = trim_bounds(&samples, first, last, sample_rate);
        let mut resampled = resample_audio(trimmed, sample_rate, TARGET_RATE);
        normalize_quiet_speech(&mut resampled);
        Ok(encode_wav_16(&resampled, TARGET_RATE))
    }
}

/// First and last sample that carry speech energy.
fn speech_bounds(samples: &[f32]) -> Option<(usize, usize)> {
    const THRESHOLD: f32 = 0.008;
    let first = samples.iter().position(|s| s.abs() >= THRESHOLD)?;
    let last = samples.iter().rposition(|s| s.abs() >= THRESHOLD)?;
    Some((first, last))
}

/// Keep 150 ms of context around the speech so onsets and endings are not clipped.
fn trim_bounds(samples: &[f32], first: usize, last: usize, sample_rate: u32) -> &[f32] {
    let pad = (sample_rate as usize * 15) / 100; // 150 ms
    let lo = first.saturating_sub(pad);
    let hi = (last + 1 + pad).min(samples.len());
    &samples[lo..hi]
}

/// Gently boost quiet microphone recordings so Whisper/STT doesn't struggle with
/// low-gain laptop mics, without amplifying pure silence or clipping loud speech.
fn normalize_quiet_speech(samples: &mut [f32]) {
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 0.02 && peak < 0.35 {
        let gain = (0.7 / peak).min(6.0);
        for s in samples.iter_mut() {
            *s = (*s * gain).clamp(-1.0, 1.0);
        }
    }
}

/// Trim leading and trailing dead air while keeping a 150 ms safety pad so speech
/// onsets and endings are never clipped.
///
/// Returns `None` when the clip contains no speech at all.
#[cfg(test)]
fn trim_silence(samples: &[f32], sample_rate: u32) -> Option<&[f32]> {
    let (first, last) = speech_bounds(samples)?;
    Some(trim_bounds(samples, first, last, sample_rate))
}

/// Anti-aliased resampler: applies a windowed-sinc low-pass kernel when
/// downsampling (preventing 48 kHz -> 16 kHz high-frequency aliasing that
/// corrupts consonants), and linear interpolation when upsampling.
pub fn resample_audio(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);

    if from > to {
        // Downsampling: Hann-windowed sinc low-pass filter with cutoff at target Nyquist.
        let cutoff = to as f64 / from as f64;
        let half_width = (4.0 * ratio).ceil() as isize;
        let pi = std::f64::consts::PI;

        for i in 0..out_len {
            let center = i as f64 * ratio;
            let base = center.floor() as isize;
            let lo = (base - half_width).max(0);
            let hi = (base + half_width).min(input.len() as isize - 1);

            let mut acc = 0.0f64;
            let mut w_sum = 0.0f64;
            for j in lo..=hi {
                let d = j as f64 - center;
                let sinc = if d.abs() < 1e-9 {
                    cutoff
                } else {
                    (pi * cutoff * d).sin() / (pi * d)
                };
                let window = 0.5 * (1.0 + (pi * d / (half_width as f64 + 1.0)).cos());
                let w = sinc * window;
                acc += input[j as usize] as f64 * w;
                w_sum += w;
            }
            out.push(if w_sum.abs() > 1e-12 {
                (acc / w_sum) as f32
            } else {
                0.0
            });
        }
    } else {
        for i in 0..out_len {
            let pos = i as f64 * ratio;
            let idx = pos as usize;
            let frac = (pos - idx as f64) as f32;
            let a = input.get(idx).copied().unwrap_or(0.0);
            let b = input.get(idx + 1).copied().unwrap_or(a);
            out.push(a + (b - a) * frac);
        }
    }
    out
}

/// Encode f32 samples as raw 16-bit signed little-endian PCM (`pcm_s16le`).
pub fn encode_pcm_s16le(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Resample (if needed) and encode a mono f32 chunk for a streaming sink.
pub fn chunk_to_pcm(samples: &[f32], from: u32, to: u32) -> Vec<u8> {
    if from == to {
        encode_pcm_s16le(samples)
    } else {
        encode_pcm_s16le(&resample_audio(samples, from, to))
    }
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

    out.extend_from_slice(&encode_pcm_s16le(samples));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_preserves_length_proportion() {
        let input = vec![0.5f32; 48_000];
        let out = resample_audio(&input, 48_000, TARGET_RATE);
        assert_eq!(out.len(), TARGET_RATE as usize);
        assert!((out[100] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn downsample_attenuates_high_frequency_aliasing() {
        // 16 kHz tone inside a 48 kHz signal would alias directly to DC under naive point decimation!
        let input: Vec<f32> = (0..4800)
            .map(|i| (2.0 * std::f32::consts::PI * 16_000.0 * i as f32 / 48_000.0).cos())
            .collect();
        let out = resample_audio(&input, 48_000, TARGET_RATE);
        let mid = &out[200..out.len() - 200];
        let max_alias = mid.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(
            max_alias < 0.05,
            "expected strong anti-aliasing, got {max_alias}"
        );
    }

    #[test]
    fn wav_header_matches_pcm_mono_format() {
        let wav = encode_wav_16(&[0.0, 1.0, -1.0], TARGET_RATE);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 6);
    }

    #[test]
    fn silence_trimming_drops_long_dead_air() {
        let mut audio = vec![0.0f32; 16_000]; // 1s silence
        audio.extend(vec![0.2f32; 8_000]); // 0.5s speech
        audio.extend(vec![0.0f32; 16_000]); // 1s silence
        let trimmed = trim_silence(&audio, 16_000).expect("speech present");
        // 0.5s speech + 0.15s head pad + 0.15s tail pad = 0.8s (12_800 samples)
        assert_eq!(trimmed.len(), 12_800);
    }

    #[test]
    fn pure_silence_is_rejected_instead_of_uploaded() {
        let silence = vec![0.0f32; 16_000 * 3];
        assert!(trim_silence(&silence, 16_000).is_none());
    }

    #[test]
    fn near_silent_dither_is_still_treated_as_silence() {
        let low = vec![0.001f32; 16_000];
        assert!(trim_silence(&low, 16_000).is_none());
    }

    #[test]
    fn streaming_rate_prefers_native_and_falls_back_to_48k() {
        assert_eq!(streaming_rate_for(44_100), 44_100);
        assert_eq!(streaming_rate_for(96_000), 48_000);
        assert_eq!(streaming_rate_for(8_000), 8_000);
    }

    #[test]
    fn chunk_encoding_matches_source_rate_without_resampling() {
        let pcm = chunk_to_pcm(&[1.0, -1.0], 16_000, 16_000);
        assert_eq!(pcm.len(), 4);
        assert_eq!(&pcm[0..2], &i16::MAX.to_le_bytes());
    }
}

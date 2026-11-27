use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use std::sync::{Arc, Mutex};

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

pub struct AudioRecorder {
    samples: Arc<Mutex<Vec<i16>>>,
    level: Arc<Mutex<f32>>,
    stream: Option<Stream>,
}

// SAFETY: AudioRecorder is always accessed under a Mutex on command calls.
unsafe impl Send for AudioRecorder {}

impl AudioRecorder {
    pub fn new() -> Self {
        Self {
            samples: Arc::new(Mutex::new(Vec::new())),
            level: Arc::new(Mutex::new(0.0)),
            stream: None,
        }
    }

    pub fn current_level(&self) -> f32 {
        *self.level.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn start(&mut self) -> Result<(), String> {
        if self.stream.is_some() {
            return Ok(());
        }
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "No microphone input device found".to_string())?;
        let supported = device
            .default_input_config()
            .map_err(|e| format!("Mic config error: {e}"))?;

        let in_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let sample_format = supported.sample_format();
        let config = supported.config();

        if let Ok(mut buf) = self.samples.lock() {
            buf.clear();
        }
        if let Ok(mut lvl) = self.level.lock() {
            *lvl = 0.0;
        }

        let samples_ref = Arc::clone(&self.samples);
        let level_ref = Arc::clone(&self.level);
        let err_fn = |err| eprintln!("[brain:audio] stream error: {err}");

        let stream = match sample_format {
            SampleFormat::F32 => {
                let mut carry = 0.0f64;
                device.build_input_stream(
                    &config,
                    move |data: &[f32], _| {
                        push_resampled_f32(data, channels, in_rate, &mut carry, &samples_ref, &level_ref);
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::I16 => {
                let mut carry = 0.0f64;
                device.build_input_stream(
                    &config,
                    move |data: &[i16], _| {
                        let floats: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                        push_resampled_f32(&floats, channels, in_rate, &mut carry, &samples_ref, &level_ref);
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::U16 => {
                let mut carry = 0.0f64;
                device.build_input_stream(
                    &config,
                    move |data: &[u16], _| {
                        let floats: Vec<f32> = data
                            .iter()
                            .map(|&s| (s as f32 / 32768.0) - 1.0)
                            .collect();
                        push_resampled_f32(&floats, channels, in_rate, &mut carry, &samples_ref, &level_ref);
                    },
                    err_fn,
                    None,
                )
            }
            other => return Err(format!("Unsupported mic sample format: {other:?}")),
        }
        .map_err(|e| format!("Could not open microphone: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("Could not start recording: {e}"))?;
        self.stream = Some(stream);
        Ok(())
    }

    pub fn stop(&mut self) -> Vec<i16> {
        self.stream.take();
        if let Ok(mut lvl) = self.level.lock() {
            *lvl = 0.0;
        }
        let mut buf = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *buf)
    }
}

fn push_resampled_f32(
    interleaved: &[f32],
    channels: usize,
    in_rate: u32,
    carry: &mut f64,
    out: &Arc<Mutex<Vec<i16>>>,
    level: &Arc<Mutex<f32>>,
) {
    if channels == 0 || interleaved.is_empty() {
        return;
    }
    let frames = interleaved.len() / channels;
    let step = in_rate as f64 / TARGET_SAMPLE_RATE as f64;
    let mut sum_sq = 0.0f32;
    let mut mono_count = 0usize;

    let mut chunk_out = Vec::with_capacity((frames as f64 / step).ceil() as usize + 2);
    let mut pos = *carry;
    while (pos as usize) < frames {
        let f = pos as usize;
        let mut mono = 0.0f32;
        for c in 0..channels {
            mono += interleaved[f * channels + c];
        }
        mono /= channels as f32;
        sum_sq += mono * mono;
        mono_count += 1;
        chunk_out.push((mono.clamp(-1.0, 1.0) * 32767.0) as i16);
        pos += step;
    }
    *carry = pos - frames as f64;

    if mono_count > 0 {
        let rms = (sum_sq / mono_count as f32).sqrt();
        if let Ok(mut lvl) = level.lock() {
            let norm = (rms * 5.5).clamp(0.0, 1.0);
            *lvl = *lvl * 0.35 + norm * 0.65;
        }
    }
    if let Ok(mut buf) = out.lock() {
        buf.extend_from_slice(&chunk_out);
    }
}

pub fn compute_rms(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = pcm
        .iter()
        .map(|&s| {
            let v = s as f64 / 32768.0;
            v * v
        })
        .sum();
    (sum_sq / pcm.len() as f64).sqrt() as f32
}

pub fn encode_wav_pcm16(pcm: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for &s in pcm {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

/// Splits 16kHz mono PCM into <=30s WAV chunks, skipping silent chunks on-device.
pub fn split_wav_chunks_skip_silence(
    pcm: &[i16],
    sample_rate: u32,
    chunk_secs: usize,
    silence_rms_threshold: f32,
) -> (Vec<Vec<u8>>, usize) {
    let chunk_samples = (sample_rate as usize) * chunk_secs.max(1);
    let min_samples = (sample_rate as usize) / 8;
    let mut speech_chunks = Vec::new();
    let mut skipped_silent = 0usize;

    for slice in pcm.chunks(chunk_samples) {
        if slice.len() < min_samples || compute_rms(slice) < silence_rms_threshold {
            skipped_silent += 1;
            continue;
        }
        speech_chunks.push(encode_wav_pcm16(slice, sample_rate));
    }
    (speech_chunks, skipped_silent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_silent_chunks_and_encodes_valid_wav() {
        let sr = 16_000;
        let mut pcm = vec![0i16; sr * 30];
        for i in 0..(sr * 2) {
            let v = ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI) / sr as f32).sin();
            pcm.push((v * 12_000.0) as i16);
        }
        let (chunks, skipped) = split_wav_chunks_skip_silence(&pcm, sr as u32, 30, 0.008);
        assert_eq!(skipped, 1);
        assert_eq!(chunks.len(), 1);
        assert_eq!(&chunks[0][0..4], b"RIFF");
        assert_eq!(&chunks[0][8..12], b"WAVE");
    }
}

//! Audio helpers: downmix, resampling to 16 kHz mono, WAV loading and (feature `mic`) capture.

use rubato::{FftFixedIn, Resampler};

use crate::error::{Result, VoiceError};
use crate::SAMPLE_RATE;

/// Average interleaved multi-channel audio to mono.
pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks_exact(channels)
        .map(|f| f.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Streaming resampler from any input rate to 16 kHz mono.
pub struct To16kMono {
    channels: usize,
    inner: Option<FftFixedIn<f32>>,
    pending: Vec<f32>,
    chunk: usize,
}

impl To16kMono {
    /// Resampler from `in_rate` Hz with `channels` interleaved channels to 16 kHz mono.
    pub fn new(in_rate: u32, channels: usize) -> Result<Self> {
        let chunk = 1024;
        let inner = if in_rate == SAMPLE_RATE {
            None
        } else {
            Some(
                FftFixedIn::<f32>::new(in_rate as usize, SAMPLE_RATE as usize, chunk, 2, 1)
                    .map_err(|e| VoiceError::Audio(e.to_string()))?,
            )
        };
        Ok(Self {
            channels,
            inner,
            pending: Vec::new(),
            chunk,
        })
    }

    /// Feed interleaved input samples, get whatever 16 kHz mono samples are ready.
    pub fn process(&mut self, interleaved: &[f32]) -> Vec<f32> {
        let mono = downmix(interleaved, self.channels);
        let Some(rs) = self.inner.as_mut() else {
            return mono;
        };
        self.pending.extend_from_slice(&mono);
        let mut out = Vec::new();
        while self.pending.len() >= self.chunk {
            let block: Vec<f32> = self.pending.drain(..self.chunk).collect();
            match rs.process(&[block], None) {
                Ok(mut v) => out.append(&mut v[0]),
                Err(e) => tracing::warn!("resample error: {e}"),
            }
        }
        out
    }
}

/// Read a WAV file into 16 kHz mono f32 samples (any rate, 16-bit int or 32-bit float).
pub fn load_wav_16k(path: &std::path::Path) -> Result<Vec<f32>> {
    let mut r = hound::WavReader::open(path).map_err(|e| VoiceError::Audio(e.to_string()))?;
    let spec = r.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()
            .map_err(|e| VoiceError::Audio(e.to_string()))?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<std::result::Result<_, _>>()
                .map_err(|e| VoiceError::Audio(e.to_string()))?
        }
    };
    let mut rs = To16kMono::new(spec.sample_rate, spec.channels as usize)?;
    let mut out = rs.process(&samples);
    // Flush the tail that did not fill a whole resampler block.
    if rs.inner.is_some() {
        let pad = vec![0.0f32; rs.chunk * rs.channels];
        out.extend(rs.process(&pad));
    }
    Ok(out)
}

#[cfg(feature = "mic")]
pub use mic::MicCapture;

#[cfg(feature = "mic")]
mod mic {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::mpsc::Sender;

    /// Default-input-device capture that delivers 16 kHz mono f32 chunks to a channel.
    /// Opening it needs microphone permission (TCC on macOS); nothing in the test suite
    /// or the file-driven demo creates one.
    pub struct MicCapture {
        _stream: cpal::Stream,
        /// Name of the input device in use.
        pub device_name: String,
    }

    impl MicCapture {
        /// Start capturing from the default input device, sending 16 kHz mono chunks to `tx`.
        pub fn start(tx: Sender<Vec<f32>>) -> Result<Self> {
            let host = cpal::default_host();
            let dev = host
                .default_input_device()
                .ok_or_else(|| VoiceError::Audio("no default input device".into()))?;
            let cfg = dev
                .default_input_config()
                .map_err(|e| VoiceError::Audio(e.to_string()))?;
            let rate = cfg.sample_rate();
            let channels = cfg.channels() as usize;
            let mut rs = To16kMono::new(rate, channels)?;
            let err_fn = |e: cpal::Error| tracing::warn!("input stream error: {e}");
            let stream = match cfg.sample_format() {
                cpal::SampleFormat::F32 => dev.build_input_stream(
                    cfg.into(),
                    move |data: &[f32], _: &_| {
                        let out = rs.process(data);
                        if !out.is_empty() {
                            let _ = tx.send(out);
                        }
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::I16 => dev.build_input_stream(
                    cfg.into(),
                    move |data: &[i16], _: &_| {
                        let f: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                        let out = rs.process(&f);
                        if !out.is_empty() {
                            let _ = tx.send(out);
                        }
                    },
                    err_fn,
                    None,
                ),
                other => {
                    return Err(VoiceError::Audio(format!(
                        "unsupported sample format {other}"
                    )))
                }
            }
            .map_err(|e| VoiceError::Audio(e.to_string()))?;
            stream
                .play()
                .map_err(|e| VoiceError::Audio(e.to_string()))?;
            Ok(Self {
                _stream: stream,
                device_name: dev.id().map(|i| i.to_string()).unwrap_or_default(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_averages_channels() {
        assert_eq!(downmix(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
    }

    #[test]
    fn resamples_48k_stereo_to_16k_mono() {
        let mut rs = To16kMono::new(48_000, 2).unwrap();
        let input = vec![0.1f32; 48_000 * 2]; // one second, stereo
        let mut out = rs.process(&input);
        out.extend(rs.process(&vec![0.0; 4096 * 2]));
        assert!((15_000..=17_500).contains(&out.len()), "len {}", out.len());
    }

    #[test]
    fn passthrough_at_16k() {
        let mut rs = To16kMono::new(16_000, 1).unwrap();
        assert_eq!(rs.process(&[0.25, -0.25]), vec![0.25, -0.25]);
    }
}

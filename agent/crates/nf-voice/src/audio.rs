//! Audio helpers: downmix, resampling to 16 kHz mono, WAV loading and (feature `mic`) capture.

use crate::error::{Result, VoiceError};
use crate::resample::Resample;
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

/// Seconds since this program first asked: one clock for everything that is heard and played.
pub fn clock() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

/// Streaming resampler from any input rate to 16 kHz mono.
pub struct To16kMono {
    channels: usize,
    inner: Option<Resample>,
    rate: f64,
    /// Samples taken in and given out so far.
    taken: u64,
    given: u64,
}

impl To16kMono {
    /// Resampler from `in_rate` Hz with `channels` interleaved channels to 16 kHz mono.
    pub fn new(in_rate: u32, channels: usize) -> Result<Self> {
        if in_rate == 0 {
            return Err(VoiceError::Audio("a device without a rate".into()));
        }
        Ok(Self {
            channels,
            inner: (in_rate != SAMPLE_RATE).then(|| Resample::new(in_rate)),
            rate: f64::from(in_rate),
            taken: 0,
            given: 0,
        })
    }

    /// [`Self::process`] for sound whose first sample is of the time `at`: gives back what is
    /// ready and the time of its first sample.
    pub fn process_at(&mut self, interleaved: &[f32], at: f64) -> (Vec<f32>, f64) {
        let (taken, given) = (self.taken as f64, self.given as f64);
        let out = self.process(interleaved);
        self.taken += (interleaved.len() / self.channels.max(1)) as u64;
        self.given += out.len() as u64;
        let place = given * self.rate / f64::from(SAMPLE_RATE);
        (out, at + (place - taken) / self.rate)
    }

    /// Feed interleaved input samples, get whatever 16 kHz mono samples are ready.
    pub fn process(&mut self, interleaved: &[f32]) -> Vec<f32> {
        let mono = downmix(interleaved, self.channels);
        match self.inner.as_mut() {
            Some(r) => r.process(&mono),
            None => mono,
        }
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
        let pad = vec![0.0f32; spec.sample_rate as usize / 100 * rs.channels];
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{sync_channel, Sender};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    /// How often the system default input is checked.
    const POLL: Duration = Duration::from_millis(1000);

    /// Capture from the system default input device, delivered as 16 kHz mono f32 chunks.
    ///
    /// The device follows the system: when the default input changes (headphones connected or
    /// chosen in Sound settings) or the open device fails or disappears, the stream is reopened
    /// on the current default within about a second. Opening it needs microphone permission (TCC
    /// on macOS); nothing in the test suite or the file-driven demo creates one.
    pub struct MicCapture {
        /// Name of the input device in use when capture started.
        pub device_name: String,
        stop: Arc<AtomicBool>,
        worker: Option<JoinHandle<()>>,
    }

    impl MicCapture {
        /// Start capturing from the default input device, sending 16 kHz mono chunks to `tx`.
        /// Fails only when no input device can be opened at start.
        /// With every chunk goes the time of its first sample ([`clock`]).
        pub fn start(tx: Sender<(Vec<f32>, f64)>) -> Result<Self> {
            let stop = Arc::new(AtomicBool::new(false));
            let (ready_tx, ready_rx) = sync_channel::<Result<String>>(1);
            let stop2 = stop.clone();
            // cpal streams are not Send on every platform, so one thread owns the stream for its
            // whole life and rebuilds it there.
            let worker = std::thread::Builder::new()
                .name("nf-mic".into())
                .spawn(move || supervise(tx, stop2, ready_tx))
                .map_err(|e| VoiceError::Audio(e.to_string()))?;
            let device_name = ready_rx
                .recv()
                .map_err(|_| VoiceError::Audio("microphone thread ended before start".into()))??;
            Ok(Self {
                device_name,
                stop,
                worker: Some(worker),
            })
        }
    }

    impl Drop for MicCapture {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(w) = self.worker.take() {
                let _ = w.join();
            }
        }
    }

    fn device_key(dev: &cpal::Device) -> String {
        dev.id().map(|i| i.to_string()).unwrap_or_default()
    }

    fn supervise(
        tx: Sender<(Vec<f32>, f64)>,
        stop: Arc<AtomicBool>,
        ready: std::sync::mpsc::SyncSender<Result<String>>,
    ) {
        let host = cpal::default_host();
        let failed = Arc::new(AtomicBool::new(false));
        let open = |failed: &Arc<AtomicBool>| -> Result<(cpal::Stream, String)> {
            let dev = host
                .default_input_device()
                .ok_or_else(|| VoiceError::Audio("no default input device".into()))?;
            let key = device_key(&dev);
            let stream = open_stream(&dev, tx.clone(), failed.clone())?;
            Ok((stream, key))
        };
        let (mut stream, mut key) = match open(&failed) {
            Ok(v) => v,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        let _ = ready.send(Ok(key.clone()));
        while !stop.load(Ordering::SeqCst) {
            std::thread::sleep(POLL);
            let now = host.default_input_device().map(|d| device_key(&d));
            let changed = now.as_deref().is_some_and(|k| k != key);
            if !changed && !failed.load(Ordering::SeqCst) {
                continue;
            }
            drop(stream);
            failed.store(false, Ordering::SeqCst);
            // Reopen on the current default; while none can be opened, keep trying each poll.
            loop {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                match open(&failed) {
                    Ok((s, k)) => {
                        eprintln!("microphone: now listening on {k} (the system default input)");
                        tracing::info!(device = %k, "microphone switched");
                        stream = s;
                        key = k;
                        break;
                    }
                    Err(e) => {
                        tracing::warn!("cannot open the default input yet: {e}");
                        std::thread::sleep(POLL);
                    }
                }
            }
        }
    }

    /// When the first sample of a buffer was taken.
    fn taken_at(info: &cpal::InputCallbackInfo) -> f64 {
        let t = info.timestamp();
        clock() - t.callback.duration_since(t.capture).as_secs_f64()
    }

    fn open_stream(
        dev: &cpal::Device,
        tx: Sender<(Vec<f32>, f64)>,
        failed: Arc<AtomicBool>,
    ) -> Result<cpal::Stream> {
        let cfg = dev
            .default_input_config()
            .map_err(|e| VoiceError::Audio(e.to_string()))?;
        let rate = cfg.sample_rate();
        let channels = cfg.channels() as usize;
        let mut rs = To16kMono::new(rate, channels)?;
        let err_fn = move |e: cpal::Error| {
            tracing::warn!("input stream error: {e}");
            failed.store(true, Ordering::SeqCst);
        };
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => dev.build_input_stream(
                cfg.into(),
                move |data: &[f32], info: &cpal::InputCallbackInfo| {
                    let out = rs.process_at(data, taken_at(info));
                    if !out.0.is_empty() {
                        let _ = tx.send(out);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => dev.build_input_stream(
                cfg.into(),
                move |data: &[i16], info: &cpal::InputCallbackInfo| {
                    let f: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                    let out = rs.process_at(&f, taken_at(info));
                    if !out.0.is_empty() {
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
        Ok(stream)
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
    fn a_resampled_click_keeps_its_time() {
        // A click 0.5 s after the start, in buffers of 512, at two rates.
        for rate in [48_000u32, 44_100] {
            let mut rs = To16kMono::new(rate, 1).unwrap();
            let mut x = vec![0.0f32; rate as usize];
            x[rate as usize / 2] = 1.0;
            let mut best = (0.0f32, 0.0f64);
            for (i, b) in x.chunks(512).enumerate() {
                let (out, at) = rs.process_at(b, 7.0 + (i * 512) as f64 / f64::from(rate));
                for (k, s) in out.iter().enumerate() {
                    if s.abs() > best.0 {
                        best = (s.abs(), at + k as f64 / 16_000.0);
                    }
                }
            }
            assert!((best.1 - 7.5).abs() < 0.0015, "{rate}: {best:?}");
        }
    }

    #[test]
    fn passthrough_at_16k() {
        let mut rs = To16kMono::new(16_000, 1).unwrap();
        assert_eq!(rs.process(&[0.25, -0.25]), vec![0.25, -0.25]);
    }
}

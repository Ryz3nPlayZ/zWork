//! Microphone capture for dictation.
//!
//! Records the default input device with `cpal`, folds it to mono f32, and
//! converts snapshots (partial while talking, final on stop) into the 16 kHz
//! mono 16-bit LE PCM the backend's whisper endpoint expects.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, Sample, SampleFormat, SizedSample};

    /// A live microphone tap that can be sampled while recording.
    #[derive(Clone)]
    pub struct MicTap {
        samples: Arc<Mutex<Vec<f32>>>,
        sample_rate: u32,
        active: Arc<AtomicBool>,
    }

    impl MicTap {
        pub fn is_active(&self) -> bool {
            self.active.load(Ordering::Relaxed)
        }

        pub fn duration_secs(&self) -> f32 {
            let n = self.samples.lock().map(|s| s.len()).unwrap_or(0);
            n as f32 / self.sample_rate.max(1) as f32
        }

        /// Downmixed mono 16 kHz 16-bit LE PCM captured so far.
        pub fn pcm16(&self) -> Vec<u8> {
            let guard = match self.samples.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            pcm16_from_mono(&guard, self.sample_rate)
        }
    }

    /// Names of every available input device (for the microphone picker).
    pub fn input_devices() -> Vec<String> {
        let host = cpal::default_host();
        let mut names: Vec<String> = Vec::new();
        if let Ok(devices) = host.input_devices() {
            for device in devices {
                let name = device.to_string();
                if !name.trim().is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }

    /// Name of the current Windows default input device, if any.
    pub fn default_input_name() -> Option<String> {
        cpal::default_host().default_input_device().map(|d| d.to_string())
    }

    pub struct Recorder {
        stream: Option<cpal::Stream>,
        tap: MicTap,
    }

    impl Recorder {
        /// Starts recording from the microphone matching `selected` (or the
        /// system default when empty / no longer connected).
        pub fn start(selected: &str) -> Result<Self, String> {
            let host = cpal::default_host();
            let mut devices: Vec<cpal::Device> = host
                .input_devices()
                .ok()
                .map(|it| it.collect())
                .unwrap_or_default();
            let wanted = selected.trim();
            let chosen = if !wanted.is_empty() {
                devices.iter().position(|d| d.to_string() == wanted).map(|i| devices.remove(i))
            } else {
                None
            };
            let device = chosen
                .or_else(|| host.default_input_device())
                .or_else(|| devices.into_iter().next())
                .ok_or_else(|| {
                    "No microphone was found. Plug one in and check Windows microphone settings.".to_string()
                })?;
            let supported = device
                .default_input_config()
                .map_err(|e| format!("Couldn't open the microphone: {e}"))?;
            let format = supported.sample_format();
            let config = supported.config();
            let sample_rate = config.sample_rate;
            let channels = config.channels.max(1);
            let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
            let build = |format| -> Result<cpal::Stream, cpal::Error> {
                match format {
                    SampleFormat::F32 => build_stream::<f32>(&device, &config, &samples, channels, sample_rate),
                    SampleFormat::I16 => build_stream::<i16>(&device, &config, &samples, channels, sample_rate),
                    SampleFormat::U16 => build_stream::<u16>(&device, &config, &samples, channels, sample_rate),
                    SampleFormat::I32 => build_stream::<i32>(&device, &config, &samples, channels, sample_rate),
                    SampleFormat::I8 => build_stream::<i8>(&device, &config, &samples, channels, sample_rate),
                    SampleFormat::U8 => build_stream::<u8>(&device, &config, &samples, channels, sample_rate),
                    other => {
                        eprintln!("unsupported microphone sample format: {other}");
                        Err(cpal::ErrorKind::UnsupportedConfig.into())
                    }
                }
            };
            let stream = build(format)
                .map_err(|e| format!("Couldn't start the microphone: {e}"))?;
            stream
                .play()
                .map_err(|e| format!("Couldn't start the microphone: {e}"))?;
            Ok(Self {
                stream: Some(stream),
                tap: MicTap {
                    samples,
                    sample_rate,
                    active: Arc::new(AtomicBool::new(true)),
                },
            })
        }

        pub fn tap(&self) -> MicTap {
            self.tap.clone()
        }

        /// Stops capture and returns the full recording as 16 kHz mono PCM16 LE.
        pub fn stop(mut self) -> Vec<u8> {
            self.tap.active.store(false, Ordering::Relaxed);
            self.stream.take();
            self.tap.pcm16()
        }
    }

    impl Drop for Recorder {
        fn drop(&mut self) {
            self.tap.active.store(false, Ordering::Relaxed);
        }
    }

    fn build_stream<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        samples: &Arc<Mutex<Vec<f32>>>,
        channels: u16,
        sample_rate: u32,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        T: SizedSample + Send + 'static,
        f32: FromSample<T>,
    {
        let ch = channels.max(1) as usize;
        // Cap at three minutes so a forgotten recording cannot grow forever.
        let max_samples = sample_rate as usize * 180;
        let buf = samples.clone();
        let err_fn = |e| eprintln!("microphone stream error: {e}");
        device.build_input_stream::<T, _, _>(
            config.clone(),
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let mut out = match buf.lock() {
                    Ok(g) => g,
                    Err(e) => e.into_inner(),
                };
                if out.len() >= max_samples {
                    return;
                }
                // Fold interleaved channels to mono by averaging each frame.
                for frame in data.chunks(ch) {
                    let sum: f32 = frame.iter().map(|&s| f32::from_sample(s)).sum();
                    out.push(sum / frame.len().max(1) as f32);
                    if out.len() >= max_samples {
                        break;
                    }
                }
            },
            err_fn,
            None,
        )
    }

}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn input_devices() -> Vec<String> {
        Vec::new()
    }

    pub fn default_input_name() -> Option<String> {
        None
    }

    #[derive(Clone)]
    pub struct MicTap;

    impl MicTap {
        pub fn is_active(&self) -> bool {
            false
        }
        pub fn duration_secs(&self) -> f32 {
            0.0
        }
        pub fn pcm16(&self) -> Vec<u8> {
            Vec::new()
        }
    }

    pub struct Recorder;

    impl Recorder {
        pub fn start(_selected: &str) -> Result<Self, String> {
            Err("Dictation is only wired up on Windows.".into())
        }
        pub fn tap(&self) -> MicTap {
            MicTap
        }
        pub fn stop(self) -> Vec<u8> {
            Vec::new()
        }
    }
}

pub use imp::{default_input_name, input_devices, MicTap, Recorder};

/// Linear-resample mono f32 at `rate` to 16 kHz and pack as signed 16-bit LE.
fn pcm16_from_mono(samples: &[f32], rate: u32) -> Vec<u8> {
    if samples.is_empty() || rate == 0 {
        return Vec::new();
    }
    let step = rate as f64 / 16_000.0;
    let count = if step <= 1.0 {
        samples.len()
    } else {
        (((samples.len() as f64 - 1.0) / step).floor() as usize) + 1
    };
    let mut out = Vec::with_capacity(count * 2);
    for k in 0..count {
        let pos = k as f64 * step;
        let i = (pos.floor() as usize).min(samples.len() - 1);
        let frac = (pos - i as f64) as f32;
        let a = samples[i];
        let b = samples.get(i + 1).copied().unwrap_or(a);
        let v = (a + (b - a) * frac).clamp(-1.0, 1.0);
        let s = (v * 32767.0).round() as i16;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm16_downmixes_nothing_and_resamples() {
        let pcm = pcm16_from_mono(&[0.0, 0.5, -0.5, 1.0], 16_000);
        assert_eq!(pcm.len(), 8);
        let s0 = i16::from_le_bytes([pcm[0], pcm[1]]);
        assert_eq!(s0, 0);
        let s1 = i16::from_le_bytes([pcm[2], pcm[3]]);
        assert_eq!(s1, (0.5_f32 * 32767.0).round() as i16);
        // 48 kHz input is reduced to 16 kHz: one output sample per 3 input samples.
        let pcm = pcm16_from_mono(&[1.0; 48], 48_000);
        assert_eq!(pcm.len(), 16 * 2);
    }
}

//! The two recordings on disk: 16 kHz mono 16-bit WAV, appended to as audio
//! arrives. The header's sizes are left at zero while recording and the reader
//! ignores them, so a recording cut off by a crash still reads back.

use std::io::{Read, Write};
use std::path::Path;

pub const RATE: u32 = 16_000;

fn header() -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&0u32.to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&1u16.to_le_bytes()); // mono
    h.extend_from_slice(&RATE.to_le_bytes());
    h.extend_from_slice(&(RATE * 2).to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&0u32.to_le_bytes());
    h
}

/// Append 16-bit little-endian samples, writing the header first if the file is new.
pub fn append_pcm16(path: &Path, pcm: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    if f.metadata()?.len() == 0 {
        f.write_all(&header())?;
    }
    // an odd byte would shift every later sample
    f.write_all(&pcm[..pcm.len() & !1])
}

// used by system-audio capture, which Linux doesn't have
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn append_f32(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|s| ((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes())
        .collect();
    append_pcm16(path, &bytes)
}

/// The samples of a file written by `append_pcm16`, as floats in -1..1.
pub fn read(path: &Path) -> std::io::Result<Vec<f32>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut bytes)?;
    let data = bytes.get(44..).unwrap_or_default();
    Ok(data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect())
}

/// Linear resampling to 16 kHz.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
// shortcut: no low-pass before downsampling, fine for speech going to Whisper; upgrade if music matters
pub fn to_16k(samples: &[f32], rate: f64) -> Vec<f32> {
    if samples.is_empty() || rate <= 0.0 || (rate - RATE as f64).abs() < 1.0 {
        return samples.to_vec();
    }
    let step = rate / RATE as f64;
    let n = (samples.len() as f64 / step) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * step;
            let j = pos as usize;
            let frac = (pos - j as f64) as f32;
            let a = samples[j];
            let b = *samples.get(j + 1).unwrap_or(&a);
            a + (b - a) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_survives_a_missing_size() {
        let dir = std::env::temp_dir().join(format!("zwork-wav-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.wav");
        append_f32(&p, &[0.0, 0.5, -0.5]).unwrap();
        append_pcm16(&p, &[0, 0x40, 1]).unwrap(); // 0.5, then a stray byte that must be dropped
        let back = read(&p).unwrap();
        assert_eq!(back.len(), 4);
        assert!((back[1] - 0.5).abs() < 0.001 && (back[2] + 0.5).abs() < 0.001 && (back[3] - 0.5).abs() < 0.001);
        assert_eq!(&std::fs::read(&p).unwrap()[..4], b"RIFF");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn resamples_48k_to_16k() {
        let one_second: Vec<f32> = (0..48_000).map(|i| i as f32 / 48_000.0).collect();
        let out = to_16k(&one_second, 48_000.0);
        assert_eq!(out.len(), 16_000);
        assert!((out[8_000] - 0.5).abs() < 0.001);
    }
}

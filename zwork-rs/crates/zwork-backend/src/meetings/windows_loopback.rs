//! What the computer plays on Windows (WASAPI loopback on the default output),
//! so a call's other side lands in the meeting's "Others" track.
//!
//! Ported from Yogurt's recorder (app/native/yogurt-audio-win/src/win/mod.rs and
//! open.rs, FrigadeHQ/yogurt, MIT): shared mode only, 48 kHz float converted by
//! Windows where it can, the device's own float format where it won't, each try
//! on a fresh client. Yogurt's gap filler is reduced here to padding silence
//! while nothing plays, so this track stays in time with the microphone.
#![allow(non_snake_case)]

use std::time::Instant;

use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};

/// AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
const CONVERT: u32 = 0x8000_0000 | 0x0800_0000;
/// 2 s: room for a reader that looks every half second
const BUFFER_HNS: i64 = 20_000_000;

/// Same shape as the macOS tap: start, then `take` what was heard since.
/// Lives on the thread that started it (COM).
pub struct SystemTap {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: u16,
    pub rate: f64,
    started: Instant,
    written: usize,
}

fn float_format(channels: u16) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: channels,
        nSamplesPerSec: 48_000,
        nAvgBytesPerSec: 48_000 * 4 * channels as u32,
        nBlockAlign: 4 * channels,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// Mono 48 kHz float, then stereo, then the device's own float format.
fn initialize(dev: &IMMDevice) -> windows::core::Result<(IAudioClient, u16, u32)> {
    let mut last = windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
    for ch in [1u16, 2] {
        let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };
        let f = float_format(ch);
        match unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, CONVERT | AUDCLNT_STREAMFLAGS_LOOPBACK, BUFFER_HNS, 0, &f, None) } {
            Ok(()) => return Ok((client, ch, 48_000)),
            Err(e) => last = e,
        }
    }
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };
    let mix = unsafe { client.GetMixFormat()? };
    let w = unsafe { *mix };
    let (tag, bits, ch, rate) = (w.wFormatTag, w.wBitsPerSample, w.nChannels, w.nSamplesPerSec);
    // shared mode mixes in 32-bit float; anything else isn't read here
    let float = bits == 32 && (tag == 3 || tag == 0xFFFE);
    let got = if float {
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, BUFFER_HNS, 0, mix, None) }
    } else {
        Err(last)
    };
    unsafe { CoTaskMemFree(Some(mix as *const _)) };
    got.map(|()| (client, ch, rate))
}

impl SystemTap {
    pub fn start() -> Result<SystemTap, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let e: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("no audio devices: {e}"))?;
            let dev = e.GetDefaultAudioEndpoint(eRender, eConsole).map_err(|e| format!("no speakers to listen to: {e}"))?;
            let (client, channels, rate) = initialize(&dev).map_err(|e| format!("couldn't open the speakers: {e}"))?;
            let capture: IAudioCaptureClient = client.GetService().map_err(|e| e.to_string())?;
            client.Start().map_err(|e| e.to_string())?;
            Ok(SystemTap { client, capture, channels, rate: rate as f64, started: Instant::now(), written: 0 })
        }
    }

    /// Mono samples heard since the last call; silence where nothing played.
    pub fn take(&mut self) -> Vec<f32> {
        let mut out = Vec::new();
        let ch = self.channels as usize;
        unsafe {
            while let Ok(n) = self.capture.GetNextPacketSize() {
                if n == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                if self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err() {
                    break;
                }
                let n = frames as usize;
                // AUDCLNT_BUFFERFLAGS_SILENT
                if flags & 2 != 0 || data.is_null() {
                    out.extend(std::iter::repeat(0.0).take(n));
                } else {
                    let all = std::slice::from_raw_parts(data as *const f32, n * ch);
                    out.extend(all.chunks_exact(ch).map(|c| c.iter().sum::<f32>() / ch as f32));
                }
                let _ = self.capture.ReleaseBuffer(frames);
            }
        }
        // Windows sends no packets while nothing plays: fill the gap so the
        // track keeps the meeting's time (Yogurt's gap.rs, simplified).
        let due = (self.started.elapsed().as_secs_f64() * self.rate) as usize;
        let behind = due.saturating_sub(self.written + out.len());
        if out.is_empty() && behind > (self.rate as usize) / 10 {
            out.resize(behind, 0.0);
        }
        self.written += out.len();
        out
    }
}

impl Drop for SystemTap {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

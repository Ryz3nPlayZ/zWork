//! What the computer plays (the other people on a call), through a Core Audio process tap.
//!
//! Ported from Yogurt's `SystemAudio` (app/native/yogurt-audio/main.swift,
//! https://github.com/FrigadeHQ/yogurt, MIT, Copyright (c) 2026 Frigade): a global
//! tap wrapped in a private aggregate device clocked by the speakers. Needs macOS 14.2+;
//! the system asks for "System Audio Recording" the first time it starts.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_audio::*;
use objc2_core_audio_types::{AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp};
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};

/// Mono samples the audio thread has handed over and nobody has taken yet.
struct Shared {
    channels: u32,
    pending: Mutex<Vec<f32>>,
}

pub struct SystemTap {
    tap: AudioObjectID,
    agg: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
    shared: Box<Shared>,
    /// samples per second of what `take` returns
    pub rate: f64,
}

// The ids are plain numbers and `Shared` is behind a mutex.
unsafe impl Send for SystemTap {}

fn address(selector: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    }
}

unsafe fn get<T>(obj: AudioObjectID, selector: u32, out: &mut T) -> bool {
    let mut a = address(selector);
    let mut size = std::mem::size_of::<T>() as u32;
    unsafe {
        AudioObjectGetPropertyData(
            obj,
            NonNull::from(&mut a),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(out).cast(),
        ) == 0
    }
}

fn default_output_uid() -> Option<Retained<NSString>> {
    unsafe {
        let mut dev: AudioObjectID = 0;
        if !get(kAudioObjectSystemObject as u32, kAudioHardwarePropertyDefaultOutputDevice, &mut dev) || dev == 0 {
            return None;
        }
        let mut uid: *mut NSString = std::ptr::null_mut();
        if !get(dev, kAudioDevicePropertyDeviceUID, &mut uid) {
            return None;
        }
        // the property hands back a +1 CFString, toll-free bridged to NSString
        Retained::from_raw(uid)
    }
}

fn key(k: &std::ffi::CStr) -> Retained<NSString> {
    NSString::from_str(k.to_str().unwrap_or_default())
}

fn dict(pairs: &[(&std::ffi::CStr, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<Retained<NSString>> = pairs.iter().map(|(k, _)| key(k)).collect();
    let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let values: Vec<&AnyObject> = pairs.iter().map(|(_, v)| *v).collect();
    NSDictionary::from_slices(&key_refs, &values)
}

unsafe extern "C-unwind" fn io_proc(
    _device: AudioObjectID,
    _now: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _input_time: NonNull<AudioTimeStamp>,
    _output: NonNull<AudioBufferList>,
    _output_time: NonNull<AudioTimeStamp>,
    client: *mut c_void,
) -> i32 {
    unsafe {
        let shared = &*(client as *const Shared);
        let list = input.as_ptr();
        let buffers = std::slice::from_raw_parts((*list).mBuffers.as_ptr(), (*list).mNumberBuffers as usize);
        // the tap's stream comes after any inputs the output device has; it is interleaved, so one buffer holds it
        let Some(b) = buffers.iter().rev().find(|b| b.mNumberChannels == shared.channels) else { return 0 };
        if b.mData.is_null() {
            return 0;
        }
        let ch = shared.channels.max(1) as usize;
        let samples = std::slice::from_raw_parts(b.mData as *const f32, b.mDataByteSize as usize / 4);
        // never wait on the audio thread: a buffer lost to a busy lock is a few ms of silence
        if let Ok(mut pending) = shared.pending.try_lock() {
            pending.extend(samples.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
        }
    }
    0
}

impl SystemTap {
    pub fn start() -> Result<SystemTap, String> {
        let mut me = SystemTap {
            tap: 0,
            agg: 0,
            proc_id: None,
            shared: Box::new(Shared { channels: 0, pending: Mutex::new(Vec::new()) }),
            rate: 0.0,
        };
        unsafe {
            let exclude: Retained<NSArray<NSNumber>> = NSArray::new();
            let desc = CATapDescription::initStereoGlobalTapButExcludeProcesses(CATapDescription::alloc(), &exclude);
            let tap_uuid = NSUUID::new();
            desc.setUUID(&tap_uuid);
            desc.setName(&NSString::from_str("zWork"));
            desc.setPrivate(true);
            desc.setMuteBehavior(CATapMuteBehavior::Unmuted);
            let err = AudioHardwareCreateProcessTap(Some(&desc), &mut me.tap);
            if err != 0 {
                me.tap = 0;
                return Err(format!("tap failed: {err}"));
            }
            let mut asbd: AudioStreamBasicDescription = std::mem::zeroed();
            if !get(me.tap, kAudioTapPropertyFormat, &mut asbd) {
                return Err("tap format failed".into());
            }
            // kAudioFormatFlagIsFloat; the tap has always been 32-bit float, refuse anything else rather than record noise
            if asbd.mFormatFlags & 1 == 0 || asbd.mBitsPerChannel != 32 || asbd.mChannelsPerFrame == 0 {
                return Err(format!("unexpected tap format: flags {} bits {}", asbd.mFormatFlags, asbd.mBitsPerChannel));
            }
            let out_uid = default_output_uid().ok_or("no output device")?;
            let yes = NSNumber::new_bool(true);
            let no = NSNumber::new_bool(false);
            let sub_device = dict(&[(kAudioSubDeviceUIDKey, &out_uid)]);
            let sub_tap = dict(&[(kAudioSubTapUIDKey, &tap_uuid.UUIDString()), (kAudioSubTapDriftCompensationKey, &yes)]);
            let agg_uid = NSUUID::new().UUIDString();
            let desc_dict = dict(&[
                (kAudioAggregateDeviceNameKey, &NSString::from_str("zWork")),
                (kAudioAggregateDeviceUIDKey, &agg_uid),
                (kAudioAggregateDeviceMainSubDeviceKey, &out_uid),
                (kAudioAggregateDeviceSubDeviceListKey, &NSArray::from_retained_slice(&[sub_device])),
                (kAudioAggregateDeviceIsPrivateKey, &yes),
                (kAudioAggregateDeviceIsStackedKey, &no),
                (kAudioAggregateDeviceTapAutoStartKey, &no),
                (kAudioAggregateDeviceTapListKey, &NSArray::from_retained_slice(&[sub_tap])),
            ]);
            let cf: &CFDictionary = &*(Retained::as_ptr(&desc_dict) as *const CFDictionary);
            let err = AudioHardwareCreateAggregateDevice(cf, NonNull::from(&mut me.agg));
            if err != 0 {
                me.agg = 0;
                return Err(format!("aggregate device failed: {err}"));
            }
            // buffers come at the device's rate, which can differ from what the tap says (a Bluetooth headset in hands-free mode)
            let mut nominal: f64 = 0.0;
            me.rate = if get(me.agg, kAudioDevicePropertyNominalSampleRate, &mut nominal) && nominal > 0.0 {
                nominal
            } else {
                asbd.mSampleRate
            };
            me.shared.channels = asbd.mChannelsPerFrame;
            let client = &*me.shared as *const Shared as *mut c_void;
            let err = AudioDeviceCreateIOProcID(me.agg, Some(io_proc), client, NonNull::from(&mut me.proc_id));
            if err != 0 {
                me.proc_id = None;
                return Err(format!("io proc failed: {err}"));
            }
            let err = AudioDeviceStart(me.agg, me.proc_id);
            if err != 0 {
                return Err(format!("start failed: {err}"));
            }
        }
        Ok(me)
    }

    /// Everything heard since the last call, mono at `self.rate`.
    pub fn take(&mut self) -> Vec<f32> {
        std::mem::take(&mut *self.shared.pending.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for SystemTap {
    fn drop(&mut self) {
        unsafe {
            if self.agg != 0 {
                if self.proc_id.is_some() {
                    AudioDeviceStop(self.agg, self.proc_id);
                    AudioDeviceDestroyIOProcID(self.agg, self.proc_id);
                }
                AudioHardwareDestroyAggregateDevice(self.agg);
            }
            if self.tap != 0 {
                AudioHardwareDestroyProcessTap(self.tap);
            }
        }
    }
}

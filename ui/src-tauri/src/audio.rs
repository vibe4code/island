// COM vtable methods keep their Windows names.
#![allow(non_snake_case)]

//! Audio: switch the default output device and mute/unmute the microphone.
//!
//! Muting uses the documented Core Audio endpoint volume. Windows has no
//! public API to change the default device; like EarTrumpet and SoundSwitch
//! we use the long-stable (undocumented) `IPolicyConfig` COM interface.

use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, ERole, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub default: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct AudioState {
    pub outputs: Vec<Device>,
    pub mic: Option<Mic>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Mic {
    pub name: String,
    pub muted: bool,
}

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Vtable order matters; only `SetDefaultEndpoint` is called.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, id: PCWSTR, fmt: *mut *mut core::ffi::c_void) -> HRESULT;
    fn GetDeviceFormat(
        &self,
        id: PCWSTR,
        default: i32,
        fmt: *mut *mut core::ffi::c_void,
    ) -> HRESULT;
    fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(
        &self,
        id: PCWSTR,
        a: *mut core::ffi::c_void,
        b: *mut core::ffi::c_void,
    ) -> HRESULT;
    fn GetProcessingPeriod(&self, id: PCWSTR, default: i32, a: *mut i64, b: *mut i64) -> HRESULT;
    fn SetProcessingPeriod(&self, id: PCWSTR, a: *mut i64) -> HRESULT;
    fn GetShareMode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    fn SetShareMode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    fn GetPropertyValue(
        &self,
        id: PCWSTR,
        key: *const core::ffi::c_void,
        v: *mut core::ffi::c_void,
    ) -> HRESULT;
    fn SetPropertyValue(
        &self,
        id: PCWSTR,
        key: *const core::ffi::c_void,
        v: *const core::ffi::c_void,
    ) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

fn com() {
    // SAFETY: joining the MTA is harmless if this thread already did.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    com();
    // SAFETY: standard COM activation.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|e| e.to_string())
}

fn id_of(d: &IMMDevice) -> Option<String> {
    // SAFETY: the returned string is CoTaskMem-allocated and freed here.
    unsafe {
        let p = d.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn name_of(d: &IMMDevice) -> String {
    // SAFETY: property store read; the string is freed after copying.
    unsafe {
        d.OpenPropertyStore(STGM_READ)
            .and_then(|ps| ps.GetValue(&PKEY_Device_FriendlyName))
            .and_then(|v| PropVariantToStringAlloc(&v))
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                s
            })
            .unwrap_or_else(|_| crate::i18n::tr("Unbekanntes Gerät", "Unknown device").into())
    }
}

fn mic_volume(e: &IMMDeviceEnumerator) -> Option<(IMMDevice, IAudioEndpointVolume)> {
    // SAFETY: COM calls on valid interfaces.
    unsafe {
        let d = e.GetDefaultAudioEndpoint(eCapture, eCommunications).ok()?;
        let v: IAudioEndpointVolume = d.Activate(CLSCTX_ALL, None).ok()?;
        Some((d, v))
    }
}

pub fn state() -> Result<AudioState, String> {
    let e = enumerator()?;
    // SAFETY: COM calls on valid interfaces.
    unsafe {
        let default = e
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|d| id_of(&d));
        let col = e
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .map_err(|e| e.to_string())?;
        let n = col.GetCount().map_err(|e| e.to_string())?;
        let mut outputs = Vec::new();
        for i in 0..n {
            if let Ok(d) = col.Item(i) {
                if let Some(id) = id_of(&d) {
                    outputs.push(Device {
                        default: default.as_deref() == Some(&id),
                        name: name_of(&d),
                        id,
                    });
                }
            }
        }
        let mic = mic_volume(&e).map(|(d, v)| Mic {
            name: name_of(&d),
            muted: v.GetMute().map(|b| b.as_bool()).unwrap_or(false),
        });
        Ok(AudioState { outputs, mic })
    }
}

pub fn set_output(id: &str) -> Result<(), String> {
    com();
    let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    // SAFETY: IPolicyConfig with a valid, NUL-terminated endpoint id.
    unsafe {
        let pc: IPolicyConfig =
            CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).map_err(|e| {
                crate::trf!(
                    "Audiogerät wechseln nicht möglich: {e}",
                    "Can't switch audio device: {e}"
                )
            })?;
        for role in [eConsole, eMultimedia, eCommunications] {
            pc.SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role)
                .ok()
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Toggle the default microphone; returns the new muted state.
pub fn toggle_mic() -> Result<bool, String> {
    let e = enumerator()?;
    let (_, v) = mic_volume(&e).ok_or(crate::i18n::tr(
        "Kein Mikrofon gefunden",
        "No microphone found",
    ))?;
    // SAFETY: COM calls on a valid endpoint volume.
    unsafe {
        let muted = v.GetMute().map_err(|e| e.to_string())?.as_bool();
        v.SetMute(!muted, std::ptr::null())
            .map_err(|e| e.to_string())?;
        Ok(!muted)
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("audio".into())
        .spawn(move || {
            let mut last: Option<AudioState> = None;
            loop {
                if let Ok(s) = state() {
                    if last.as_ref() != Some(&s) {
                        let _ = app.emit("audio://state", &s);
                        last = Some(s);
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .expect("spawn audio thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_outputs() {
        let s = state().expect("audio state");
        // A dev machine without any audio output is possible but unusual.
        if let Some(d) = s.outputs.iter().find(|d| d.default) {
            assert!(!d.name.is_empty());
        }
        assert!(s.outputs.iter().filter(|d| d.default).count() <= 1);
    }

    #[test]
    fn policy_config_available() {
        com();
        let pc: Result<IPolicyConfig, _> =
            unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL) };
        assert!(pc.is_ok(), "IPolicyConfig: {:?}", pc.err());
    }
}

//! Audio: Core Audio endpoint volume and output device switching.

use crate::fuzzy;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_bool, arg_i64, req_str, Args};
use serde_json::json;
use std::ffi::c_void;
use windows::core::{Interface, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

fn enumerator() -> Result<IMMDeviceEnumerator, ToolError> {
    unsafe { Ok(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?) }
}

fn default_device(en: &IMMDeviceEnumerator) -> Result<IMMDevice, ToolError> {
    unsafe {
        en.GetDefaultAudioEndpoint(eRender, eMultimedia)
            .map_err(|_| ToolError::not_found("no active audio output device"))
    }
}

fn endpoint_volume() -> Result<IAudioEndpointVolume, ToolError> {
    let en = enumerator()?;
    let dev = default_device(&en)?;
    unsafe { Ok(dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?) }
}

pub struct VolumeState {
    pub percent: i64,
    pub muted: bool,
}

pub fn read_volume(v: &IAudioEndpointVolume) -> Result<VolumeState, ToolError> {
    unsafe {
        let scalar = v.GetMasterVolumeLevelScalar()?;
        let muted = v.GetMute()?.as_bool();
        Ok(VolumeState {
            percent: (scalar * 100.0).round() as i64,
            muted,
        })
    }
}

fn device_name(dev: &IMMDevice) -> String {
    unsafe {
        let store: Result<IPropertyStore, _> = dev.OpenPropertyStore(STGM_READ);
        if let Ok(store) = store {
            if let Ok(pv) = store.GetValue(&PKEY_Device_FriendlyName) {
                return pv.to_string();
            }
        }
    }
    String::from("(unnamed device)")
}

fn device_id(dev: &IMMDevice) -> Result<String, ToolError> {
    unsafe {
        let id: PWSTR = dev.GetId()?;
        let s = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0 as *const c_void));
        Ok(s)
    }
}

pub fn get_volume(_a: &Args) -> ToolResult {
    let v = endpoint_volume()?;
    let s = read_volume(&v)?;
    Ok(Out::new(format!(
        "Volume is {}%{}.",
        s.percent,
        if s.muted { " (muted)" } else { "" }
    ))
    .with("percent", s.percent)
    .with("muted", s.muted))
}

pub fn set_volume(a: &Args) -> ToolResult {
    let percent = arg_i64(a, "percent").ok_or_else(|| ToolError::failed("percent is required"))?;
    let v = endpoint_volume()?;
    let before = read_volume(&v)?;
    unsafe {
        v.SetMasterVolumeLevelScalar(percent as f32 / 100.0, std::ptr::null())?;
        // raising the volume above zero from a muted state would stay silent
        if percent > 0 && before.muted {
            v.SetMute(false, std::ptr::null())?;
        }
    }
    let after = read_volume(&v)?;
    Ok(Out::new(format!("Volume set to {}%.", after.percent))
        .with("percent", after.percent)
        .with("previous_percent", before.percent)
        .with("muted", after.muted))
}

pub fn change_volume(a: &Args) -> ToolResult {
    let delta = arg_i64(a, "delta").ok_or_else(|| ToolError::failed("delta is required"))?;
    let v = endpoint_volume()?;
    let before = read_volume(&v)?;
    let target = (before.percent + delta).clamp(0, 100);
    unsafe {
        v.SetMasterVolumeLevelScalar(target as f32 / 100.0, std::ptr::null())?;
        if delta > 0 && before.muted {
            v.SetMute(false, std::ptr::null())?;
        }
    }
    let after = read_volume(&v)?;
    let verb = if delta >= 0 { "raised" } else { "lowered" };
    Ok(Out::new(format!(
        "Volume {} from {}% to {}%.",
        verb, before.percent, after.percent
    ))
    .with("percent", after.percent)
    .with("previous_percent", before.percent)
    .with("muted", after.muted))
}

pub fn mute(a: &Args) -> ToolResult {
    let muted = arg_bool(a, "muted").ok_or_else(|| ToolError::failed("muted is required"))?;
    let v = endpoint_volume()?;
    unsafe {
        v.SetMute(muted, std::ptr::null())?;
    }
    let s = read_volume(&v)?;
    Ok(Out::new(if s.muted { "Audio muted." } else { "Audio unmuted." })
        .with("percent", s.percent)
        .with("muted", s.muted))
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

pub fn list_outputs() -> Result<Vec<Endpoint>, ToolError> {
    let en = enumerator()?;
    unsafe {
        let default_id = en
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .ok()
            .and_then(|d| device_id(&d).ok());
        let col = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let n = col.GetCount()?;
        let mut out = Vec::new();
        for i in 0..n {
            let dev = col.Item(i)?;
            let id = device_id(&dev)?;
            out.push(Endpoint {
                is_default: Some(&id) == default_id.as_ref(),
                name: device_name(&dev),
                id,
            });
        }
        Ok(out)
    }
}

/// Pick the endpoint a spoken description refers to.
pub fn match_endpoint<'a>(query: &str, eps: &'a [Endpoint]) -> Result<&'a Endpoint, ToolError> {
    let q = fuzzy::normalize(query);
    let names: Vec<String> = eps.iter().map(|e| e.name.clone()).collect();
    let listing: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    // every spoken token appears in the device name ("bluetooth headphones")
    let qt: Vec<&str> = q.split(' ').filter(|t| !t.is_empty()).collect();
    let token_hits: Vec<usize> = eps
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            let n = fuzzy::normalize(&e.name);
            qt.iter().all(|t| n.contains(t))
        })
        .map(|(i, _)| i)
        .collect();
    if token_hits.len() == 1 {
        return Ok(&eps[token_hits[0]]);
    }
    if token_hits.len() > 1 {
        // prefer the one that is not already the default if the user asks to "switch"
        return Err(ToolError::ambiguous(format!(
            "'{}' matches several output devices",
            query
        ))
        .with("candidates", json!(token_hits.iter().map(|i| &eps[*i].name).collect::<Vec<_>>())));
    }
    match fuzzy::pick(&q, &listing) {
        fuzzy::Pick::One { index, .. } => Ok(&eps[index]),
        fuzzy::Pick::Ambiguous(v) => Err(ToolError::ambiguous(format!(
            "'{}' matches several output devices",
            query
        ))
        .with("candidates", json!(v.iter().map(|(i, _)| &eps[*i].name).collect::<Vec<_>>()))),
        fuzzy::Pick::None => Err(ToolError::not_found(format!(
            "no output device matches '{}'",
            query
        ))
        .with("candidates", json!(names))),
    }
}

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
/// IUnknown (3) + GetMixFormat .. SetPropertyValue (10 methods) puts
/// SetDefaultEndpoint at vtable slot 13 (Windows 10 and 11 IPolicyConfig).
const SET_DEFAULT_ENDPOINT_SLOT: usize = 13;

fn set_default_endpoint(id: &str) -> Result<(), ToolError> {
    unsafe {
        let unk: windows::core::IUnknown = CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
            .map_err(|e| ToolError::failed(format!("IPolicyConfig unavailable: {}", e.message())))?;
        let mut raw: *mut c_void = std::ptr::null_mut();
        unk.query(&IID_IPOLICY_CONFIG, &mut raw)
            .ok()
            .map_err(|e| ToolError::failed(format!("IPolicyConfig query failed: {}", e.message())))?;
        // take ownership so the reference is released on drop
        let owner = windows::core::IUnknown::from_raw(raw);
        let vtbl = *(raw as *const *const usize);
        type SetDefault = unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT;
        let f: SetDefault = std::mem::transmute(*vtbl.add(SET_DEFAULT_ENDPOINT_SLOT));
        let wide = crate::util::to_wide(id);
        for role in [eConsole, eMultimedia, eCommunications] {
            f(raw, PCWSTR(wide.as_ptr()), role.0).ok().map_err(ToolError::from)?;
        }
        drop(owner);
        Ok(())
    }
}

pub fn set_output_device(a: &Args) -> ToolResult {
    let query = req_str(a, "device")?;
    let eps = list_outputs()?;
    if eps.is_empty() {
        return Err(ToolError::not_found("no active audio output devices"));
    }
    let target = match_endpoint(query, &eps)?;
    let previous = eps.iter().find(|e| e.is_default).map(|e| e.name.clone());
    if target.is_default {
        return Ok(Out::new(format!("{} is already the output device.", target.name))
            .with("device", target.name.clone())
            .with("changed", false));
    }
    set_default_endpoint(&target.id)?;
    Ok(Out::new(format!("Output switched to {}.", target.name))
        .with("device", target.name.clone())
        .with("previous_device", previous)
        .with("changed", true))
}

pub fn devices(a: &Args) -> ToolResult {
    let _ = a;
    let eps = list_outputs()?;
    Ok(Out::new(format!("{} output devices.", eps.len())).with(
        "devices",
        json!(eps
            .iter()
            .map(|e| json!({"name": e.name, "default": e.is_default}))
            .collect::<Vec<_>>()),
    ))
}

//! Display: brightness (WMI for the built-in panel, DDC/CI for external
//! monitors), dark mode (registry plus broadcast) and Night light (registry).

use super::sys;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_bool, arg_i64, Args};
use crate::util::to_wide;
use windows::core::{BOOL, BSTR, PCWSTR};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::Devices::Display::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Wmi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------- brightness

struct Wmi {
    svc: IWbemServices,
}

impl Wmi {
    fn connect(namespace: &str) -> Result<Wmi, ToolError> {
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let svc = locator.ConnectServer(
                &BSTR::from(namespace),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )?;
            CoSetProxyBlanket(
                &svc,
                10, // RPC_C_AUTHN_WINNT
                0,  // RPC_C_AUTHZ_NONE
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            Ok(Wmi { svc })
        }
    }

    fn query(&self, wql: &str) -> Result<Vec<IWbemClassObject>, ToolError> {
        unsafe {
            let en = self.svc.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(wql),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            let mut out = Vec::new();
            loop {
                let mut objs: [Option<IWbemClassObject>; 1] = [None];
                let mut returned = 0u32;
                let hr = en.Next(5000, &mut objs, &mut returned);
                if hr.is_err() || returned == 0 {
                    break;
                }
                if let Some(o) = objs[0].take() {
                    out.push(o);
                }
            }
            Ok(out)
        }
    }
}

fn wmi_u32(obj: &IWbemClassObject, name: &str) -> Option<u32> {
    unsafe {
        let n = to_wide(name);
        let mut v = VARIANT::default();
        obj.Get(PCWSTR(n.as_ptr()), 0, &mut v, None, None).ok()?;
        // WMI hands back uint8/uint16/sint32/uint32 depending on the property
        let raw = &v.Anonymous.Anonymous;
        let n = match raw.vt.0 {
            17 => Some(raw.Anonymous.bVal as u32),           // VT_UI1
            18 => Some(raw.Anonymous.uiVal as u32),          // VT_UI2
            19 => Some(raw.Anonymous.ulVal),                 // VT_UI4
            3 | 22 => Some(raw.Anonymous.lVal as u32),       // VT_I4, VT_INT
            2 => Some(raw.Anonymous.iVal as u32),            // VT_I2
            _ => None,
        };
        n.or_else(|| BSTR::try_from(&v).ok().and_then(|b| b.to_string().trim().parse::<u32>().ok()))
    }
}

fn wmi_string(obj: &IWbemClassObject, name: &str) -> Option<String> {
    unsafe {
        let n = to_wide(name);
        let mut v = VARIANT::default();
        obj.Get(PCWSTR(n.as_ptr()), 0, &mut v, None, None).ok()?;
        BSTR::try_from(&v).ok().map(|b| b.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrightnessBackend {
    Wmi,
    Ddc,
}

fn wmi_brightness() -> Option<i64> {
    let w = Wmi::connect("ROOT\\WMI").ok()?;
    let objs = w.query("SELECT * FROM WmiMonitorBrightness WHERE Active=TRUE").ok()?;
    objs.first().and_then(|o| wmi_u32(o, "CurrentBrightness")).map(|b| b as i64)
}

fn wmi_set_brightness(percent: i64) -> Result<(), ToolError> {
    unsafe {
        let w = Wmi::connect("ROOT\\WMI")?;
        let methods = w.query("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE")?;
        if methods.is_empty() {
            return Err(ToolError::unsupported("no built-in display with brightness control"));
        }
        let mut class: Option<IWbemClassObject> = None;
        w.svc.GetObject(
            &BSTR::from("WmiMonitorBrightnessMethods"),
            WBEM_FLAG_RETURN_WBEM_COMPLETE,
            None,
            Some(&mut class),
            None,
        )?;
        let class = class.ok_or_else(|| ToolError::failed("WMI class unavailable"))?;
        let name = to_wide("WmiSetBrightness");
        let mut in_sig: Option<IWbemClassObject> = None;
        class.GetMethod(PCWSTR(name.as_ptr()), 0, &mut in_sig, std::ptr::null_mut())?;
        let in_sig = in_sig.ok_or_else(|| ToolError::failed("WMI method signature missing"))?;
        let inst = in_sig.SpawnInstance(0)?;
        let t = to_wide("Timeout");
        let b = to_wide("Brightness");
        // WMI wants VT_I4 for uint32 method parameters and VT_UI1 for uint8
        inst.Put(PCWSTR(t.as_ptr()), 0, &VARIANT::from(1i32), 0)?;
        inst.Put(PCWSTR(b.as_ptr()), 0, &VARIANT::from(percent as u8), 0)?;
        for m in &methods {
            let path = wmi_string(m, "__PATH").ok_or_else(|| ToolError::failed("WMI instance path missing"))?;
            w.svc.ExecMethod(
                &BSTR::from(path),
                &BSTR::from("WmiSetBrightness"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &inst,
                None,
                None,
            )?;
        }
        Ok(())
    }
}

struct PhysMon {
    handle: isize,
}

fn physical_monitors() -> Vec<PhysMon> {
    unsafe extern "system" fn cb(h: HMONITOR, _dc: HDC, _r: *mut RECT, data: LPARAM) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<PhysMon>);
        let mut n = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n).is_ok() && n > 0 {
            let mut arr = vec![PHYSICAL_MONITOR::default(); n as usize];
            if GetPhysicalMonitorsFromHMONITOR(h, &mut arr).is_ok() {
                for p in arr {
                    list.push(PhysMon { handle: p.hPhysicalMonitor.0 as isize });
                }
            }
        }
        BOOL(1)
    }
    let mut list: Vec<PhysMon> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

fn ddc_get() -> Option<i64> {
    let mons = physical_monitors();
    for m in &mons {
        let (mut min, mut cur, mut max) = (0u32, 0u32, 0u32);
        let h = windows::Win32::Foundation::HANDLE(m.handle as *mut _);
        unsafe {
            if GetMonitorBrightness(h, &mut min, &mut cur, &mut max) != 0 && max > min {
                return Some((((cur - min) as f64 / (max - min) as f64) * 100.0).round() as i64);
            }
        }
    }
    None
}

fn ddc_set(percent: i64) -> Result<usize, ToolError> {
    let mons = physical_monitors();
    let mut done = 0;
    for m in &mons {
        let (mut min, mut cur, mut max) = (0u32, 0u32, 0u32);
        let h = windows::Win32::Foundation::HANDLE(m.handle as *mut _);
        unsafe {
            if GetMonitorBrightness(h, &mut min, &mut cur, &mut max) != 0 && max > min {
                let v = min + ((max - min) as f64 * percent as f64 / 100.0).round() as u32;
                if SetMonitorBrightness(h, v) != 0 {
                    done += 1;
                }
            }
        }
    }
    for m in mons {
        unsafe {
            let _ = DestroyPhysicalMonitor(windows::Win32::Foundation::HANDLE(m.handle as *mut _));
        }
    }
    if done == 0 {
        Err(ToolError::unsupported(
            "no display accepts brightness control (built-in panel without WMI, external monitor without DDC/CI)",
        ))
    } else {
        Ok(done)
    }
}

pub fn current_brightness() -> Result<(i64, BrightnessBackend), ToolError> {
    if let Some(b) = wmi_brightness() {
        return Ok((b, BrightnessBackend::Wmi));
    }
    if let Some(b) = ddc_get() {
        return Ok((b, BrightnessBackend::Ddc));
    }
    Err(ToolError::unsupported(
        "this display does not report brightness (no WMI panel, no DDC/CI monitor)",
    ))
}

fn apply_brightness(percent: i64, backend: BrightnessBackend) -> Result<(), ToolError> {
    match backend {
        BrightnessBackend::Wmi => wmi_set_brightness(percent),
        BrightnessBackend::Ddc => ddc_set(percent).map(|_| ()),
    }
}

pub fn get_brightness(_a: &Args) -> ToolResult {
    let (percent, backend) = current_brightness()?;
    Ok(Out::new(format!("Brightness is {percent}%."))
        .with("brightness", percent)
        .with("percent", percent)
        .with("backend", if backend == BrightnessBackend::Wmi { "wmi" } else { "ddc" }))
}

pub fn set_brightness(a: &Args) -> ToolResult {
    let percent = arg_i64(a, "percent").ok_or_else(|| ToolError::failed("percent is required"))?;
    let (before, backend) = current_brightness()?;
    apply_brightness(percent, backend)?;
    // the panel applies the level asynchronously; re-read briefly
    let mut after = before;
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        if let Ok((b, _)) = current_brightness() {
            after = b;
            if (b - percent).abs() <= 1 {
                break;
            }
        }
    }
    Ok(Out::new(format!("Brightness set to {}%.", after))
        .with("percent", after)
        .with("previous_percent", before)
        .with("backend", if backend == BrightnessBackend::Wmi { "wmi" } else { "ddc" }))
}

pub fn change_brightness(a: &Args) -> ToolResult {
    let delta = arg_i64(a, "delta").ok_or_else(|| ToolError::failed("delta is required"))?;
    let (before, backend) = current_brightness()?;
    let target = (before + delta).clamp(0, 100);
    apply_brightness(target, backend)?;
    let mut after = before;
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        if let Ok((b, _)) = current_brightness() {
            after = b;
            if (b - target).abs() <= 1 {
                break;
            }
        }
    }
    let verb = if delta >= 0 { "raised" } else { "lowered" };
    Ok(Out::new(format!("Brightness {} from {}% to {}%.", verb, before, after))
        .with("percent", after)
        .with("previous_percent", before)
        .with("backend", if backend == BrightnessBackend::Wmi { "wmi" } else { "ddc" }))
}

// ----------------------------------------------------------------- dark mode

const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

pub fn dark_mode_state() -> (Option<bool>, Option<bool>) {
    let apps = sys::reg_get_dword(HKEY_CURRENT_USER, PERSONALIZE, "AppsUseLightTheme").map(|v| v == 0);
    let system = sys::reg_get_dword(HKEY_CURRENT_USER, PERSONALIZE, "SystemUsesLightTheme").map(|v| v == 0);
    (apps, system)
}

pub fn broadcast_setting_change(area: &str) {
    unsafe {
        let w = to_wide(area);
        let mut result = 0usize;
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            3000,
            Some(&mut result),
        );
    }
}

pub fn get_dark_mode(_a: &Args) -> ToolResult {
    let (apps, system) = dark_mode_state();
    let on = apps
        .or(system)
        .ok_or_else(|| ToolError::unsupported("the theme setting is not readable on this PC"))?;
    Ok(Out::new(if on { "Dark mode is on." } else { "Dark mode is off." })
        .with("dark_mode", on)
        .with("enabled", on)
        .with("apps_dark", apps.map(serde_json::Value::from).unwrap_or(serde_json::Value::Null))
        .with("system_dark", system.map(serde_json::Value::from).unwrap_or(serde_json::Value::Null)))
}

pub fn set_dark_mode(a: &Args) -> ToolResult {
    let enabled = arg_bool(a, "enabled").ok_or_else(|| ToolError::failed("enabled is required"))?;
    let (apps_before, sys_before) = dark_mode_state();
    let light: u32 = if enabled { 0 } else { 1 };
    sys::reg_set_dword(HKEY_CURRENT_USER, PERSONALIZE, "AppsUseLightTheme", light)?;
    sys::reg_set_dword(HKEY_CURRENT_USER, PERSONALIZE, "SystemUsesLightTheme", light)?;
    broadcast_setting_change("ImmersiveColorSet");
    let (apps_after, sys_after) = dark_mode_state();
    let changed = apps_before != apps_after || sys_before != sys_after;
    Ok(Out::new(if enabled { "Dark mode is on." } else { "Dark mode is off." })
        .with("enabled", apps_after.unwrap_or(enabled))
        .with("changed", changed))
}

// --------------------------------------------------------------- night light

const NIGHT_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate";

/// Night light state blob: header `43 42 01 00 0A 02 01 00 2A 06 <8 byte
/// timestamp> 2A 2B 0E 1D 43 42 01 00`. When on, bytes `10 00` are inserted
/// at offset 23 and byte 18 changes from 0x13 to 0x15.
pub fn night_light_is_on(blob: &[u8]) -> Option<bool> {
    if blob.len() < 24 || blob[0] != 0x43 || blob[1] != 0x42 {
        return None;
    }
    match blob[18] {
        0x15 => Some(true),
        0x13 => Some(false),
        _ => None,
    }
}

pub fn night_light_with_state(blob: &[u8], enabled: bool) -> Option<Vec<u8>> {
    let cur = night_light_is_on(blob)?;
    if cur == enabled {
        return Some(blob.to_vec());
    }
    let mut v = blob.to_vec();
    if enabled {
        // turn on: flag byte 0x13 -> 0x15 and insert the two byte marker
        v[18] = 0x15;
        if v.len() >= 25 {
            v.splice(23..23, [0x10u8, 0x00]);
        }
    } else {
        v[18] = 0x13;
        if v.len() >= 25 && v[23] == 0x10 && v[24] == 0x00 {
            v.drain(23..25);
        }
    }
    Some(v)
}

pub fn set_night_light(a: &Args) -> ToolResult {
    let enabled = arg_bool(a, "enabled").ok_or_else(|| ToolError::failed("enabled is required"))?;
    let blob = sys::reg_get_binary(HKEY_CURRENT_USER, NIGHT_KEY, "Data")
        .ok_or_else(|| ToolError::unsupported("Night light has never been configured on this account; open Settings > Display > Night light once"))?;
    let cur = night_light_is_on(&blob)
        .ok_or_else(|| ToolError::unsupported("unrecognized Night light state format on this Windows build"))?;
    if cur == enabled {
        return Ok(Out::new(if enabled { "Night light is already on." } else { "Night light is already off." })
            .with("enabled", enabled)
            .with("changed", false));
    }
    let new_blob = night_light_with_state(&blob, enabled)
        .ok_or_else(|| ToolError::failed("cannot build Night light state"))?;
    sys::reg_set_binary(HKEY_CURRENT_USER, NIGHT_KEY, "Data", &new_blob)?;
    // the shell applies the change asynchronously; confirm it took
    let mut applied = false;
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        if let Some(b) = sys::reg_get_binary(HKEY_CURRENT_USER, NIGHT_KEY, "Data") {
            if night_light_is_on(&b) == Some(enabled) {
                applied = true;
                break;
            }
        }
    }
    Ok(Out::new(if enabled { "Night light is on." } else { "Night light is off." })
        .with("enabled", enabled)
        .with("changed", true)
        .with("verified", applied))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn off_blob() -> Vec<u8> {
        let mut v = vec![0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06];
        v.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]); // timestamp
        v.extend_from_slice(&[0x13]); // index 18 flag
        v.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // index 19..22
        v.extend_from_slice(&[0xCA, 0x14, 0x0E, 0x15, 0x00, 0xCA, 0x1E, 0x0E, 0x00, 0x00]);
        v
    }

    #[test]
    fn night_light_toggle_round_trip() {
        let off = off_blob();
        assert_eq!(night_light_is_on(&off), Some(false));
        let on = night_light_with_state(&off, true).unwrap();
        assert_eq!(night_light_is_on(&on), Some(true));
        assert_eq!(on.len(), off.len() + 2);
        let back = night_light_with_state(&on, false).unwrap();
        assert_eq!(back, off);
    }

    #[test]
    fn night_light_rejects_garbage() {
        assert_eq!(night_light_is_on(&[1, 2, 3]), None);
        assert!(night_light_with_state(&[0u8; 30], true).is_none());
    }
}

//! system_toggle: Wi-Fi, Bluetooth and airplane mode through
//! Windows.Devices.Radios; Do Not Disturb through the notification settings.

use super::sys;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_bool, arg_str, req_str, Args};
use serde_json::json;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

fn kind_name(k: RadioKind) -> &'static str {
    match k {
        RadioKind::WiFi => "wifi",
        RadioKind::Bluetooth => "bluetooth",
        RadioKind::MobileBroadband => "cellular",
        RadioKind::FM => "fm",
        _ => "other",
    }
}

fn state_name(s: RadioState) -> &'static str {
    match s {
        RadioState::On => "on",
        RadioState::Off => "off",
        RadioState::Disabled => "disabled",
        _ => "unknown",
    }
}

pub struct RadioInfo {
    pub radio: Radio,
    pub kind: &'static str,
    pub name: String,
    pub on: bool,
    pub state: &'static str,
}

pub fn list_radios() -> Result<Vec<RadioInfo>, ToolError> {
    let access = Radio::RequestAccessAsync()
        .map_err(ToolError::from)?
        .join()
        .map_err(ToolError::from)?;
    if access != RadioAccessStatus::Allowed {
        return Err(ToolError::denied(
            "Windows denied radio control; allow it in Settings > Privacy & security > Radios",
        ));
    }
    let radios = Radio::GetRadiosAsync().map_err(ToolError::from)?.join().map_err(ToolError::from)?;
    let mut out = Vec::new();
    for r in radios {
        let state = r.State().map_err(ToolError::from)?;
        out.push(RadioInfo {
            kind: kind_name(r.Kind().map_err(ToolError::from)?),
            name: r.Name().map(|n| n.to_string()).unwrap_or_default(),
            on: state == RadioState::On,
            state: state_name(state),
            radio: r,
        });
    }
    Ok(out)
}

fn set_radio(r: &RadioInfo, on: bool) -> Result<(), ToolError> {
    let st = if on { RadioState::On } else { RadioState::Off };
    let res = r
        .radio
        .SetStateAsync(st)
        .map_err(ToolError::from)?
        .join()
        .map_err(ToolError::from)?;
    match res {
        RadioAccessStatus::Allowed => Ok(()),
        RadioAccessStatus::DeniedByUser | RadioAccessStatus::DeniedBySystem => Err(ToolError::denied(
            format!("Windows refused to switch the {} radio", r.kind),
        )),
        _ => Err(ToolError::failed(format!("cannot switch the {} radio", r.kind))),
    }
}

fn toggle_kind(kind: &'static str, enabled: bool) -> ToolResult {
    let radios = list_radios()?;
    let targets: Vec<&RadioInfo> = radios.iter().filter(|r| r.kind == kind).collect();
    if targets.is_empty() {
        return Err(ToolError::not_found(format!("this PC has no {kind} radio")));
    }
    if targets.iter().any(|r| r.state == "disabled") {
        return Err(ToolError::unsupported(format!(
            "the {kind} adapter is disabled in Device Manager or firmware"
        )));
    }
    let was_on = targets.iter().any(|r| r.on);
    let mut changed = false;
    for r in &targets {
        if r.on != enabled {
            set_radio(r, enabled)?;
            changed = true;
        }
    }
    let label = if kind == "wifi" { "Wi-Fi" } else { "Bluetooth" };
    Ok(Out::new(if changed {
        format!("{label} turned {}.", if enabled { "on" } else { "off" })
    } else {
        format!("{label} was already {}.", if enabled { "on" } else { "off" })
    })
    .with("feature", kind)
    .with("enabled", enabled)
    .with("previous_enabled", was_on)
    .with("changed", changed))
}

fn airplane_state_path() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("nightfoll").join("airplane_prev.json")
}

/// Airplane mode on Windows desktops is "all radios off". The previous
/// per-radio states are saved so that turning it off restores exactly them.
fn toggle_airplane(enabled: bool) -> ToolResult {
    let radios = list_radios()?;
    let path = airplane_state_path();
    if enabled {
        let prev: Vec<serde_json::Value> = radios
            .iter()
            .map(|r| json!({"kind": r.kind, "name": r.name, "on": r.on}))
            .collect();
        if radios.iter().any(|r| r.on) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, json!(prev).to_string());
        }
        let mut changed = 0;
        for r in radios.iter().filter(|r| r.state != "disabled") {
            if r.on {
                set_radio(r, false)?;
                changed += 1;
            }
        }
        Ok(Out::new("Airplane mode is on: all radios are off.")
            .with("feature", "airplane_mode")
            .with("enabled", true)
            .with("radios_changed", changed))
    } else {
        let saved: Vec<serde_json::Value> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut changed = 0;
        for r in radios.iter().filter(|r| r.state != "disabled") {
            let want = if saved.is_empty() {
                // nothing saved: bring back Wi-Fi and Bluetooth
                r.kind == "wifi" || r.kind == "bluetooth"
            } else {
                saved
                    .iter()
                    .find(|s| s["kind"] == r.kind && s["name"] == r.name)
                    .and_then(|s| s["on"].as_bool())
                    .unwrap_or(r.kind == "wifi" || r.kind == "bluetooth")
            };
            if want && !r.on {
                set_radio(r, true)?;
                changed += 1;
            }
        }
        let _ = std::fs::remove_file(&path);
        Ok(Out::new("Airplane mode is off: radios restored.")
            .with("feature", "airplane_mode")
            .with("enabled", false)
            .with("radios_changed", changed))
    }
}

// ---------------------------------------------------------- do not disturb

const NOTIF: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings";
const TOASTS: &str = "NOC_GLOBAL_SETTINGS_TOASTS_ENABLED";

/// Do Not Disturb on Windows 11 22H2 and later is the notification banner
/// switch: when `NOC_GLOBAL_SETTINGS_TOASTS_ENABLED` is 0 banners and sounds
/// are suppressed and the bell shows the DND state.
pub fn dnd_is_on() -> bool {
    sys::reg_get_dword(HKEY_CURRENT_USER, NOTIF, TOASTS) == Some(0)
}

fn toggle_dnd(enabled: bool) -> ToolResult {
    let was = dnd_is_on();
    if was == enabled {
        return Ok(Out::new(format!(
            "Do Not Disturb was already {}.",
            if enabled { "on" } else { "off" }
        ))
        .with("feature", "do_not_disturb")
        .with("enabled", enabled)
        .with("changed", false));
    }
    sys::reg_set_dword(HKEY_CURRENT_USER, NOTIF, TOASTS, if enabled { 0 } else { 1 })?;
    super::display::broadcast_setting_change("WindowsNotifications");
    Ok(Out::new(format!("Do Not Disturb turned {}.", if enabled { "on" } else { "off" }))
        .with("feature", "do_not_disturb")
        .with("enabled", enabled)
        .with("changed", true))
}

fn kind_on(radios: &[RadioInfo], kind: &str) -> Option<bool> {
    let of_kind: Vec<&RadioInfo> = radios.iter().filter(|r| r.kind == kind).collect();
    if of_kind.is_empty() {
        None
    } else {
        Some(of_kind.iter().any(|r| r.on))
    }
}

/// Read-only state of one feature; None when it cannot be read here.
fn feature_state(feature: &str, radios: &Result<Vec<RadioInfo>, ToolError>) -> Option<bool> {
    match feature {
        "wifi" | "bluetooth" => radios.as_ref().ok().and_then(|r| kind_on(r, feature)),
        "airplane_mode" => {
            let on: Vec<bool> = radios
                .as_ref()
                .map(|rs| rs.iter().filter(|r| r.kind == "wifi" || r.kind == "bluetooth").map(|r| r.on).collect())
                .unwrap_or_default();
            crate::toggles::airplane_from(&on, airplane_state_path().exists())
        }
        "do_not_disturb" => Some(dnd_is_on()),
        _ => None,
    }
}

pub fn system_get_toggle(a: &Args) -> ToolResult {
    let radios = list_radios();
    let label = |f: &str| f.replace('_', " ");
    if let Some(feature) = arg_str(a, "feature") {
        let on = feature_state(feature, &radios).ok_or_else(|| match &radios {
            Err(e) if feature == "wifi" || feature == "bluetooth" => e.clone(),
            _ => ToolError::unsupported(format!("the state of {} cannot be read on this PC", label(feature))),
        })?;
        let mut one = serde_json::Map::new();
        one.insert(feature.to_string(), serde_json::Value::Bool(on));
        let mut cap = label(feature);
        cap[..1].make_ascii_uppercase();
        return Ok(Out::new(format!("{cap} is {}.", if on { "on" } else { "off" }))
            .with("feature", feature)
            .with("enabled", on)
            .with("toggles", serde_json::Value::Object(one)));
    }
    let mut toggles = serde_json::Map::new();
    let mut parts = Vec::new();
    for f in ["wifi", "bluetooth", "do_not_disturb", "airplane_mode"] {
        let st = feature_state(f, &radios);
        toggles.insert(f.into(), st.map(serde_json::Value::from).unwrap_or(serde_json::Value::Null));
        let word = match st {
            Some(true) => "on",
            Some(false) => "off",
            None => "unknown",
        };
        parts.push(format!("{} {word}", label(f)));
    }
    let mut summary = parts.join(", ");
    summary[..1].make_ascii_uppercase();
    Ok(Out::new(format!("{summary}.")).with("toggles", serde_json::Value::Object(toggles)))
}

pub fn system_toggle(a: &Args) -> ToolResult {
    let feature = req_str(a, "feature")?;
    let enabled = arg_bool(a, "enabled").ok_or_else(|| ToolError::failed("enabled is required"))?;
    match feature {
        "wifi" => toggle_kind("wifi", enabled),
        "bluetooth" => toggle_kind("bluetooth", enabled),
        "airplane_mode" => toggle_airplane(enabled),
        "do_not_disturb" => toggle_dnd(enabled),
        other => Err(ToolError::unsupported(format!("unknown feature {other}"))),
    }
}

//! `ui_key` chords to Android key codes (`android.view.KeyEvent`).

use crate::result::ToolError;

pub const KEYCODE_BACK: u32 = 4;
pub const KEYCODE_HOME: u32 = 3;
pub const KEYCODE_APP_SWITCH: u32 = 187;
pub const KEYCODE_ENTER: u32 = 66;
pub const KEYCODE_VOLUME_UP: u32 = 24;
pub const KEYCODE_VOLUME_DOWN: u32 = 25;
pub const KEYCODE_MEDIA_PLAY_PAUSE: u32 = 85;
pub const KEYCODE_MEDIA_NEXT: u32 = 87;
pub const KEYCODE_MEDIA_PREVIOUS: u32 = 88;
const KEYCODE_SHIFT_LEFT: u32 = 59;
const KEYCODE_ALT_LEFT: u32 = 57;
const KEYCODE_CTRL_LEFT: u32 = 113;
const KEYCODE_META_LEFT: u32 = 117;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: Vec<u32>,
    pub key: u32,
    /// The chord types a character (letter, digit, punctuation, space; at most Shift held).
    pub types_character: bool,
}

fn named_key(k: &str) -> Option<u32> {
    Some(match k {
        "back" => KEYCODE_BACK,
        "home" => KEYCODE_HOME,
        "recents" | "app_switch" | "overview" => KEYCODE_APP_SWITCH,
        "menu" => 82,
        "enter" | "return" => KEYCODE_ENTER,
        "tab" => 61,
        "escape" | "esc" => 111,
        "backspace" => 67,
        "delete" | "del" => 112,
        "space" => 62,
        "up" => 19,
        "down" => 20,
        "left" => 21,
        "right" => 22,
        "pageup" => 92,
        "pagedown" => 93,
        "volume_up" | "volumeup" => KEYCODE_VOLUME_UP,
        "volume_down" | "volumedown" => KEYCODE_VOLUME_DOWN,
        "mute" => 164,
        "play_pause" | "playpause" | "play" | "pause" => KEYCODE_MEDIA_PLAY_PAUSE,
        "next" => KEYCODE_MEDIA_NEXT,
        "previous" | "prev" => KEYCODE_MEDIA_PREVIOUS,
        "search" => 84,
        "comma" | "," => 55,
        "period" | "." => 56,
        "-" => 69,
        "=" => 70,
        "[" => 71,
        "]" => 72,
        "\\" => 73,
        ";" => 74,
        "'" => 75,
        "/" => 76,
        "`" => 68,
        _ => return None,
    })
}

fn modifier(m: &str) -> Option<u32> {
    Some(match m {
        "shift" => KEYCODE_SHIFT_LEFT,
        "alt" | "option" | "opt" => KEYCODE_ALT_LEFT,
        // the same mapping as Windows: cmd is Control (hardware keyboards on Android use Ctrl)
        "ctrl" | "control" | "cmd" | "command" => KEYCODE_CTRL_LEFT,
        "win" | "super" | "meta" => KEYCODE_META_LEFT,
        _ => return None,
    })
}

pub fn parse_chord(s: &str) -> Result<Chord, ToolError> {
    let norm = s.trim().to_ascii_lowercase().replace(' ', "");
    if norm.is_empty() {
        return Err(ToolError::failed("chord must not be empty"));
    }
    if matches!(norm.as_str(), "power" | "sleep" | "wakeup" | "lock") {
        return Err(ToolError::unsupported(
            "the power key is not sent through ui_key (it would lock the phone and end the session); use system_lock",
        ));
    }
    // a lone "+" or ",": the key itself
    let parts: Vec<&str> = if norm == "+" {
        vec!["+"]
    } else {
        norm.split('+').collect()
    };
    let (key_part, mod_parts) = parts
        .split_last()
        .ok_or_else(|| ToolError::failed("empty chord"))?;
    let mut mods = Vec::new();
    for m in mod_parts {
        mods.push(
            modifier(m).ok_or_else(|| {
                ToolError::failed(format!("unknown modifier '{m}' in chord '{s}'"))
            })?,
        );
    }
    let key = if let Some(k) = named_key(key_part) {
        k
    } else if key_part.len() == 1 {
        let c = key_part.as_bytes()[0];
        match c {
            b'a'..=b'z' => 29 + (c - b'a') as u32,
            b'0'..=b'9' => 7 + (c - b'0') as u32,
            _ => {
                return Err(ToolError::failed(format!(
                    "unknown key '{key_part}' in chord '{s}'"
                )))
            }
        }
    } else if let Some(n) = key_part
        .strip_prefix('f')
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| (1..=12).contains(n))
    {
        131 + n - 1
    } else {
        return Err(ToolError::failed(format!(
            "unknown key '{key_part}' in chord '{s}'"
        )));
    };
    let character = mods.iter().all(|m| *m == KEYCODE_SHIFT_LEFT)
        && (key_part.len() == 1 || matches!(*key_part, "space" | "comma" | "period"));
    Ok(Chord {
        mods,
        key,
        types_character: character,
    })
}

/// The device shell command for a chord. `hold_ms` of 400 or more sends a long press of a single key.
pub fn chord_command(c: &Chord, hold_ms: Option<i64>) -> Result<String, ToolError> {
    let long = hold_ms.unwrap_or(0) >= 400;
    if c.mods.is_empty() {
        Ok(if long {
            format!("input keyevent --longpress {}", c.key)
        } else {
            format!("input keyevent {}", c.key)
        })
    } else if long {
        Err(ToolError::unsupported(
            "holding a chord with modifiers is not supported on Android",
        ))
    } else {
        let mods: Vec<String> = c.mods.iter().map(|m| m.to_string()).collect();
        Ok(format!("input keycombination {} {}", mods.join(" "), c.key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_letters_digits_and_function_keys() {
        assert_eq!(parse_chord("back").unwrap().key, 4);
        assert_eq!(parse_chord("A").unwrap().key, 29);
        assert_eq!(parse_chord("z").unwrap().key, 54);
        assert_eq!(parse_chord("0").unwrap().key, 7);
        assert_eq!(parse_chord("f1").unwrap().key, 131);
        assert_eq!(parse_chord("Enter").unwrap().key, 66);
        assert_eq!(parse_chord("ctrl+shift+t").unwrap().mods, vec![113, 59]);
        assert_eq!(parse_chord("cmd+a").unwrap().mods, vec![113]);
    }

    #[test]
    fn rejects_unknown_and_power() {
        assert!(parse_chord("hyper+a").is_err());
        assert!(parse_chord("blorp").is_err());
        assert!(parse_chord("").is_err());
        assert_eq!(parse_chord("power").unwrap_err().code, "unsupported");
    }

    #[test]
    fn commands() {
        assert_eq!(
            chord_command(&parse_chord("home").unwrap(), None).unwrap(),
            "input keyevent 3"
        );
        assert_eq!(
            chord_command(&parse_chord("ctrl+a").unwrap(), None).unwrap(),
            "input keycombination 113 29"
        );
        assert_eq!(
            chord_command(&parse_chord("volume_up").unwrap(), Some(800)).unwrap(),
            "input keyevent --longpress 24"
        );
        assert!(chord_command(&parse_chord("ctrl+a").unwrap(), Some(800)).is_err());
    }

    #[test]
    fn character_chords_are_flagged_for_the_secure_guard() {
        assert!(parse_chord("a").unwrap().types_character);
        assert!(parse_chord("shift+a").unwrap().types_character);
        assert!(parse_chord("space").unwrap().types_character);
        assert!(!parse_chord("enter").unwrap().types_character);
        assert!(!parse_chord("ctrl+a").unwrap().types_character);
        assert!(!parse_chord("back").unwrap().types_character);
    }
}

//! Key chord parsing: "ctrl+shift+t", "win+d", "alt+f4", "enter", "esc".
//! Pure data, no Win32 calls, so it is unit-testable anywhere.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub vk: u16,
    pub extended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: Vec<Key>,
    pub key: Key,
}

pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_LWIN: u16 = 0x5B;

fn k(vk: u16) -> Key {
    Key { vk, extended: false }
}
fn ke(vk: u16) -> Key {
    Key { vk, extended: true }
}

pub fn modifier(name: &str) -> Option<Key> {
    Some(match name {
        "ctrl" | "control" | "ctl" => k(VK_CONTROL),
        // Mac habit: cmd+w means ctrl+w on Windows.
        "cmd" | "command" => k(VK_CONTROL),
        "shift" => k(VK_SHIFT),
        "alt" | "option" | "opt" | "menu" => k(VK_MENU),
        "win" | "windows" | "super" | "meta" | "start" | "lwin" => ke(VK_LWIN),
        _ => return None,
    })
}

pub fn named_key(name: &str) -> Option<Key> {
    let n = name;
    if n.len() == 1 {
        let c = n.chars().next().unwrap();
        if c.is_ascii_lowercase() {
            return Some(k(c.to_ascii_uppercase() as u16));
        }
        if c.is_ascii_digit() {
            return Some(k(c as u16));
        }
        return Some(k(match c {
            '-' => 0xBD,
            '=' => 0xBB,
            '[' => 0xDB,
            ']' => 0xDD,
            ';' => 0xBA,
            '\'' => 0xDE,
            ',' => 0xBC,
            '.' => 0xBE,
            '/' => 0xBF,
            '`' => 0xC0,
            '\\' => 0xDC,
            _ => return None,
        }));
    }
    if let Some(num) = n.strip_prefix('f') {
        if let Ok(i) = num.parse::<u16>() {
            if (1..=24).contains(&i) {
                return Some(k(0x6F + i));
            }
        }
    }
    if let Some(d) = n.strip_prefix("num").or_else(|| n.strip_prefix("numpad")) {
        if let Ok(i) = d.parse::<u16>() {
            if i <= 9 {
                return Some(k(0x60 + i));
            }
        }
    }
    Some(match n {
        "enter" | "return" => k(0x0D),
        "esc" | "escape" => k(0x1B),
        "tab" => k(0x09),
        "space" | "spacebar" => k(0x20),
        "backspace" | "back" => k(0x08),
        "delete" | "del" => ke(0x2E),
        "insert" | "ins" => ke(0x2D),
        "home" => ke(0x24),
        "end" => ke(0x23),
        "pageup" | "pgup" | "page_up" => ke(0x21),
        "pagedown" | "pgdn" | "pgdown" | "page_down" => ke(0x22),
        "up" | "uparrow" => ke(0x26),
        "down" | "downarrow" => ke(0x28),
        "left" | "leftarrow" => ke(0x25),
        "right" | "rightarrow" => ke(0x27),
        "capslock" | "caps" => k(0x14),
        "printscreen" | "prtsc" | "prtscn" | "snapshot" => ke(0x2C),
        "pause" => k(0x13),
        "apps" | "menukey" => ke(0x5D),
        "plus" => k(0xBB),
        "minus" | "dash" => k(0xBD),
        "comma" => k(0xBC),
        "period" | "dot" => k(0xBE),
        "slash" => k(0xBF),
        "backslash" => k(0xDC),
        "semicolon" => k(0xBA),
        "quote" => k(0xDE),
        "backtick" | "grave" | "tilde" => k(0xC0),
        "volume_up" | "volumeup" => ke(0xAF),
        "volume_down" | "volumedown" => ke(0xAE),
        "volume_mute" | "mute" => ke(0xAD),
        "media_play_pause" | "playpause" | "play_pause" => ke(0xB3),
        "media_next" | "next_track" => ke(0xB0),
        "media_prev" | "media_previous" | "prev_track" => ke(0xB1),
        "media_stop" => ke(0xB2),
        "shift" => k(VK_SHIFT),
        "ctrl" | "control" => k(VK_CONTROL),
        "alt" => k(VK_MENU),
        "win" | "windows" | "super" => ke(VK_LWIN),
        _ => return None,
    })
}

/// Parse one chord. A trailing `+` means the plus key ("ctrl++").
pub fn parse_chord(input: &str) -> Result<Chord, String> {
    let s = input.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err("empty chord".into());
    }
    let s = s.replace(" + ", "+").replace("+ ", "+").replace(" +", "+");
    let mut tokens: Vec<String> = Vec::new();
    if s == "+" {
        tokens.push("plus".into());
    } else if s.ends_with("++") {
        tokens.extend(s[..s.len() - 2].split('+').map(String::from));
        tokens.push("plus".into());
    } else if s.contains('+') {
        tokens.extend(s.split('+').map(String::from));
    } else if s.contains('-') && s.len() > 1 && named_key(&s).is_none() && !s.contains(' ') {
        // "ctrl-shift-t": hyphen separators when no plus is present
        tokens.extend(s.split('-').map(String::from));
    } else {
        tokens.push(s);
    }
    tokens.retain(|t| !t.is_empty());
    let key_tok = tokens.pop().ok_or("empty chord")?;
    let mut mods: Vec<Key> = Vec::new();
    for t in &tokens {
        let m = modifier(t).ok_or_else(|| format!("unknown modifier '{t}'"))?;
        if !mods.contains(&m) {
            mods.push(m);
        }
    }
    let key = match named_key(&key_tok) {
        Some(key) => key,
        None => match modifier(&key_tok) {
            Some(m) => m, // a bare modifier press such as "win" opens Start
            None => return Err(format!("unknown key '{key_tok}'")),
        },
    };
    // the bare-modifier case: do not press the same modifier twice
    mods.retain(|m| m.vk != key.vk);
    Ok(Chord { mods, key })
}

/// Parse a sequence of chords separated by whitespace: "ctrl+k ctrl+c".
pub fn parse_sequence(input: &str) -> Result<Vec<Chord>, String> {
    let normalized = input.trim().replace(" + ", "+");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.is_empty() {
        return Err("empty chord".into());
    }
    parts.iter().map(|p| parse_chord(p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_chords() {
        let c = parse_chord("ctrl+shift+t").unwrap();
        assert_eq!(c.mods.len(), 2);
        assert_eq!(c.key.vk, b'T' as u16);
        let c = parse_chord("Alt+F4").unwrap();
        assert_eq!(c.mods, vec![k(VK_MENU)]);
        assert_eq!(c.key.vk, 0x73);
    }

    #[test]
    fn mac_style_cmd_maps_to_ctrl() {
        let c = parse_chord("cmd+w").unwrap();
        assert_eq!(c.mods, vec![k(VK_CONTROL)]);
        assert_eq!(c.key.vk, b'W' as u16);
        assert_eq!(parse_chord("option+tab").unwrap().mods, vec![k(VK_MENU)]);
    }

    #[test]
    fn named_keys() {
        assert_eq!(parse_chord("enter").unwrap().key.vk, 0x0D);
        assert_eq!(parse_chord("esc").unwrap().key.vk, 0x1B);
        let c = parse_chord("ctrl+left").unwrap();
        assert!(c.key.extended);
        assert_eq!(parse_chord("f12").unwrap().key.vk, 0x7B);
        assert_eq!(parse_chord("ctrl+0").unwrap().key.vk, b'0' as u16);
    }

    #[test]
    fn plus_and_minus_keys() {
        assert_eq!(parse_chord("ctrl++").unwrap().key.vk, 0xBB);
        assert_eq!(parse_chord("ctrl+-").unwrap().key.vk, 0xBD);
        assert_eq!(parse_chord("ctrl+plus").unwrap().key.vk, 0xBB);
    }

    #[test]
    fn bare_modifier_is_a_key() {
        let c = parse_chord("win").unwrap();
        assert!(c.mods.is_empty());
        assert_eq!(c.key.vk, VK_LWIN);
    }

    #[test]
    fn spaces_and_hyphens() {
        assert_eq!(parse_chord("ctrl + shift + t").unwrap().mods.len(), 2);
        assert_eq!(parse_chord("ctrl-shift-t").unwrap().key.vk, b'T' as u16);
    }

    #[test]
    fn errors() {
        assert!(parse_chord("").is_err());
        assert!(parse_chord("ctrl+blorp").is_err());
        assert!(parse_chord("blorp+t").is_err());
    }

    #[test]
    fn sequences() {
        let s = parse_sequence("ctrl+k ctrl+c").unwrap();
        assert_eq!(s.len(), 2);
    }
}

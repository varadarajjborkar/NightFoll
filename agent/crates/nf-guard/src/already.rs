//! Already-set check: "turn on dark mode" while it is on presses nothing.

use nf_screen::Element;

/// The state the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    /// The user wants it on (checked, selected).
    On,
    /// The user wants it off.
    Off,
}

/// What to do with a press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Press it (the state differs, or it cannot be read).
    Press,
    /// Do not press: it already shows what was asked. The text says so with the state as evidence.
    Already(String),
}

const TOGGLE_ROLES: &[&str] = &[
    "CheckBox",
    "Switch",
    "RadioButton",
    "ToggleButton",
    "Toggle",
];
const PICK_ROLES: &[&str] = &["Row", "Tab", "TabItem", "ListItem", "Cell"];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn negated(ws: &[String], i: usize) -> bool {
    let from = i.saturating_sub(3);
    ws[from..i].iter().any(|w| {
        matches!(
            w.as_str(),
            "don't" | "dont" | "not" | "never" | "without" | "no" | "stop" | "cannot" | "can't"
        )
    })
}

/// The polarity the request asks for, `None` when it asks for none, for both, or for a flip.
/// Any negation near the verb is not a request ("don't turn on wifi").
pub fn want(request: &str) -> Option<Want> {
    let ws = words(request);
    let mut on = false;
    let mut off = false;
    for (i, w) in ws.iter().enumerate() {
        let w = w.as_str();
        // "turn/switch/set ... on|off" with up to four words between.
        if matches!(w, "turn" | "switch" | "flip" | "toggle" | "put") && !negated(&ws, i) {
            let tail = &ws[i + 1..(i + 6).min(ws.len())];
            if let Some(j) = tail.iter().position(|t| t == "on" || t == "off") {
                // "turn on the lights off the" is not a pattern: the first particle decides.
                if tail[j] == "on" {
                    on = true;
                } else {
                    off = true;
                }
            }
            continue;
        }
        if negated(&ws, i) || in_a_name(&ws, i) {
            continue;
        }
        match w {
            "enable" | "enabled" | "activate" | "tick" | "check" | "select" | "choose" | "pick" => {
                on = true
            }
            "disable" | "deactivate" | "untick" | "uncheck" | "deselect" | "unselect" => off = true,
            _ => {}
        }
    }
    match (on, off) {
        (true, false) => Some(Want::On),
        (false, true) => Some(Want::Off),
        _ => None,
    }
}

/// A verb right after the switching words belongs to the control's name, not to the act: "untick
/// check spelling", "turn off check for updates".
fn in_a_name(ws: &[String], i: usize) -> bool {
    ws[..i]
        .iter()
        .rev()
        .find(|w| !matches!(w.as_str(), "the" | "a" | "my"))
        .is_some_and(|w| {
            matches!(
                w.as_str(),
                "on" | "off"
                    | "enable"
                    | "disable"
                    | "activate"
                    | "deactivate"
                    | "tick"
                    | "untick"
                    | "uncheck"
            )
        })
}

fn truthy(v: &str) -> Option<bool> {
    match v.trim().to_lowercase().as_str() {
        "1" | "on" | "true" | "yes" | "checked" | "enabled" => Some(true),
        "0" | "off" | "false" | "no" | "unchecked" | "disabled" => Some(false),
        _ => None,
    }
}

/// The state a toggle shows, `None` when it shows none (a mixed value is none too).
pub fn state_of(e: &Element) -> Option<bool> {
    if !TOGGLE_ROLES.contains(&e.role.as_str()) {
        return None;
    }
    if e.checked {
        return Some(true);
    }
    match truthy(&e.value) {
        Some(b) => Some(b),
        None if e.value.trim().is_empty() && e.selected => Some(true),
        None => None,
    }
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The element is what the request names: its whole label, or one of its words of three letters
/// or more, is in the request ("Wi-Fi" in "turn on wifi").
fn named(request: &str, e: &Element) -> bool {
    let req = norm(request);
    let label = e.lead();
    let whole = norm(label);
    if whole.len() >= 2 && req.contains(&whole) {
        return true;
    }
    let rw = words(request);
    words(label)
        .iter()
        .any(|l| l.len() >= 3 && rw.iter().any(|r| r == l))
}

/// Whether pressing `e` for `request` would change nothing.
pub fn check(request: &str, e: &Element) -> Verdict {
    let Some(want) = want(request) else {
        return Verdict::Press;
    };
    if !named(request, e) {
        return Verdict::Press;
    }
    let name = e.lead();
    if TOGGLE_ROLES.contains(&e.role.as_str()) {
        return match (want, state_of(e)) {
            (Want::On, Some(true)) => {
                let pick = e.role == "RadioButton";
                Verdict::Already(if pick {
                    format!("{name} is already selected, so I left it.")
                } else {
                    format!("{name} is already on, so I left it.")
                })
            }
            (Want::Off, Some(false)) => {
                Verdict::Already(format!("{name} is already off, so I left it."))
            }
            _ => Verdict::Press,
        };
    }
    if PICK_ROLES.contains(&e.role.as_str()) && want == Want::On && e.selected {
        return Verdict::Already(format!("{name} is already selected, so I left it."));
    }
    Verdict::Press
}

/// The state after a press, in words, from a value the executor read back.
pub fn state_word(value: &str) -> Option<&'static str> {
    truthy(value).map(|b| if b { "on" } else { "off" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    fn el(line: &str) -> Element {
        parse_tree(line).remove(0)
    }

    #[test]
    fn polarity_is_read_from_the_clause() {
        for (t, w) in [
            ("turn on dark mode", Some(Want::On)),
            ("turn the dark mode on", Some(Want::On)),
            ("switch wifi off", Some(Want::Off)),
            ("please enable bluetooth", Some(Want::On)),
            ("disable the sync", Some(Want::Off)),
            ("untick remember me", Some(Want::Off)),
            ("check the box that says agree", Some(Want::On)),
            ("toggle dark mode", None),
            ("don't turn on wifi", None),
            ("turn on wifi and turn off bluetooth", None),
            ("open settings", None),
        ] {
            assert_eq!(want(t), w, "{t}");
        }
    }

    #[test]
    fn a_switch_that_shows_the_asked_state_is_not_pressed() {
        let on = el("e5 Switch \"Dark mode\" =\"1\" @10,10,40,20");
        let off = el("e6 Switch \"Wi-Fi\" =\"0\" @10,40,40,20");
        assert!(matches!(
            check("turn on dark mode", &on),
            Verdict::Already(s) if s.contains("already on")
        ));
        assert_eq!(check("turn off dark mode", &on), Verdict::Press);
        assert!(matches!(
            check("switch the wifi off", &off),
            Verdict::Already(s) if s.contains("already off")
        ));
        assert_eq!(check("turn on wifi", &off), Verdict::Press);
    }

    #[test]
    fn a_checked_box_and_a_selected_radio_read_as_on() {
        let c = el("e1 CheckBox \"Remember me\" @0,0,20,20 [selected]");
        assert!(matches!(check("tick remember me", &c), Verdict::Already(_)));
        let r = el("e2 RadioButton \"Monthly\" @0,0,20,20 [selected]");
        assert!(matches!(
            check("select monthly", &r),
            Verdict::Already(s) if s.contains("selected")
        ));
    }

    #[test]
    fn an_unreadable_state_or_another_name_presses() {
        let unknown = el("e3 Switch \"Bluetooth\" @0,0,20,20");
        assert_eq!(check("turn on bluetooth", &unknown), Verdict::Press);
        let other = el("e4 Switch \"Dark mode\" =\"1\" @0,0,20,20");
        assert_eq!(check("turn on wifi", &other), Verdict::Press);
        let mixed = el("e4 CheckBox \"Dark mode\" =\"2\" @0,0,20,20");
        assert_eq!(check("turn on dark mode", &mixed), Verdict::Press);
    }

    #[test]
    fn a_selected_row_is_already_selected_but_a_button_is_never_skipped() {
        let row = el("e7 Row \"Notifications\" @0,0,200,30 [selected]");
        assert!(matches!(
            check("select notifications", &row),
            Verdict::Already(_)
        ));
        // "open" and "go to" can still need the press (the page may not be loaded)
        assert_eq!(check("open notifications", &row), Verdict::Press);
        let b = el("e8 Button \"Enable\" @0,0,60,20 [selected]");
        assert_eq!(check("enable", &b), Verdict::Press);
    }

    #[test]
    fn the_state_word_reads_values() {
        assert_eq!(state_word("1"), Some("on"));
        assert_eq!(state_word("0"), Some("off"));
        assert_eq!(state_word("2"), None);
    }

    #[test]
    fn a_verb_inside_the_name_does_not_cancel_the_act() {
        for r in [
            "untick check for new messages automatically",
            "turn off check spelling",
            "disable the select on hover option",
        ] {
            assert_eq!(want(r), Some(Want::Off), "{r}");
        }
        assert_eq!(want("tick check for updates"), Some(Want::On));
        assert_eq!(want("tick a and untick b"), None);
    }
}

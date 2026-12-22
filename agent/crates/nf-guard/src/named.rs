//! Missing named control: "turn on VPN" with no VPN control on the screen. The planner picks
//! some other switch that is there; pressing it and saying "done" is a false claim. When the
//! thing the user named fits no control in view the answer is that it is not there, and nothing
//! else is pressed. When exactly one other control fits, the press goes to that one.

use crate::already;
use nf_screen::{label_fit, Element};

/// What to do with a press for a request that names a control to switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// The target fits the name, or the request names no control: press it.
    Fine,
    /// Another control is the one named: press this ref instead.
    Snap(String),
    /// Nothing in view fits: the thing named (as the user said it) is not on the screen.
    Missing(String),
}

/// Minimum fit, 0 to 100, for a label to be what the user named.
const FIT: u32 = 60;

/// Words that carry the switching act or the politeness, never the name of the control.
const FILLER: &[&str] = &[
    "turn",
    "switch",
    "flip",
    "toggle",
    "put",
    "set",
    "on",
    "off",
    "enable",
    "enabled",
    "disable",
    "disabled",
    "activate",
    "deactivate",
    "tick",
    "untick",
    "check",
    "uncheck",
    "select",
    "deselect",
    "unselect",
    "choose",
    "pick",
    "please",
    "can",
    "could",
    "would",
    "you",
    "will",
    "the",
    "a",
    "an",
    "my",
    "for",
    "to",
    "up",
    "down",
    "now",
    "just",
    "also",
    "then",
    "and",
    "it",
    "this",
    "that",
    "box",
    "option",
    "setting",
    "settings",
    "switch",
    "toggle",
    "checkbox",
    "of",
    "in",
    "on",
    "i",
    "want",
    "need",
    "like",
    "go",
    "ahead",
    "so",
    "hey",
    "nightfoll",
];

/// The name the user gave to the control: the request without its switching words, `None` when
/// nothing is left or the request does not ask for one polarity.
pub fn name_of(request: &str) -> Option<String> {
    already::want(request)?;
    // "Untick the newsletter, I don't want their mails": the name is in the part that switches.
    let request = request
        .split([',', '.', ';', '!', '?'])
        .find(|c| already::want(c).is_some())
        .unwrap_or(request);
    let name: Vec<String> = request
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-'))
        .filter(|w| !w.is_empty() && !FILLER.contains(w))
        .map(str::to_string)
        .collect();
    (!name.is_empty()).then(|| name.join(" "))
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The control's label is what was named: word fit, or the same letters once spaces and dashes
/// go ("wifi" is "Wi-Fi", "dark mode" is "Dark-mode").
fn fits(name: &str, e: &Element) -> bool {
    if label_fit(name, e) >= FIT {
        return true;
    }
    let (n, l) = (squash(name), squash(e.lead()));
    l.len() >= 3 && (n == l || n.contains(&l) || (n.len() >= 4 && l.contains(&n)))
}

fn switchable(e: &Element) -> bool {
    e.is_actionable() && e.enabled
}

/// Compare the control the planner chose with the name the user gave. `els` is what the agent has
/// read of the screen; an empty list is no evidence, so it never says missing.
pub fn check(request: &str, target: &Element, els: &[Element]) -> Named {
    // Only a switch pressed for a switching request: choosing a row ("select the other
    // network") or pressing a button is not this check.
    if !matches!(
        target.role.as_str(),
        "CheckBox" | "Switch" | "RadioButton" | "ToggleButton" | "Toggle"
    ) {
        return Named::Fine;
    }
    let Some(name) = name_of(request) else {
        return Named::Fine;
    };
    if els.len() < 2 || fits(&name, target) {
        return Named::Fine;
    }
    let mut fits: Vec<&Element> = els
        .iter()
        .filter(|e| switchable(e) && e.r#ref != target.r#ref && fits(&name, e))
        .collect();
    fits.sort_by_key(|e| e.index);
    match fits.len() {
        0 => Named::Missing(name),
        1 => Named::Snap(fits[0].r#ref.clone()),
        _ => Named::Fine,
    }
}

/// The sentence for a control that is not there: what was looked for and where.
pub fn missing_sentence(name: &str, place: &str, seen: usize) -> String {
    let at = if place.is_empty() {
        "on this screen".to_string()
    } else {
        format!("in {place}")
    };
    format!("I could not find \"{name}\" {at} (I looked at {seen} controls), so I pressed nothing.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    const TREE: &str = "e1 Window \"Appearance\" @0,0,900,700\n e2 Switch \"Dark mode\" =\"1\" @500,100,40,24\n e3 Switch \"Wi-Fi\" =\"0\" @500,140,40,24\n e4 Switch \"Bluetooth\" =\"1\" @500,180,40,24\n e5 CheckBox \"Show scroll bars\" =\"0\" @500,220,40,24";

    fn els() -> Vec<Element> {
        parse_tree(TREE)
    }

    fn pick<'a>(e: &'a [Element], r: &str) -> &'a Element {
        e.iter().find(|x| x.r#ref == r).unwrap()
    }

    #[test]
    fn the_name_is_what_is_left_of_the_request() {
        for (req, name) in [
            ("turn on dark mode", "dark mode"),
            ("can you please enable the VPN", "vpn"),
            ("untick remember me", "remember me"),
            ("switch the wifi off", "wifi"),
        ] {
            assert_eq!(name_of(req).as_deref(), Some(name), "{req}");
        }
        assert_eq!(name_of("click save"), None);
        assert_eq!(name_of("turn it on"), None);
    }

    #[test]
    fn a_control_that_is_not_there_is_missing_not_replaced() {
        let e = els();
        // The planner picked the first switch for "VPN": nothing fits, so nothing is pressed.
        assert_eq!(
            check("enable the VPN", pick(&e, "e2"), &e),
            Named::Missing("vpn".into())
        );
        assert_eq!(
            check("tick subscribe to the newsletter", pick(&e, "e5"), &e),
            Named::Missing("subscribe newsletter".into())
        );
    }

    #[test]
    fn the_named_control_is_fine_and_a_wrong_pick_snaps_to_it() {
        let e = els();
        assert_eq!(check("turn off wifi", pick(&e, "e3"), &e), Named::Fine);
        assert_eq!(check("turn on dark mode", pick(&e, "e2"), &e), Named::Fine);
        assert_eq!(
            check("turn off bluetooth", pick(&e, "e3"), &e),
            Named::Snap("e4".into())
        );
    }

    #[test]
    fn a_long_label_with_the_words_between_is_the_named_one() {
        let e = parse_tree("e1 Window \"General\" @0,0,900,700\n e2 CheckBox \"Show contact photos\" =\"0\" @1,1,40,20\n e3 CheckBox \"Load remote content in messages\" =\"0\" @1,40,40,20");
        assert_eq!(
            check("tick load remote content in messages", pick(&e, "e2"), &e),
            Named::Snap("e3".into())
        );
    }

    #[test]
    fn no_screen_read_is_no_evidence() {
        let e = els();
        assert_eq!(
            check("enable the VPN", pick(&e, "e2"), &e[..1]),
            Named::Fine
        );
        assert_eq!(check("click save", pick(&e, "e2"), &e), Named::Fine);
    }

    #[test]
    fn choosing_a_row_is_not_a_missing_switch() {
        let e = parse_tree("e1 Window \"Networks\" @0,0,900,700\n e2 Row \"Home\" @1,40,200,20\n e3 Row \"Cafe\" @1,60,200,20");
        for req in [
            "select the other network",
            "pick the second one",
            "choose the other wallpaper",
        ] {
            assert_eq!(check(req, pick(&e, "e3"), &e), Named::Fine, "{req}");
        }
    }
}

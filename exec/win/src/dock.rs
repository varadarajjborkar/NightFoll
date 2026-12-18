//! Parsing of Windows 11 taskbar button names from UI Automation.
//!
//! Buttons are named like `Claude pinned`, `Terminal - 1 running window` or
//! `Calculator - 2 running windows pinned`; the AutomationId is
//! `Appid: <AUMID or exe id>`.

#[derive(Debug, Clone, PartialEq)]
pub struct DockEntry {
    pub name: String,
    pub pinned: bool,
    /// number of open windows (0 when not running)
    pub windows: u32,
    pub app_id: String,
}

pub fn parse_button(name: &str, automation_id: &str) -> DockEntry {
    let mut n = name.trim();
    let mut pinned = false;
    if let Some(rest) = n.strip_suffix(" pinned") {
        pinned = true;
        n = rest.trim_end();
    }
    let mut windows = 0u32;
    if let Some(pos) = n.rfind(" - ") {
        let tail = &n[pos + 3..];
        let mut it = tail.split_whitespace();
        if let (Some(count), Some(word), Some(w2)) = (it.next(), it.next(), it.next()) {
            if word == "running" && w2.starts_with("window") && it.next().is_none() {
                if let Ok(c) = count.parse::<u32>() {
                    windows = c;
                    n = n[..pos].trim_end();
                }
            }
        }
    }
    let app_id = automation_id.strip_prefix("Appid:").unwrap_or(automation_id).trim().to_string();
    DockEntry { name: n.to_string(), pinned, windows, app_id }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_only() {
        let e = parse_button("Claude pinned", "Appid: AnthropicPBC.Claude_fnn82j28hfe8t!Claude");
        assert_eq!(e.name, "Claude");
        assert!(e.pinned);
        assert_eq!(e.windows, 0);
        assert_eq!(e.app_id, "AnthropicPBC.Claude_fnn82j28hfe8t!Claude");
    }

    #[test]
    fn running_and_pinned() {
        let e = parse_button("Calculator - 2 running windows pinned", "Appid: X");
        assert_eq!((e.name.as_str(), e.pinned, e.windows), ("Calculator", true, 2));
    }

    #[test]
    fn running_not_pinned() {
        let e = parse_button("Terminal - 1 running window", "Appid: T");
        assert_eq!((e.name.as_str(), e.pinned, e.windows), ("Terminal", false, 1));
    }

    #[test]
    fn names_with_dashes_and_numbers_survive() {
        let e = parse_button("Comet (2) pinned", "Appid: Comet.U");
        assert_eq!((e.name.as_str(), e.pinned, e.windows), ("Comet (2)", true, 0));
        let e = parse_button("Notes - Work - 3 running windows", "Appid: N");
        assert_eq!((e.name.as_str(), e.pinned, e.windows), ("Notes - Work", false, 3));
        let e = parse_button("Alienware Command Center pinned", "Appid: {6D80}\\x.exe");
        assert_eq!(e.name, "Alienware Command Center");
        assert_eq!(e.app_id, "{6D80}\\x.exe");
    }
}

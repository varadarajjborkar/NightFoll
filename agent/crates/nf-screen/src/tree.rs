/// One element line of `ui_tree`.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    /// Ref to pass to `ui_click` (valid until the next `ui_tree`).
    pub r#ref: String,
    /// Role without the `AX` prefix.
    pub role: String,
    /// Label (title, description or placeholder).
    pub label: String,
    /// Value, when different from the label.
    pub value: String,
    /// Frame `x, y, w, h` in screen units.
    pub frame: Option<(i64, i64, i64, i64)>,
    /// Not disabled.
    pub enabled: bool,
    /// Has keyboard focus.
    pub focused: bool,
    /// Selected.
    pub selected: bool,
    /// Checked (a toggle that is on: Android `checked`, spec 0.4.0). Always false on macOS and
    /// Windows, whose trees say `selected` or a value.
    pub checked: bool,
    /// Indent level in the tree.
    pub depth: usize,
    /// Position in the tree text.
    pub index: usize,
}

impl Element {
    /// The text before the first separator of an aggregated label
    /// (`Me | hello | 10:42` gives `Me`).
    pub fn lead(&self) -> &str {
        let l = self.label.as_str();
        let cut = [" | ", ", ", "\n"]
            .iter()
            .filter_map(|s| l.find(s))
            .min()
            .unwrap_or(l.len());
        l[..cut].trim()
    }

    /// Whether a click on this role is plausible.
    pub fn is_actionable(&self) -> bool {
        const ROLES: &[&str] = &[
            "Button",
            "Link",
            "MenuItem",
            "MenuButton",
            "PopUpButton",
            "CheckBox",
            "RadioButton",
            "Switch",
            "Slider",
            "DisclosureTriangle",
            "TextField",
            "TextArea",
            "SearchField",
            "ComboBox",
            "Row",
            "Cell",
            "Image",
            "Tab",
            "TabItem",
            "ListItem",
            "Hyperlink",
            "Edit",
            "SplitButton",
            "ToolbarButton",
        ];
        if !self.enabled || self.label.trim().is_empty() {
            return false;
        }
        if let Some((_, _, w, h)) = self.frame {
            if w <= 0 || h <= 0 {
                return false;
            }
        }
        ROLES.contains(&self.role.as_str())
    }

    /// Whether the role is one a click is aimed at, whether or not the element is enabled now.
    pub fn is_clickable_kind(&self) -> bool {
        let mut e = self.clone();
        e.enabled = true;
        e.is_actionable()
    }

    /// Whether this role takes typed text.
    pub fn is_text_input(&self) -> bool {
        matches!(
            self.role.as_str(),
            "TextField" | "TextArea" | "SearchField" | "ComboBox" | "Edit"
        )
    }
}

/// Find where a quoted field ends: at a `"` followed by one of the field
/// delimiters, else at the last `"` of the text. Executors do not escape.
fn quoted_end(s: &str, delims: &[&str]) -> usize {
    let mut best: Option<usize> = None;
    for d in delims {
        let pat = format!("\"{d}");
        if let Some(i) = s.find(&pat) {
            best = Some(best.map_or(i, |b: usize| b.min(i)));
        }
    }
    best.unwrap_or_else(|| s.rfind('"').unwrap_or(s.len()))
}

fn parse_line(line: &str, index: usize) -> Option<Element> {
    let depth = line.len() - line.trim_start_matches(' ').len();
    let t = line.trim_start();
    let (rf, rest) = t.split_once(' ')?;
    if !rf.starts_with('e') || !rf[1..].chars().all(|c| c.is_ascii_digit()) || rf.len() < 2 {
        return None;
    }
    let (role, mut rest) = match rest.split_once(' ') {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let mut label = String::new();
    let mut value = String::new();
    if let Some(r) = rest.strip_prefix('"') {
        let end = quoted_end(r, &[" =\"", " @", " ["]).min(r.len());
        label = r[..end].to_string();
        rest = r.get(end + 1..).unwrap_or("").trim_start();
    }
    if let Some(r) = rest.strip_prefix("=\"") {
        let end = quoted_end(r, &[" @", " ["]).min(r.len());
        value = r[..end].to_string();
        rest = r.get(end + 1..).unwrap_or("").trim_start();
    }
    let mut frame = None;
    if let Some(r) = rest.strip_prefix('@') {
        let (nums, tail) = r.split_once(' ').unwrap_or((r, ""));
        let v: Vec<i64> = nums.split(',').filter_map(|n| n.parse().ok()).collect();
        if v.len() == 4 {
            frame = Some((v[0], v[1], v[2], v[3]));
        }
        rest = tail.trim_start();
    }
    let flags = rest
        .strip_prefix('[')
        .and_then(|r| r.split_once(']'))
        .map(|(f, _)| f)
        .unwrap_or("");
    Some(Element {
        r#ref: rf.to_string(),
        role: role.to_string(),
        label,
        value,
        frame,
        enabled: !flags.contains("disabled"),
        focused: flags.contains("focused"),
        selected: flags.contains("selected"),
        checked: flags.split(',').any(|f| f.trim() == "checked"),
        depth,
        index,
    })
}

/// Parse the `tree` text of a `ui_tree` result. Lines that are not element
/// lines are skipped.
pub fn parse_tree(text: &str) -> Vec<Element> {
    text.lines()
        .enumerate()
        .filter_map(|(i, l)| parse_line(l, i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_with_every_field() {
        let e = parse_tree("  e12 Button \"Varad\" =\"x\" @10,20,300,40 [focused,selected]")
            .pop()
            .unwrap();
        assert_eq!(e.r#ref, "e12");
        assert_eq!(e.role, "Button");
        assert_eq!(e.label, "Varad");
        assert_eq!(e.value, "x");
        assert_eq!(e.frame, Some((10, 20, 300, 40)));
        assert!(e.enabled && e.focused && e.selected && !e.checked);
        assert_eq!(e.depth, 2);
    }

    #[test]
    fn checked_is_read_from_the_android_flag() {
        let v = parse_tree(
            "e1 Button \"Like\" @0,0,10,10 [checked]\ne2 Button \"Like\" @0,0,10,10 [selected,checked]\ne3 Button \"Unchecked label\" @0,0,10,10",
        );
        assert!(v[0].checked && !v[0].selected);
        assert!(v[1].checked && v[1].selected);
        assert!(!v[2].checked);
    }

    #[test]
    fn labels_may_hold_quotes_and_spaces() {
        let e = parse_tree("e3 Row \"Me | say \"hi\" | 10:42\" @0,100,300,60")
            .pop()
            .unwrap();
        assert_eq!(e.label, "Me | say \"hi\" | 10:42");
        assert_eq!(e.lead(), "Me");
        assert_eq!(e.frame, Some((0, 100, 300, 60)));
    }

    #[test]
    fn a_bare_element_and_junk_lines() {
        let v = parse_tree("e1 Window\nnot an element\ne2 Group @0,0,5,5 [disabled]");
        assert_eq!(v.len(), 2);
        assert!(v[0].label.is_empty());
        assert!(!v[1].enabled);
    }

    #[test]
    fn actionable_needs_a_label_a_size_and_enabled() {
        let v = parse_tree(
            "e1 Button \"OK\" @0,0,10,10\ne2 Button @0,0,10,10\ne3 Button \"Z\" @0,0,0,0\ne4 StaticText \"hi\" @0,0,5,5\ne5 Button \"No\" @0,0,5,5 [disabled]",
        );
        let ok: Vec<_> = v.iter().map(|e| e.is_actionable()).collect();
        assert_eq!(ok, [true, false, false, false, false]);
    }
}

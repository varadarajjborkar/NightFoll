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
    let text = &without_marks(text);
    let mut els: Vec<Element> = text
        .lines()
        .enumerate()
        .filter_map(|(i, l)| parse_line(l, i))
        .collect();
    name_controls(&mut els);
    els
}

/// The text without the unseen marks of writing direction some apps put before every name
/// (WhatsApp's "Calls" starts with one): with them a name equals nothing that was said.
pub fn without_marks(text: &str) -> std::borrow::Cow<'_, str> {
    let mark = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    if text.contains(mark) {
        text.replace(mark, "").into()
    } else {
        text.into()
    }
}

/// Controls of a form that often come without a name of their own.
fn takes_a_name(e: &Element) -> bool {
    e.label.trim().is_empty()
        && (e.is_text_input()
            || matches!(
                e.role.as_str(),
                "PopUpButton" | "CheckBox" | "RadioButton" | "Switch" | "Slider" | "Incrementor"
            ))
}

/// Give a nameless control the text a person reads as its name: "Room [ v ]", "[ ] min", or a
/// caption right above its box. Only a short text counts, so a message above a chat box does not.
fn name_controls(els: &mut [Element]) {
    let mut named = Vec::new();
    for (i, e) in els.iter().enumerate() {
        let (true, Some((x, y, w, h))) = (takes_a_name(e), e.frame) else {
            continue;
        };
        if w <= 0 || h <= 0 {
            continue;
        }
        let best = els
            .iter()
            .filter(|t| t.role == "StaticText")
            .filter_map(|t| {
                let text = [&t.label, &t.value]
                    .into_iter()
                    .find(|s| !s.trim().is_empty())?;
                let text = text.trim().trim_end_matches([':', '*']).trim();
                let (tx, ty, tw, th) = t.frame?;
                if text.chars().count() > 40 || text.split_whitespace().count() > 5 {
                    return None;
                }
                let row = ((ty + th / 2) - (y + h / 2)).abs() <= h.max(th) / 2;
                let far = if row {
                    let right = tx >= x + w - 2;
                    let gap = if right { tx - (x + w) } else { x - (tx + tw) };
                    // A short unit follows its box, a name leads it.
                    let unit = text.chars().count() <= 4;
                    let toggle = matches!(e.role.as_str(), "CheckBox" | "RadioButton" | "Switch");
                    if right && !unit && !toggle || !(-2..=160).contains(&gap) {
                        return None;
                    }
                    gap + if unit == right || toggle { 0 } else { 12 }
                } else {
                    let gap = y - (ty + th);
                    if !(-2..=16).contains(&gap) || (tx - x).abs() > 12 || h > 80 {
                        return None;
                    }
                    gap + 20
                };
                Some((far, text.to_string()))
            })
            .min_by_key(|(far, _)| *far);
        if let Some((_, text)) = best {
            named.push((i, text));
        }
    }
    for (i, text) in named {
        els[i].label = text;
    }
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
    fn marks_of_writing_direction_are_no_part_of_a_name() {
        let v = parse_tree("e1 Button \"\u{200e}Calls\" @10,150,60,40");
        assert_eq!(v[0].label, "Calls");
    }

    #[test]
    fn a_nameless_control_takes_the_text_beside_it() {
        let v = parse_tree(
            "e1 StaticText \"Room\" @200,342,220,22\ne2 PopUpButton =\"Neem\" @440,336,300,34\n\
             e3 TextField @480,500,90,44\ne4 StaticText \"hr\" @575,512,40,20\n\
             e5 TextField @620,500,90,44\ne6 StaticText \"min\" @715,512,40,20\n\
             e7 StaticText \"Email:\" @40,600,100,16\ne8 TextField @40,620,300,30\n\
             e9 StaticText \"I will be there in ten minutes, save me a seat\" @40,700,300,20\n\
             e10 TextArea @40,724,300,30\ne11 TextField \"Name\" @440,180,300,34",
        );
        let name = |r: &str| v.iter().find(|e| e.r#ref == r).unwrap().label.as_str();
        assert_eq!(name("e2"), "Room");
        assert_eq!(name("e3"), "hr");
        assert_eq!(name("e5"), "min");
        assert_eq!(name("e8"), "Email");
        assert_eq!(name("e10"), "");
        assert_eq!(name("e11"), "Name");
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

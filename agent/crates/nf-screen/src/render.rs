use crate::state::ScreenState;
use crate::tree::Element;
use std::collections::HashSet;
use std::fmt::Write;

/// Characters per token, the same estimate the context layer uses.
const CHARS_PER_TOKEN: f64 = 3.4;

/// Estimated tokens of `s`.
pub fn est_tokens(s: &str) -> usize {
    (s.chars().count() as f64 / CHARS_PER_TOKEN).ceil() as usize
}

/// Limits of the `[screen]` block.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockOpts {
    /// Hard cap in tokens (the planner window is 16k and the tool prompt 6.1k).
    pub budget_tokens: usize,
    /// Longest label shown, in characters.
    pub max_label: usize,
    /// Most "new window" lines.
    pub max_new: usize,
}

impl Default for BlockOpts {
    fn default() -> Self {
        Self {
            budget_tokens: 1500,
            max_label: 60,
            max_new: 3,
        }
    }
}

/// The block and what went into it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rendered {
    /// Text for the planner prompt; empty when there is nothing to say.
    pub text: String,
    /// Estimated tokens of `text`.
    pub tokens: usize,
    /// Elements shown.
    pub shown: usize,
    /// Actionable elements left out for lack of room.
    pub hidden: usize,
    /// Actionable elements found.
    pub candidates: usize,
    /// `role|label` keys of the elements shown, to mark what is new next time.
    pub keys: Vec<String>,
}

const STOP: &[&str] = &[
    "the", "a", "an", "to", "of", "on", "in", "and", "please", "can", "you", "could", "named",
    "called", "that", "this", "one", "go", "open", "click", "press", "tap", "select", "choose",
    "pick", "any", "some", "random", "first", "second", "third", "last", "top", "for", "with",
    "it", "switch", "then",
];

/// Lower-case words of a request that can name something on the screen.
pub(crate) fn request_words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in s
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
    {
        if w.is_empty() || STOP.contains(&w) {
            continue;
        }
        if !out.iter().any(|o| o == w) {
            out.push(w.to_string());
        }
    }
    out
}

fn label_words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Make a label safe and short for the prompt: one line, no quotes, clipped.
pub(crate) fn clean(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for c in s.chars() {
        let c = match c {
            '"' => '\'',
            c if c.is_control() => ' ',
            c => c,
        };
        if c == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(c);
    }
    let out = out.trim().to_string();
    if out.chars().count() > max {
        let mut t: String = out.chars().take(max.saturating_sub(3)).collect();
        t.push_str("...");
        t
    } else {
        out
    }
}

fn role_weight(role: &str) -> f64 {
    match role {
        "Button" | "Row" | "Cell" | "ListItem" | "ToolbarButton" | "SplitButton" => 3.0,
        "Link" | "Hyperlink" | "MenuItem" | "MenuButton" | "PopUpButton" | "Tab" | "TabItem"
        | "RadioButton" | "CheckBox" | "Switch" => 2.0,
        "TextField" | "TextArea" | "SearchField" | "ComboBox" | "Edit" => 2.0,
        _ => 1.0,
    }
}

fn key_of(e: &Element) -> String {
    format!("{}|{}", e.role, e.label.to_lowercase())
}

fn score(e: &Element, words: &[String], known: &HashSet<String>) -> f64 {
    let lw = label_words(&e.label);
    let lead = label_words(e.lead());
    let mut overlap = 0.0;
    for w in words {
        if lead.iter().any(|l| l == w) {
            overlap += 2.0;
        } else if lw.iter().any(|l| l == w) {
            overlap += 1.0;
        }
    }
    let new = !known.is_empty() && !known.contains(&key_of(e));
    overlap * 1000.0
        + role_weight(&e.role) * 10.0
        + if new { 5.0 } else { 0.0 }
        + if e.focused { 5.0 } else { 0.0 }
        - e.index as f64 * 0.01
}

/// Build the `[screen]` block for `request` from the live state and the
/// elements of the focused window. Elements are ranked (words of the request
/// first), cut to the token budget and printed in tree order. `known` holds
/// the keys of the previous block so new elements get a `+`.
pub fn render_block(
    state: &ScreenState,
    elements: &[Element],
    request: &str,
    opts: &BlockOpts,
    known: &HashSet<String>,
) -> Rendered {
    let mut head = String::from("[screen]\n");
    let mut has_info = false;
    if let Some(app) = state.front_app() {
        let _ = write!(head, "app: {}", clean(app, 40));
        if let Some(t) = state.window_title() {
            let _ = write!(head, "  window: \"{}\"", clean(t, 80));
        }
        head.push('\n');
        has_info = true;
    }
    let mut new = state.new_surfaces();
    new.reverse();
    new.truncate(opts.max_new);
    new.reverse();
    for s in new {
        let what = match s.kind {
            crate::Kind::Banner => "notification",
            crate::Kind::Dialog => "dialog",
            _ => "window",
        };
        let _ = writeln!(
            head,
            "new: {what} \"{}\" ({}) {:.1} s ago",
            clean(&s.title, 80),
            clean(&s.app, 30),
            state.age_ms(s) as f64 / 1000.0
        );
        has_info = true;
    }
    if state.blocking_surface().is_some() {
        head.push_str(
            "waiting: a window needs a choice; if the request does not say which, ask one short question\n",
        );
        has_info = true;
    }
    // The controls the generic skills use, found from role, label and position.
    let ui = crate::afford::controls_line(elements, &crate::afford::classify(elements));
    if !ui.is_empty() {
        head.push_str(&ui);
        head.push('\n');
        has_info = true;
    }
    // Candidates: actionable, not duplicated.
    let words = request_words(request);
    let mut seen = HashSet::new();
    let mut cands: Vec<(&Element, f64)> = elements
        .iter()
        .filter(|e| e.is_actionable())
        .filter(|e| seen.insert(key_of(e)))
        .map(|e| (e, score(e, &words, known)))
        .collect();
    let candidates = cands.len();
    if !has_info && candidates == 0 {
        return Rendered::default();
    }
    let title = "actionable (focused window; pass the ref to ui_click):\n";
    let reserve = 28; // "(NNN more hidden)\n"
    let cap_chars = (opts.budget_tokens as f64 * CHARS_PER_TOKEN) as usize;
    let mut used = head.chars().count() + if candidates > 0 { title.len() } else { 0 } + reserve;
    cands.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut chosen: Vec<&Element> = Vec::new();
    for (e, _) in &cands {
        let line = line_of(
            e,
            opts.max_label,
            !known.is_empty() && !known.contains(&key_of(e)),
        );
        let n = line.chars().count();
        if used + n > cap_chars {
            continue;
        }
        used += n;
        chosen.push(e);
    }
    chosen.sort_by_key(|e| e.index);
    let mut text = head;
    if candidates > 0 {
        text.push_str(title);
    } else {
        text.push_str("no actionable elements found in the focused window\n");
    }
    let mut keys = Vec::new();
    for e in &chosen {
        text.push_str(&line_of(
            e,
            opts.max_label,
            !known.is_empty() && !known.contains(&key_of(e)),
        ));
        keys.push(key_of(e));
    }
    let hidden = candidates - chosen.len();
    if hidden > 0 {
        let _ = writeln!(text, "({hidden} more hidden)");
    }
    let text = text.trim_end().to_string();
    Rendered {
        tokens: est_tokens(&text),
        shown: chosen.len(),
        hidden,
        candidates,
        keys,
        text,
    }
}

fn line_of(e: &Element, max_label: usize, new: bool) -> String {
    let mut s = format!(
        "- {} {} \"{}\"",
        e.r#ref,
        e.role,
        clean(&e.label, max_label)
    );
    if e.focused {
        s.push_str(" [focused]");
    }
    if e.selected {
        s.push_str(" [selected]");
    }
    if new {
        s.push_str(" +");
    }
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{ChangeEvent, Kind, Poll, PollState};
    use crate::tree::parse_tree;

    fn state_with_picker() -> ScreenState {
        let mut s = ScreenState::new();
        s.apply(&Poll {
            seq: 1,
            events: vec![ChangeEvent {
                seq: 1,
                t_ms: 2000,
                kind: Kind::WindowOpened,
                app: "Google Chrome".into(),
                title: "Who's using Chrome?".into(),
                bbox: None,
                area: 0.2,
                significance: 0.9,
                detail: String::new(),
            }],
            state: PollState {
                front_app: "Google Chrome".into(),
                window_title: "Who's using Chrome?".into(),
                ..PollState::default()
            },
        });
        s
    }

    #[test]
    fn the_chrome_profile_picker_block() {
        let els = parse_tree(
            "e1 Window \"Who's using Chrome?\" @0,0,800,600\n e2 Button \"Close\" @0,0,20,20\n e14 Button \"Varad\" @100,200,150,150\n e15 Button \"Guest\" @300,200,150,150\n e16 Button \"Add\" @500,200,150,150\n e17 StaticText \"Who's using Chrome?\" @0,0,5,5",
        );
        let r = render_block(
            &state_with_picker(),
            &els,
            "pick the varad profile",
            &BlockOpts::default(),
            &HashSet::new(),
        );
        assert!(
            r.text.starts_with("[screen]\napp: Google Chrome"),
            "{}",
            r.text
        );
        assert!(r
            .text
            .contains("new: window \"Who's using Chrome?\" (Google Chrome)"));
        assert!(r.text.contains("waiting: a window needs a choice"));
        assert!(r.text.contains("- e14 Button \"Varad\""));
        assert!(r.text.contains("- e15 Button \"Guest\""));
        assert!(!r.text.contains("StaticText"));
        assert_eq!(r.hidden, 0);
        assert!(r.tokens < 200);
    }

    #[test]
    fn the_budget_is_a_hard_cap_and_the_named_row_survives() {
        let mut t = String::new();
        for i in 0..400 {
            t.push_str(&format!(
                "e{} Row \"Contact number {i} | a long message preview that keeps going and going | 10:{:02}\" @0,{},300,60\n",
                i + 1,
                i % 60,
                i * 60
            ));
        }
        t.push_str("e999 Row \"Zelda Quill | see you | 09:00\" @0,5,300,60\n");
        let els = parse_tree(&t);
        let r = render_block(
            &state_with_picker(),
            &els,
            "open the chat named zelda",
            &BlockOpts::default(),
            &HashSet::new(),
        );
        assert!(r.tokens <= 1500, "{}", r.tokens);
        assert!(r.text.contains("Zelda Quill"), "named row must be kept");
        assert!(r.hidden > 100);
        assert!(r.text.contains("more hidden"));
        let small = BlockOpts {
            budget_tokens: 200,
            ..BlockOpts::default()
        };
        let r2 = render_block(
            &state_with_picker(),
            &els,
            "open zelda",
            &small,
            &HashSet::new(),
        );
        assert!(r2.tokens <= 200, "{}", r2.tokens);
    }

    #[test]
    fn labels_are_one_line_without_quotes_and_clipped() {
        assert_eq!(clean("a\n\"b\"   c", 20), "a 'b' c");
        assert_eq!(clean(&"x".repeat(100), 10), "xxxxxxx...");
    }

    #[test]
    fn new_elements_are_marked_after_a_first_block() {
        let els = parse_tree("e1 Button \"A\" @0,0,5,5\ne2 Button \"B\" @0,0,5,5");
        let st = state_with_picker();
        let first = render_block(&st, &els, "", &BlockOpts::default(), &HashSet::new());
        assert!(!first.text.contains(" +"));
        let known: HashSet<String> = ["Button|a".to_string()].into_iter().collect();
        let second = render_block(&st, &els, "", &BlockOpts::default(), &known);
        assert!(second.text.contains("e2 Button \"B\" +"));
        assert!(!second.text.contains("e1 Button \"A\" +"));
    }

    #[test]
    fn nothing_known_and_nothing_found_is_an_empty_block() {
        let r = render_block(
            &ScreenState::new(),
            &[],
            "click ok",
            &BlockOpts::default(),
            &HashSet::new(),
        );
        assert!(r.text.is_empty());
    }

    #[test]
    fn duplicates_and_unnamed_or_disabled_elements_are_dropped() {
        let els = parse_tree(
            "e1 Button \"OK\" @0,0,5,5\ne2 Button \"OK\" @0,0,5,5\ne3 Button @0,0,5,5\ne4 Button \"No\" @0,0,5,5 [disabled]",
        );
        let r = render_block(
            &state_with_picker(),
            &els,
            "",
            &BlockOpts::default(),
            &HashSet::new(),
        );
        assert_eq!(r.shown, 1);
    }
}

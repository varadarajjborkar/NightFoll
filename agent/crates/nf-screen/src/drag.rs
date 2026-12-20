//! "Drag X to Y", "move X onto Y", "drop it on Y": the two ends of a drag, as descriptions of
//! things on the screen. The agent plans `ui_drag` with a `screen:` ref for each end (the
//! grounder finds the start and the end), see `docs/design/pointer-grounding.md`.

/// One end of a drag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// A description of something on the screen ("the file report.pdf", "the trash").
    Desc(String),
    /// "it", "this", "that": what the last pointer action was about.
    Last,
}

/// A drag as said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DragIntent {
    /// What is picked up.
    pub from: End,
    /// Where it is dropped. For a relative target ("the volume slider to 75") the whole phrase,
    /// the same as `from`, which is the form the grounder and the planner were trained on.
    pub to: End,
    /// The target is an amount or a direction, not a thing: both ends carry the whole phrase.
    pub relative: bool,
}

const POLITE: &[&str] = &[
    "please",
    "can you",
    "could you",
    "would you",
    "will you",
    "i want you to",
    "i need you to",
    "go ahead and",
    "just",
    "now",
    "okay",
    "ok",
    "so",
    "and",
    "then",
    "hey",
    "uh",
    "um",
];

fn clean(text: &str) -> String {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let lower: String = chars
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            // a dot inside a word ("report.pdf") stays, a full stop does not
            let inside = c == '.'
                && i > 0
                && chars[i - 1].is_alphanumeric()
                && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric());
            if c.is_alphanumeric() || c == '%' || c == '\'' || c == '-' || inside {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut s = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let mut cut = false;
        for p in POLITE {
            if let Some(rest) = s.strip_prefix(&format!("{p} ")) {
                s = rest.to_string();
                cut = true;
            }
        }
        if !cut {
            break;
        }
    }
    s
}

fn is_last(s: &str) -> bool {
    matches!(
        s,
        "it" | "this" | "that" | "them" | "these" | "those" | "this one" | "that one"
    )
}

/// An amount or a direction rather than a thing: "75", "75 percent", "the middle", "max",
/// "the left", "halfway".
fn is_relative(s: &str) -> bool {
    let s = s
        .trim_start_matches("the ")
        .trim_start_matches("all the way ");
    let first = s.split_whitespace().next().unwrap_or("");
    first.chars().next().is_some_and(|c| c.is_ascii_digit())
        || matches!(
            first,
            "max"
                | "maximum"
                | "min"
                | "minimum"
                | "half"
                | "halfway"
                | "middle"
                | "center"
                | "centre"
                | "full"
                | "zero"
                | "left"
                | "right"
                | "top"
                | "bottom"
                | "up"
                | "down"
                | "end"
                | "start"
                | "beginning"
                | "one"
                | "two"
                | "three"
                | "four"
                | "five"
                | "ten"
                | "twenty"
                | "fifty"
                | "hundred"
        )
}

fn end(s: &str) -> Option<End> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    Some(if is_last(s) {
        End::Last
    } else {
        End::Desc(s.to_string())
    })
}

/// Split `rest` at the first of the separators that occurs, as ` sep `.
fn split_at_sep<'a>(rest: &'a str, seps: &[&str]) -> Option<(&'a str, &'a str)> {
    let mut best: Option<(usize, usize)> = None;
    for sep in seps {
        let pat = format!(" {sep} ");
        if let Some(i) = rest.find(&pat) {
            if best.is_none_or(|(b, _)| i < b) {
                best = Some((i, pat.len()));
            }
        }
    }
    best.map(|(i, n)| (&rest[..i], &rest[i + n..]))
}

/// Read a drag from what was said. `None` when it is not one.
pub fn parse_drag(text: &str) -> Option<DragIntent> {
    let s = clean(text);
    // keys held, a hold time or a path are the planner's: it knows the arguments for them
    if s.split_whitespace().any(|w| {
        matches!(
            w,
            "held"
                | "holding"
                | "hold"
                | "while"
                | "shift"
                | "option"
                | "alt"
                | "cmd"
                | "command"
                | "ctrl"
                | "control"
                | "slowly"
                | "slow"
                | "curve"
                | "path"
        )
    }) {
        return None;
    }
    let (verb, rest, seps): (&str, &str, &[&str]) = if let Some(r) = s
        .strip_prefix("drag and drop ")
        .or_else(|| s.strip_prefix("drag & drop "))
        .or_else(|| s.strip_prefix("drag n drop "))
    {
        (
            "drag",
            r,
            &["onto", "on to", "into", "over to", "to", "on", "in", "over"],
        )
    } else if let Some(r) = s.strip_prefix("drag ") {
        (
            "drag",
            r,
            &["onto", "on to", "into", "over to", "to", "on", "in", "over"],
        )
    } else if let Some(r) = s.strip_prefix("move ") {
        // plain "move X to Y" is for windows and the planner; a drag needs "onto"
        ("move", r, &["onto", "on to"])
    } else {
        let r = s.strip_prefix("drop ")?;
        ("drop", r, &["onto", "on to", "into", "on", "in", "over"])
    };
    let rest = rest.trim().trim_start_matches("from ").trim();
    let (a, b) = split_at_sep(rest, seps)?;
    let a = a.trim_start_matches("from ").trim();
    let b = b.trim();
    if verb == "move" && is_last(a) {
        return None;
    }
    let from = end(a)?;
    let to = end(b)?;
    if to == End::Last {
        return None;
    }
    let End::Desc(target) = &to else { return None };
    if verb != "drop" && is_relative(target) {
        // the whole phrase is the description of both ends, as the planner data has it
        let whole = End::Desc(rest.to_string());
        return Some(DragIntent {
            from: whole.clone(),
            to: whole,
            relative: true,
        });
    }
    Some(DragIntent {
        from,
        to,
        relative: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> End {
        End::Desc(s.into())
    }

    #[test]
    fn drag_x_to_y() {
        let i = parse_drag("Drag the file report.pdf to the trash.").unwrap();
        assert_eq!(
            (i.from, i.to, i.relative),
            (d("the file report.pdf"), d("the trash"), false)
        );
        let i = parse_drag("please drag the red card onto the blue column").unwrap();
        assert_eq!((i.from, i.to), (d("the red card"), d("the blue column")));
        let i = parse_drag("drag and drop the image into the folder").unwrap();
        assert_eq!((i.from, i.to), (d("the image"), d("the folder")));
        let i = parse_drag("could you drag from the slider knob to the end of the bar").unwrap();
        assert_eq!(i.from, d("the slider knob to the end of the bar"));
        assert!(i.relative);
        let i = parse_drag("drag from the red card to the done list").unwrap();
        assert_eq!((i.from, i.to), (d("the red card"), d("the done list")));
    }

    #[test]
    fn move_x_onto_y_and_drop_it_on_y() {
        let i = parse_drag("move the pawn onto e4").unwrap();
        assert_eq!((i.from, i.to), (d("the pawn"), d("e4")));
        let i = parse_drag("move the card on to the done list").unwrap();
        assert_eq!(i.to, d("the done list"));
        let i = parse_drag("drop it on the trash").unwrap();
        assert_eq!((i.from, i.to), (End::Last, d("the trash")));
        let i = parse_drag("drop that into the folder").unwrap();
        assert_eq!(i.from, End::Last);
        let i = parse_drag("drag it to the dock").unwrap();
        assert_eq!((i.from, i.to), (End::Last, d("the dock")));
    }

    #[test]
    fn an_amount_or_a_direction_carries_the_whole_phrase_at_both_ends() {
        for (t, whole) in [
            ("drag the volume slider to 75", "the volume slider to 75"),
            (
                "drag the brightness slider to 50 percent",
                "the brightness slider to 50 percent",
            ),
            ("drag the scrubber to the end", "the scrubber to the end"),
            (
                "drag the slider all the way to the left",
                "the slider all the way to the left",
            ),
            ("drag the knob to max", "the knob to max"),
        ] {
            let i = parse_drag(t).unwrap_or_else(|| panic!("{t}"));
            assert!(i.relative, "{t}");
            assert_eq!((i.from, i.to), (d(whole), d(whole)), "{t}");
        }
    }

    #[test]
    fn requests_that_are_not_drags_are_left_alone() {
        for t in [
            "move the window to the left",
            "move Safari to the other desktop",
            "move this tab to a new window",
            "move it onto",
            "move it onto the trash",
            "drag",
            "drag the file",
            "drag the slider handle to the right with option held",
            "drag the file to the folder while holding shift",
            "drop the bass",
            "drop it",
            "drop it on",
            "open the trash",
            "move pawn e2 to e4",
            "",
        ] {
            assert_eq!(parse_drag(t), None, "{t:?}");
        }
    }
}

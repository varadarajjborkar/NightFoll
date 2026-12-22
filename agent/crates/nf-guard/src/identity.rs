//! Identity check right before a coordinate click: the element under the point must still be the
//! thing that was named. The screen can change between the grounder's answer and the click (a page
//! that was loading, a popover). A label that fits several controls is ambiguous: ask, never guess.

use nf_screen::{element_at, label_fit, Element};

/// Minimum label fit, 0 to 100, for an element to count as the named thing.
pub const FIT: u32 = 60;

/// The verdict for one click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// The element under the point is the named one (its ref).
    Match(String),
    /// Something else is under the point and exactly one element matches: use this ref instead.
    Snap(String),
    /// Something else is under the point and several elements match: ask.
    Ambiguous(Vec<String>),
    /// Something else is under the point and nothing in view matches: abstain (do not click).
    Wrong(String),
    /// Nothing to compare (no element has a frame under the point, or no usable description).
    Unknown,
}

/// Compare the point with what is there now. `desc` is the label the user named. A point in empty
/// space or in an element with no label is `Unknown`: the grounder's own check stands.
pub fn check(desc: &str, x: f64, y: f64, els: &[Element]) -> Identity {
    if desc.trim().is_empty() || els.is_empty() {
        return Identity::Unknown;
    }
    let Some(under) = element_at(els, x, y) else {
        return Identity::Unknown;
    };
    if label_fit(desc, under) >= FIT {
        return Identity::Match(under.r#ref.clone());
    }
    // Only another labelled control under the point is a mismatch. A container, a text run or an
    // image around the target is not a different thing the click would hit.
    if !under.is_actionable()
        || matches!(
            under.role.as_str(),
            "Window"
                | "Group"
                | "ScrollArea"
                | "List"
                | "Table"
                | "Outline"
                | "SplitGroup"
                | "WebArea"
        )
    {
        return Identity::Unknown;
    }
    let mut better: Vec<&Element> = els
        .iter()
        .filter(|e| e.is_actionable() && label_fit(desc, e) >= FIT)
        .collect();
    better.sort_by_key(|e| e.index);
    match better.len() {
        0 => Identity::Wrong(under.label.clone()),
        1 => Identity::Snap(better[0].r#ref.clone()),
        _ => Identity::Ambiguous(better.iter().map(|e| e.r#ref.clone()).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    fn els() -> Vec<Element> {
        parse_tree(
            "e1 Window \"Settings\" @0,0,800,600\n\
             e2 Button \"Save\" @100,100,80,30\n\
             e3 Button \"Cancel\" @200,100,80,30\n\
             e4 Link \"Privacy policy\" @100,300,120,20\n\
             e5 Link \"Privacy settings\" @100,330,120,20",
        )
    }

    #[test]
    fn the_named_element_under_the_point_matches() {
        assert_eq!(
            check("save", 120.0, 110.0, &els()),
            Identity::Match("e2".into())
        );
    }

    #[test]
    fn another_element_under_the_point_snaps_to_the_only_one_that_matches() {
        assert_eq!(
            check("save", 220.0, 110.0, &els()),
            Identity::Snap("e2".into())
        );
    }

    #[test]
    fn two_matches_are_a_question() {
        assert_eq!(
            check("privacy", 220.0, 110.0, &els()),
            Identity::Ambiguous(vec!["e4".into(), "e5".into()])
        );
    }

    #[test]
    fn nothing_that_matches_means_do_not_click() {
        assert_eq!(
            check("delete account", 220.0, 110.0, &els()),
            Identity::Wrong("Cancel".into())
        );
    }

    #[test]
    fn a_container_or_empty_space_is_not_a_mismatch() {
        assert_eq!(check("save", 500.0, 500.0, &els()), Identity::Unknown);
        assert_eq!(check("save", 5.0, 5.0, &els()), Identity::Unknown);
        assert_eq!(check("", 120.0, 110.0, &els()), Identity::Unknown);
        let text = parse_tree("e1 Text \"Welcome\" @0,0,100,30\n e2 Link \"Docs\" @200,0,100,30");
        assert_eq!(check("docs", 50.0, 10.0, &text), Identity::Unknown);
    }
}

//! "The delete button for Paint budget", "the remove icon in the row of X": the control of a row,
//! never the row itself. The row is found by its name, the control by what it does among the
//! buttons on the row's own line.

use crate::Element;

/// Words that mean the same control.
const SAME: &[&[&str]] = &[
    &["delete", "remove", "trash", "bin"],
    &["edit", "rename", "pencil"],
    &["pin", "unpin"],
    &["more", "options", "actions", "menu"],
    &["close", "dismiss", "cross"],
    &["like", "heart"],
    &["star", "favourite", "favorite"],
    &["download"],
    &["share"],
    &["play"],
    &["archive"],
    &["reply"],
];

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The ref of the button the request names on the line of the row it names. `None` unless both
/// are said, the screen shows them and one button answers.
pub fn row_button(request: &str, els: &[Element]) -> Option<String> {
    let said = words(request);
    if !said.iter().any(|w| matches!(w.as_str(), "button" | "icon")) {
        return None;
    }
    let group = SAME
        .iter()
        .find(|g| said.iter().any(|w| g.contains(&w.as_str())))?;
    // The longest row name the request holds.
    let row = els
        .iter()
        .filter(|e| {
            matches!(e.role.as_str(), "Row" | "Cell" | "ListItem" | "Button") && e.frame.is_some()
        })
        .filter_map(|e| {
            let name = words(e.lead());
            (!name.is_empty()
                && !name.iter().all(|w| group.contains(&w.as_str()))
                && said.windows(name.len()).any(|w| w == name.as_slice()))
            .then_some((name.len(), e))
        })
        .max_by_key(|(n, _)| *n)?
        .1;
    let (rx, ry, rw, rh) = row.frame?;
    let hits: Vec<&Element> = els
        .iter()
        .filter(|e| e.role == "Button" && e.enabled && e.r#ref != row.r#ref)
        .filter(|e| words(&e.label).iter().any(|w| group.contains(&w.as_str())))
        .filter(|e| {
            e.frame.is_some_and(|(x, y, w, h)| {
                let cy = y + h / 2;
                // on the row's line, or a small control inside its card
                cy >= ry && cy <= ry + rh && (x + w / 2) >= rx && w * h <= rw * rh
            })
        })
        .collect();
    match hits.as_slice() {
        [one] => Some(one.r#ref.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    #[test]
    fn the_button_of_the_named_row() {
        let els = parse_tree(
            "e1 Row \"Trail map\" @280,520,700,50\ne2 Button \"Pin\" @1000,525,40,40\n\
             e3 Button \"Delete\" @1060,525,40,40\ne4 Row \"Paint budget\" @280,582,700,50\n\
             e5 Button \"Pin\" @1000,587,40,40\ne6 Button \"Delete\" @1060,587,40,40",
        );
        for (said, want) in [
            ("hit the remove icon in the row of Paint budget", "e6"),
            ("select the remove icon for Trail map", "e3"),
            ("press the delete button for paint budget", "e6"),
            ("tap the pin button next to Trail map", "e2"),
        ] {
            assert_eq!(row_button(said, &els).as_deref(), Some(want), "{said}");
        }
        for said in [
            "delete Paint budget",
            "click Paint budget",
            "press the delete button",
            "the delete button for Soil report",
        ] {
            assert_eq!(row_button(said, &els), None, "{said}");
        }
    }
}

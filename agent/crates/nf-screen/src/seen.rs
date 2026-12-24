//! What a person counts on the screen: the things that are in view now, not those scrolled away and
//! not one of which only a sliver is left at the edge. "The second video" after scrolling is the
//! second one that can be seen.

use crate::tree::Element;

type Frame = (i64, i64, i64, i64);

/// Of things that are alike, which ones are seen well enough to be counted. One is not when it is
/// cut by the edge of the page or list it stands in and less than half of its usual height is left.
pub fn seen_well(items: &[Frame], els: &[Element]) -> Vec<bool> {
    let edges: Vec<Frame> = els
        .iter()
        .filter(|e| {
            matches!(
                e.role.as_str(),
                "WebArea" | "ScrollArea" | "Outline" | "Table" | "List" | "Window"
            )
        })
        .filter_map(|e| e.frame)
        .collect();
    let at_edge = |f: &Frame| {
        edges.iter().any(|a| {
            a.3 > f.3 * 3
                && ((a.1 - f.1).abs() <= 1 || (a.1 + a.3 - f.1 - f.3).abs() <= 1)
                && f.0 + f.2 > a.0
                && f.0 < a.0 + a.2
        })
    };
    let mut whole: Vec<i64> = items.iter().filter(|f| !at_edge(f)).map(|f| f.3).collect();
    whole.sort_unstable();
    let Some(usual) = whole.get(whole.len() / 2).copied() else {
        return vec![true; items.len()];
    };
    items
        .iter()
        .map(|f| !at_edge(f) || f.3 * 2 >= usual)
        .collect()
}

/// The elements of a list that are seen well enough to be counted.
pub fn counted<'a>(items: Vec<&'a Element>, els: &[Element]) -> Vec<&'a Element> {
    let frames: Vec<Frame> = items.iter().map(|e| e.frame.unwrap_or_default()).collect();
    let seen = seen_well(&frames, els);
    items
        .into_iter()
        .zip(seen)
        .filter_map(|(e, s)| s.then_some(e))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    #[test]
    fn a_sliver_at_the_edge_is_not_counted() {
        let els = parse_tree(
            "e1 WebArea \"v\" @0,100,1200,700\n\
             \x20 e2 Link \"Gone\" @40,100,360,22\n\
             \x20 e3 Link \"One\" @40,140,360,200\n\
             \x20 e4 Link \"Two\" @40,360,360,200\n\
             \x20 e5 Link \"Three\" @40,580,360,200\n\
             \x20 e6 Link \"Next\" @40,795,360,5",
        );
        let c = counted(els[1..].iter().collect(), &els);
        let r: Vec<&str> = c.iter().map(|e| e.r#ref.as_str()).collect();
        assert_eq!(r, ["e3", "e4", "e5"]);
        // Most of it is in view: a person counts it.
        let half = parse_tree(
            "e1 WebArea \"v\" @0,100,1200,700\n\
             \x20 e2 Link \"Most\" @40,100,360,130\n\
             \x20 e3 Link \"One\" @40,250,360,200\n\
             \x20 e4 Link \"Two\" @40,470,360,200",
        );
        assert_eq!(counted(half[1..].iter().collect(), &half).len(), 3);
    }
}

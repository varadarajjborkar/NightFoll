//! The scrollable panes of a window, found from the accessibility tree by role and position, for
//! "scroll up the chats" against "scroll up the conversation" in any split-view app (a chat app, a
//! mail client, System Settings, a file manager). The words give a place (the list beside the
//! content, or the content); this picks the pane of that place on the screen. No app is named.

use crate::tree::Element;

/// A frame `x, y, w, h`.
type Frame = (i64, i64, i64, i64);
/// A pane element and its frame.
type Pane<'a> = (&'a Element, Frame);

/// Which pane the words mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The list beside the content (leftmost pane).
    List,
    /// The content (the largest pane, the rightmost when sizes are close).
    Main,
}

const PANE_ROLES: &[&str] = &[
    "ScrollArea",
    "List",
    "Table",
    "Outline",
    "Browser",
    "Collection",
];
const MIN_SIDE: i64 = 120;

fn area(f: Frame) -> i64 {
    f.2.max(0) * f.3.max(0)
}

fn inside(inner: Frame, outer: Frame) -> bool {
    inner.0 >= outer.0 - 2
        && inner.1 >= outer.1 - 2
        && inner.0 + inner.2 <= outer.0 + outer.2 + 2
        && inner.1 + inner.3 <= outer.1 + outer.3 + 2
}

/// The panes of the window: scroll containers of a usable size, a wrapper dropped in favour of the
/// pane it wraps, and a container that holds two or more other panes dropped in favour of them.
pub fn panes_of(els: &[Element]) -> Vec<Pane<'_>> {
    let cands: Vec<Pane<'_>> = els
        .iter()
        .filter(|e| PANE_ROLES.contains(&e.role.as_str()) && e.enabled)
        .filter_map(|e| e.frame.map(|f| (e, f)))
        .filter(|(_, f)| f.2 >= MIN_SIDE && f.3 >= MIN_SIDE)
        .collect();
    let mut keep: Vec<Pane<'_>> = Vec::new();
    for (i, (e, f)) in cands.iter().enumerate() {
        // The same pane wrapped twice (a scroll area around its list): keep the first of them.
        let twin = cands.iter().enumerate().any(|(j, (_, g))| {
            j < i && inside(*f, *g) && inside(*g, *f)
                || (j < i && inside(*f, *g) && area(*f) * 100 >= area(*g) * 85)
        });
        // A container of two or more other panes.
        let holds = cands
            .iter()
            .enumerate()
            .filter(|(j, (_, g))| *j != i && inside(*g, *f) && area(*g) < area(*f))
            .count();
        if !twin && holds < 2 {
            keep.push((*e, *f));
        }
    }
    keep
}

/// The centre of the pane at `place`, when the window has one.
pub fn pick_pane(els: &[Element], place: Place) -> Option<(i64, i64)> {
    let panes = panes_of(els);
    let centre = |f: Frame| (f.0 + f.2 / 2, f.1 + f.3 / 2);
    match panes.len() {
        0 => None,
        1 => Some(centre(panes[0].1)),
        _ => {
            let by_x =
                |a: &&Pane<'_>, b: &&Pane<'_>| (a.1 .0 + a.1 .2 / 2).cmp(&(b.1 .0 + b.1 .2 / 2));
            match place {
                Place::List => panes.iter().min_by(by_x).map(|p| centre(p.1)),
                Place::Main => {
                    // The content is among the big panes; the rightmost of those.
                    let biggest = panes.iter().map(|p| area(p.1)).max().unwrap_or(0);
                    panes
                        .iter()
                        .filter(|p| area(p.1) * 100 >= biggest * 40)
                        .max_by(by_x)
                        .map(|p| centre(p.1))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    fn at(tree: &str, place: Place) -> Option<(i64, i64)> {
        pick_pane(&parse_tree(tree), place)
    }

    // A chat app: the chat list on the left, the conversation on the right.
    const CHAT: &str = r#"e1 Window "Chat" @0,0,1200,800
 e2 SplitGroup "" @0,0,1200,800
  e3 ScrollArea "" @0,50,380,750
   e4 List "Chats" @0,50,380,750
    e5 Row "Alice" @0,50,380,70
  e6 ScrollArea "" @380,50,820,650
   e7 List "Messages" @380,50,820,650
    e8 Row "hi" @380,60,820,40
  e9 TextArea "" @380,700,820,100"#;

    #[test]
    fn the_list_is_the_leftmost_pane_and_the_content_the_big_one() {
        assert_eq!(at(CHAT, Place::List), Some((190, 425)));
        assert_eq!(at(CHAT, Place::Main), Some((790, 375)));
    }

    // A mail client with three panes, and System Settings with a sidebar and a detail pane.
    #[test]
    fn three_panes_and_other_apps_work_the_same_way() {
        let mail = r#"e1 Window "Mail" @0,0,1400,900
 e2 ScrollArea "" @0,40,220,860
  e3 Outline "Mailboxes" @0,40,220,860
 e4 ScrollArea "" @220,40,400,860
  e5 Table "Messages" @220,40,400,860
 e6 ScrollArea "" @620,40,780,860
  e7 WebArea "Body" @620,40,780,860"#;
        assert_eq!(at(mail, Place::List), Some((110, 470)));
        assert_eq!(at(mail, Place::Main), Some((1010, 470)));
        let settings = r#"e1 Window "Wi-Fi" @100,50,900,700
 e2 List "Sidebar" @100,80,230,600
  e3 Row "Wi-Fi" @110,100,210,30
 e6 ScrollArea "" @340,80,650,660
  e8 StaticText "Known Networks" @360,300,200,20"#;
        assert_eq!(at(settings, Place::List), Some((215, 380)));
        assert_eq!(at(settings, Place::Main), Some((665, 410)));
    }

    #[test]
    fn one_pane_is_the_pane_and_a_wrapper_of_two_is_not_a_pane() {
        let one = r#"e1 Window "Doc" @0,0,800,600
 e2 ScrollArea "" @0,30,800,570"#;
        assert_eq!(at(one, Place::List), Some((400, 315)));
        // A full-window scroll area that holds both panes is dropped for the panes.
        let wrapped = r#"e1 Window "x" @0,0,1000,700
 e2 ScrollArea "" @0,0,1000,700
  e3 List "a" @0,0,300,700
  e4 List "b" @300,0,700,700"#;
        assert_eq!(at(wrapped, Place::List), Some((150, 350)));
        assert_eq!(at(wrapped, Place::Main), Some((650, 350)));
        assert_eq!(at("e1 Window \"x\" @0,0,100,100", Place::Main), None);
    }
}

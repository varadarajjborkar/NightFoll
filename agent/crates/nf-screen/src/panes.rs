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

/// Where to scroll when the request names a side of the window ("on the right", "the left
/// panel"): the middle of the outermost pane on that side, or of that third of the window when
/// the tree shows no panes there.
pub fn side_point(request: &str, els: &[Element]) -> Option<(i64, i64)> {
    let w: Vec<String> = request
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    // "scroll left" is a direction; "on the left", "the right panel" are places
    let named = |side: &str| {
        w.iter().enumerate().any(|(i, x)| {
            let before = i.checked_sub(1).map(|j| w[j].as_str());
            let after = w.get(i + 1).map(String::as_str);
            x == side
                && (matches!(before, Some("the" | "on" | "your" | "my"))
                    || matches!(after, Some("side" | "panel" | "pane" | "half" | "part")))
        })
    };
    // the last side said wins ("on the left, no, on the right")
    let at = |side: &str| w.iter().rposition(|x| x == side);
    let right = match (named("left"), named("right")) {
        (false, false) => return None,
        (true, false) => false,
        (false, true) => true,
        (true, true) => at("right") > at("left"),
    };
    let win = els
        .iter()
        .filter(|e| e.role == "Window")
        .filter_map(|e| e.frame)
        .max_by_key(|f| area(*f))?;
    let mid = win.0 + win.2 / 2;
    let centre = |f: Frame| (f.0 + f.2 / 2, f.1 + f.3 / 2);
    let pane = panes_of(els).into_iter().map(|p| centre(p.1)).filter(|c| {
        if right {
            c.0 > mid
        } else {
            c.0 < mid
        }
    });
    let found = if right {
        pane.max_by_key(|c| c.0)
    } else {
        pane.min_by_key(|c| c.0)
    };
    let sixth = win.2 / 6;
    Some(found.unwrap_or((
        if right {
            win.0 + win.2 - sixth
        } else {
            win.0 + sixth
        },
        win.1 + win.3 / 2,
    )))
}

/// The centre of the one pane whose title the request says, by sound if not by letter ("scroll up
/// for the cloud code session" is the pane titled "Claude Code"). `None` when no pane or more
/// than one answers.
pub fn named_pane(request: &str, els: &[Element]) -> Option<(i64, i64)> {
    let words = |s: &str| -> Vec<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let said = words(request);
    let close = |want: &str, got: &str| {
        let allowed = match want.len() {
            0..=3 => 0,
            4 => 1,
            _ => 2,
        };
        nf_fuzzy::levenshtein(want, got) <= allowed
    };
    let mut hits = panes_of(els).into_iter().filter(|(e, _)| {
        let title = words(&e.label);
        // One short word ("Web", "All") is too weak to be a title somebody named.
        title.iter().map(String::len).sum::<usize>() >= 4
            && title.iter().all(|t| said.iter().any(|w| close(t, w)))
    });
    let (_, f) = hits.next()?;
    hits.next()
        .is_none()
        .then_some((f.0 + f.2 / 2, f.1 + f.3 / 2))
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

    #[test]
    fn a_pane_is_found_by_its_title_as_heard() {
        let els = parse_tree(
            "e1 Window \"Code\" @0,0,1200,800\ne2 ScrollArea \"Explorer\" @0,50,200,700\ne3 ScrollArea \"Editor\" @200,50,500,700\ne4 ScrollArea \"Claude Code\" @700,50,500,700",
        );
        for r in [
            "scroll up for Claude Code",
            "could you scroll up for the cloud code session which is running here",
        ] {
            assert_eq!(named_pane(r, &els), Some((950, 400)), "{r}");
        }
        assert_eq!(
            named_pane("scroll the explorer down", &els),
            Some((100, 400))
        );
        assert_eq!(named_pane("scroll down", &els), None);
        assert_eq!(named_pane("scroll the code down", &els), None);
    }

    #[test]
    fn a_named_side_is_where_the_scroll_goes() {
        let els = parse_tree(
            "e1 Window \"Editor\" @0,0,1200,800\ne2 ScrollArea \"\" @0,50,200,700\ne3 ScrollArea \"\" @800,50,400,700",
        );
        for r in [
            "scroll up, it is on the right",
            "scroll the right panel up",
            "not on the left, on the right",
        ] {
            assert_eq!(side_point(r, &els), Some((1000, 400)), "{r}");
        }
        assert_eq!(
            side_point("scroll down on the left side", &els),
            Some((100, 400))
        );
        assert_eq!(side_point("scroll left", &els), None);
        assert_eq!(side_point("scroll down right now", &els), None);
        let bare = parse_tree("e1 Window \"Editor\" @0,0,1200,800");
        assert_eq!(
            side_point("scroll up on the right", &bare),
            Some((1000, 400))
        );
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

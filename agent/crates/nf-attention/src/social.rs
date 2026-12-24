//! Social actions on the video or post in view: like, open and close the comments, save, share.
//!
//! The control is looked for in the attended window's accessibility elements; when there are
//! several (a feed holds a like button per post) the one nearest the middle of the window is the
//! one in view. Each action has a way to check itself afterwards (button state, panel open or
//! closed) and a grounder description for pages whose controls the tree does not expose.

use crate::model::{Rect, WindowView};
use nf_screen::{like_label_state, Element};

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Social {
    /// Like (or unlike) the item in view.
    Like {
        /// Remove the like.
        unlike: bool,
    },
    /// Open the comments.
    OpenComments,
    /// Close the comments panel.
    CloseComments,
    /// Save or bookmark (or remove from saved).
    Save {
        /// Remove from saved.
        undo: bool,
    },
    /// Open the share sheet (nothing is sent).
    Share,
}

const LEAD: &[&str] = &[
    "hey", "ok", "okay", "so", "please", "could", "can", "would", "you", "just", "also", "and",
    "then", "uh", "um", "now", "again", "yo", "kindly", "oh", "well", "actually", "but", "yeah",
    "mean", "i", "will",
];

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Read a social request. Likes go through [`nf_screen::parse_like`].
pub fn parse_social(text: &str) -> Option<Social> {
    if let Some(l) = nf_screen::parse_like(text) {
        return Some(Social::Like { unlike: l.unlike });
    }
    let t = tokens(text);
    let mut i = 0;
    while i < t.len() && LEAD.contains(&t[i].as_str()) {
        i += 1;
    }
    let rest = &t[i..];
    if rest.is_empty() || rest.len() > 10 {
        return None;
    }
    let verb = rest[0].as_str();
    let obj = &rest[1..];
    let has = |ws: &[&str]| obj.iter().any(|w| ws.contains(&w.as_str()));
    let comments = has(&["comments", "comment", "replies"]);
    let item = |o: &[String]| {
        !o.is_empty()
            && o.iter().all(|w| {
                matches!(
                    w.as_str(),
                    "this"
                        | "it"
                        | "that"
                        | "the"
                        | "video"
                        | "post"
                        | "reel"
                        | "short"
                        | "clip"
                        | "photo"
                        | "picture"
                        | "tweet"
                        | "one"
                        | "for"
                        | "me"
                        | "to"
                        | "my"
                        | "bookmarks"
                        | "bookmark"
                        | "saved"
                        | "on"
                        | "instagram"
                        | "youtube"
                        | "story"
                        | "shorts"
                        | "reels"
                )
            })
    };
    match verb {
        "open" | "show" | "see" | "read" | "view" | "display" | "expand" if comments => {
            Some(Social::OpenComments)
        }
        "comments" | "comment" if rest.len() <= 3 => Some(Social::OpenComments),
        "close" | "hide" | "dismiss" | "collapse" | "exit" if comments => {
            Some(Social::CloseComments)
        }
        "save" | "bookmark" if item(obj) => Some(Social::Save { undo: false }),
        "unsave" | "unbookmark" if item(obj) => Some(Social::Save { undo: true }),
        "remove" if has(&["saved", "bookmarks", "bookmark"]) => Some(Social::Save { undo: true }),
        "share" if item(obj) => Some(Social::Share),
        _ => None,
    }
}

/// How a step finds its target.
#[derive(Debug, Clone, PartialEq)]
pub enum SocialStep {
    /// Click this accessibility ref.
    Click {
        /// Ref.
        r#ref: String,
        /// Its label.
        label: String,
    },
    /// Press a key in the window.
    Key(&'static str),
    /// Find it with the grounder (a `screen:` description) on the attended window.
    Ground(String),
}

/// What to check afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verify {
    /// The like button is on (true) or off (false).
    Like(bool),
    /// The comments panel is open (true) or closed (false).
    Comments(bool),
    /// The save button is on or off.
    Save(bool),
    /// Nothing to read back.
    Nothing,
}

/// The plan for one social action.
#[derive(Debug, Clone, PartialEq)]
pub struct SocialPlan {
    /// Moves to try in order; each is checked with `verify` before the next is tried.
    pub steps: Vec<SocialStep>,
    /// The check.
    pub verify: Verify,
    /// Set when there is nothing to do: the answer.
    pub done: Option<String>,
}

fn lead_l(e: &Element) -> String {
    e.lead().to_lowercase()
}

fn pressable(e: &Element) -> bool {
    e.enabled
        && e.frame.is_none_or(|f| f.2 > 0 && f.3 > 0)
        && matches!(
            e.role.as_str(),
            "Button"
                | "Link"
                | "ToolbarButton"
                | "Image"
                | "CheckBox"
                | "Switch"
                | "Group"
                | "Hyperlink"
                | "ToggleButton"
        )
}

/// Of several candidates, the one in view: inside the window and nearest its middle.
fn in_view<'a>(win: &Rect, cands: Vec<&'a Element>) -> Option<&'a Element> {
    let (cx, cy) = win.center();
    cands
        .into_iter()
        .filter(|e| match e.frame {
            Some((x, y, w, h)) => {
                let r = Rect {
                    x: x as f64,
                    y: y as f64,
                    w: w as f64,
                    h: h as f64,
                };
                r.area() > 0.0 && r.overlap(win) >= r.area() * 0.5
            }
            None => true,
        })
        .min_by(|a, b| {
            let d = |e: &Element| match e.frame {
                Some((x, y, w, h)) => {
                    let (ex, ey) = (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0);
                    (ex - cx).powi(2) + (ey - cy).powi(2)
                }
                None => f64::MAX,
            };
            d(a).total_cmp(&d(b))
        })
}

fn pick(w: &WindowView, f: impl Fn(&Element) -> bool) -> Option<&Element> {
    in_view(
        &w.bounds,
        w.elements.iter().filter(|e| pressable(e) && f(e)).collect(),
    )
}

fn is_comments_button(l: &str) -> bool {
    if l.contains("add a comment")
        || l.contains("add comment")
        || l.contains("write a comment")
        || l.contains("turned off")
        || l.starts_with("close")
        || l.starts_with("hide")
    {
        return false;
    }
    l.contains("comment")
        || l.starts_with("repl")
        || l.split_once(' ').is_some_and(|(n, r)| {
            n.chars()
                .all(|c| c.is_ascii_digit() || c == ',' || c == '.' || c == 'k' || c == 'm')
                && r.starts_with("repl")
        })
}

fn is_close_button(l: &str) -> bool {
    matches!(
        l,
        "close"
            | "close comments"
            | "close panel"
            | "close dialog"
            | "dismiss"
            | "hide comments"
            | "close comment section"
    ) || (l.starts_with("close") && l.contains("comment"))
}

/// Whether a comments panel is open in the window.
pub fn comments_open(w: &WindowView) -> bool {
    w.elements.iter().any(|e| {
        let l = lead_l(e);
        (e.is_text_input()
            && (l.contains("add a comment")
                || l.contains("add comment")
                || l.contains("write a comment")
                || l.contains("add a reply")
                || l.contains("leave a comment")))
            || (matches!(e.role.as_str(), "StaticText" | "Heading" | "Group" | "Text")
                && (l == "comments" || l.starts_with("comments ")))
            || (e.is_text_input() && l.starts_with("comment"))
    })
}

/// The like button in view and whether it is on.
pub fn like_in_view(w: &WindowView) -> Option<(&Element, bool)> {
    let e = pick(w, |e| like_label_state(e.lead()).is_some())?;
    let mut on = like_label_state(e.lead()).unwrap_or(false);
    if e.selected
        || e.checked
        || matches!(
            e.value.to_lowercase().as_str(),
            "1" | "true" | "on" | "pressed"
        )
    {
        on = true;
    }
    Some((e, on))
}

/// The save button in view and whether it is on.
pub fn save_in_view(w: &WindowView) -> Option<(&Element, bool)> {
    let state = |l: &str| -> Option<bool> {
        if l.starts_with("unsave")
            || l.starts_with("remove from saved")
            || l.starts_with("remove bookmark")
            || l.starts_with("saved")
            || l.starts_with("bookmarked")
            || l == "remove"
        {
            Some(true)
        } else if l == "save"
            || l.starts_with("save this")
            || l.starts_with("save post")
            || l == "bookmark"
            || l.starts_with("add bookmark")
            || l.starts_with("save to")
        {
            Some(false)
        } else {
            None
        }
    };
    let e = pick(w, |e| state(&lead_l(e)).is_some())?;
    let mut on = state(&lead_l(e)).unwrap_or(false);
    if e.selected {
        on = true;
    }
    Some((e, on))
}

fn click_of(e: &Element) -> SocialStep {
    SocialStep::Click {
        r#ref: e.r#ref.clone(),
        label: e.label.clone(),
    }
}

/// Plan a social action on the attended window `w`. `read` is false when no tree could be read
/// (then only the grounder can find anything).
pub fn plan_social(s: Social, w: &WindowView) -> SocialPlan {
    let app = &w.app;
    let ground =
        |what: &str| SocialStep::Ground(format!("{what} of the video or post in view in {app}"));
    let tree = !w.elements.is_empty();
    match s {
        Social::Like { unlike } => {
            let want = !unlike;
            match like_in_view(w) {
                Some((_, on)) if on == want => SocialPlan {
                    steps: vec![],
                    verify: Verify::Nothing,
                    done: Some(if want {
                        "It is already liked, so I left it.".into()
                    } else {
                        "It is not liked, so I left it.".into()
                    }),
                },
                Some((e, _)) => SocialPlan {
                    steps: vec![
                        click_of(e),
                        ground("the like button (a heart or a thumbs up)"),
                    ],
                    verify: Verify::Like(want),
                    done: None,
                },
                None if unlike && tree => SocialPlan {
                    steps: vec![],
                    verify: Verify::Nothing,
                    done: Some("I do not see a like button to undo.".into()),
                },
                None => SocialPlan {
                    steps: vec![ground("the like button (a heart or a thumbs up)")],
                    verify: Verify::Like(want),
                    done: None,
                },
            }
        }
        Social::OpenComments => {
            if comments_open(w) {
                return SocialPlan {
                    steps: vec![],
                    verify: Verify::Nothing,
                    done: Some("The comments are already open.".into()),
                };
            }
            let mut steps = Vec::new();
            if let Some(e) = pick(w, |e| is_comments_button(&lead_l(e))) {
                steps.push(click_of(e));
            }
            steps.push(ground("the comments button (a speech bubble)"));
            SocialPlan {
                steps,
                verify: Verify::Comments(true),
                done: None,
            }
        }
        Social::CloseComments => {
            if tree && !comments_open(w) {
                return SocialPlan {
                    steps: vec![],
                    verify: Verify::Nothing,
                    done: Some("The comments are already closed.".into()),
                };
            }
            let mut steps = Vec::new();
            if let Some(e) = pick(w, |e| is_close_button(&lead_l(e))) {
                steps.push(click_of(e));
            }
            steps.push(SocialStep::Key("esc"));
            steps.push(SocialStep::Ground(format!(
                "the close button (an X) of the comments panel in {app}"
            )));
            SocialPlan {
                steps,
                verify: Verify::Comments(false),
                done: None,
            }
        }
        Social::Save { undo } => {
            let want = !undo;
            match save_in_view(w) {
                Some((_, on)) if on == want => SocialPlan {
                    steps: vec![],
                    verify: Verify::Nothing,
                    done: Some(if want {
                        "It is already saved, so I left it.".into()
                    } else {
                        "It is not saved, so I left it.".into()
                    }),
                },
                Some((e, _)) => SocialPlan {
                    steps: vec![click_of(e), ground("the save (bookmark) button")],
                    verify: Verify::Save(want),
                    done: None,
                },
                None => SocialPlan {
                    steps: vec![ground("the save (bookmark) button")],
                    verify: Verify::Save(want),
                    done: None,
                },
            }
        }
        Social::Share => {
            let mut steps = Vec::new();
            if let Some(e) = pick(w, |e| {
                let l = lead_l(e);
                l == "share"
                    || l.starts_with("share this")
                    || l.starts_with("share post")
                    || l.starts_with("send this")
            }) {
                steps.push(click_of(e));
            } else {
                steps.push(ground("the share button (an arrow)"));
            }
            SocialPlan {
                steps,
                verify: Verify::Nothing,
                done: None,
            }
        }
    }
}

/// Whether the check passes on the window as read after the action. `None`: it cannot be told
/// (no tree).
pub fn verified(v: Verify, after: &WindowView) -> Option<bool> {
    if after.elements.is_empty() {
        return None;
    }
    match v {
        Verify::Like(want) => like_in_view(after).map(|(_, on)| on == want),
        Verify::Save(want) => save_in_view(after).map(|(_, on)| on == want),
        Verify::Comments(want) => Some(comments_open(after) == want),
        Verify::Nothing => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    fn win(tree: &str) -> WindowView {
        WindowView {
            app: "Google Chrome".into(),
            title: "YouTube".into(),
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                w: 1000.0,
                h: 800.0,
            },
            visible: 1.0,
            elements: parse_tree(tree),
            ..WindowView::default()
        }
    }

    #[test]
    fn requests_are_read() {
        for (t, s) in [
            ("like this", Some(Social::Like { unlike: false })),
            ("unlike this video", Some(Social::Like { unlike: true })),
            ("open the comments", Some(Social::OpenComments)),
            ("Could you show comments?", Some(Social::OpenComments)),
            ("comments", Some(Social::OpenComments)),
            ("close the comments", Some(Social::CloseComments)),
            (
                "please close the comment section",
                Some(Social::CloseComments),
            ),
            ("hide comments", Some(Social::CloseComments)),
            ("save this", Some(Social::Save { undo: false })),
            ("save this reel", Some(Social::Save { undo: false })),
            ("unsave this post", Some(Social::Save { undo: true })),
            ("share this", Some(Social::Share)),
            ("share it", Some(Social::Share)),
            ("save the file", None),
            ("close the tab", None),
            ("open the window", None),
            ("share my screen with priya", None),
        ] {
            assert_eq!(parse_social(t), s, "{t}");
        }
    }

    // A feed: three posts, a like button each; the one in view is the middle one.
    const FEED: &str = "\
e1 Button \"Like\" @40,-300,40,40\n\
e2 Button \"Comment\" @100,-300,40,40\n\
e3 Button \"Like\" @40,380,40,40\n\
e4 Button \"Comment\" @100,380,40,40\n\
e5 Button \"Share\" @160,380,40,40\n\
e6 Button \"Save\" @220,380,40,40\n\
e7 Button \"Like\" @40,1200,40,40\n\
e8 Button \"Comment\" @100,1200,40,40";

    #[test]
    fn the_item_in_view_is_used_not_the_first_match() {
        let w = win(FEED);
        let like = plan_social(Social::Like { unlike: false }, &w);
        assert!(
            matches!(&like.steps[0], SocialStep::Click { r#ref, .. } if r#ref == "e3"),
            "{like:?}"
        );
        let c = plan_social(Social::OpenComments, &w);
        assert!(
            matches!(&c.steps[0], SocialStep::Click { r#ref, .. } if r#ref == "e4"),
            "{c:?}"
        );
        let sh = plan_social(Social::Share, &w);
        assert!(matches!(&sh.steps[0], SocialStep::Click { r#ref, .. } if r#ref == "e5"));
        let sv = plan_social(Social::Save { undo: false }, &w);
        assert!(matches!(&sv.steps[0], SocialStep::Click { r#ref, .. } if r#ref == "e6"));
    }

    #[test]
    fn states_are_read_and_a_wanted_state_is_left_alone() {
        let on = win("e1 Button \"Unlike\" @40,380,40,40\ne2 Button \"Unsave\" @90,380,40,40");
        assert!(plan_social(Social::Like { unlike: false }, &on)
            .done
            .is_some());
        assert!(plan_social(Social::Save { undo: false }, &on)
            .done
            .is_some());
        let p = plan_social(Social::Like { unlike: true }, &on);
        assert_eq!(p.verify, Verify::Like(false));
        assert!(p.done.is_none());
        let off = win("e1 Button \"like this video along with 4,000 other people\" @40,380,40,40");
        assert_eq!(
            plan_social(Social::Like { unlike: true }, &off)
                .done
                .as_deref(),
            Some("It is not liked, so I left it.")
        );
    }

    #[test]
    fn comments_open_and_close_with_a_check() {
        let closed = win("e1 Button \"View 123 comments\" @900,300,40,40\ne2 Button \"Like this video\" @900,200,40,40");
        let open = win("e1 StaticText \"Comments 123\" @600,50,300,30\ne2 TextField \"Add a comment...\" @600,700,300,40\ne3 Button \"Close\" @950,50,30,30\ne4 Button \"Close button\" @5,5,10,10");
        let p = plan_social(Social::OpenComments, &closed);
        assert!(matches!(&p.steps[0], SocialStep::Click { r#ref, .. } if r#ref == "e1"));
        assert_eq!(p.verify, Verify::Comments(true));
        assert_eq!(verified(p.verify, &open), Some(true));
        assert_eq!(verified(p.verify, &closed), Some(false));
        assert!(plan_social(Social::OpenComments, &open).done.is_some());
        let p = plan_social(Social::CloseComments, &open);
        assert!(
            matches!(&p.steps[0], SocialStep::Click { r#ref, .. } if r#ref == "e3"),
            "{p:?}"
        );
        assert_eq!(p.steps[1], SocialStep::Key("esc"));
        assert!(matches!(p.steps[2], SocialStep::Ground(_)));
        assert_eq!(verified(p.verify, &closed), Some(true));
        assert!(plan_social(Social::CloseComments, &closed).done.is_some());
    }

    #[test]
    fn no_tree_means_the_grounder_with_the_window_in_the_description() {
        let w = WindowView {
            app: "Comet".into(),
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                w: 900.0,
                h: 600.0,
            },
            visible: 1.0,
            ..WindowView::default()
        };
        let p = plan_social(Social::Like { unlike: false }, &w);
        assert_eq!(p.steps.len(), 1);
        match &p.steps[0] {
            SocialStep::Ground(d) => {
                assert!(d.contains("like button") && d.contains("Comet"), "{d}")
            }
            x => panic!("{x:?}"),
        }
        assert_eq!(verified(p.verify, &w), None);
        // with no tree an unlike cannot be refused: it is tried
        assert!(plan_social(Social::Like { unlike: true }, &w)
            .done
            .is_none());
    }
}

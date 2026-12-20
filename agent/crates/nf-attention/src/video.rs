//! Short-video semantics. In a window that shows YouTube Shorts, Instagram Reels or TikTok,
//! "swipe", "next video" and "next one" mean the next item of the feed, never the media key.

use crate::model::WindowView;
use serde_json::{json, Value};

/// The feed a window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    /// YouTube Shorts.
    Shorts,
    /// Instagram Reels (or stories in the reel player).
    Reels,
    /// TikTok.
    TikTok,
}

/// Whether the window plays a video of any kind (a video site in the title or address, or a
/// player app).
pub fn is_video_window(w: &WindowView) -> bool {
    let t = format!("{} {}", w.title, w.url.as_deref().unwrap_or("")).to_lowercase();
    [
        "youtube",
        "netflix",
        "vimeo",
        "twitch",
        "tiktok",
        "reel",
        "prime video",
        "hotstar",
    ]
    .iter()
    .any(|k| t.contains(k))
        || feed_of(w).is_some()
}

/// The short-video feed a window shows, if any: from its address, its title, or the controls of
/// the Shorts player (a "Next video" and "Previous video" pair next to a "Dislike this video").
pub fn feed_of(w: &WindowView) -> Option<Feed> {
    if let Some(u) = w.url.as_deref().map(str::to_lowercase) {
        if u.contains("youtube.com/shorts") {
            return Some(Feed::Shorts);
        }
        if u.contains("instagram.com/reel") {
            return Some(Feed::Reels);
        }
        if u.contains("tiktok.com") {
            return Some(Feed::TikTok);
        }
    }
    let title = w.title.to_lowercase();
    if title.contains("tiktok") {
        return Some(Feed::TikTok);
    }
    if title.contains("youtube shorts") {
        return Some(Feed::Shorts);
    }
    if title.contains("reels") && w.app.to_lowercase() != "finder" {
        return Some(Feed::Reels);
    }
    let has = |l: &str| {
        w.elements
            .iter()
            .any(|e| e.lead().eq_ignore_ascii_case(l) || e.label.eq_ignore_ascii_case(l))
    };
    let nav = has("Next video") || has("Previous video");
    let player = has("Dislike this video") || has("Remix") || has("Like this video");
    if nav && player {
        return Some(Feed::Shorts);
    }
    None
}

/// Which way the user moves in the feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The next item.
    Next,
    /// The previous item.
    Previous,
}

/// "swipe", "swipe up", "swipe to the next video", "next video", "next one", "skip this",
/// "previous video", "swipe down". `None` for anything else, and for a sideways swipe.
pub fn parse_step(text: &str) -> Option<Step> {
    let t: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let has = |w: &str| t.iter().any(|x| x == w);
    let any = |ws: &[&str]| ws.iter().any(|w| has(w));
    if t.len() > 14 {
        return None;
    }
    if any(&["left", "right"]) && has("swipe") {
        return None;
    }
    let item = any(&[
        "video", "videos", "short", "shorts", "reel", "reels", "one", "post", "clip", "story",
    ]);
    let prev = any(&["previous", "prev", "last", "back", "before"]);
    if prev && (item || has("swipe")) && !has("tab") {
        return Some(Step::Previous);
    }
    if has("swipe") {
        return Some(if has("down") && !has("up") && !any(&["next", "forward"]) {
            Step::Previous
        } else {
            Step::Next
        });
    }
    if any(&["next", "skip", "another"]) && item {
        return Some(Step::Next);
    }
    None
}

/// The calls that move one item. A window in front takes the arrow key; a window behind takes
/// one wheel step at its centre (the wheel reaches the window under the pointer without
/// bringing it forward).
pub fn step_calls(w: &WindowView, step: Step, is_front: bool) -> Vec<(String, Value)> {
    let down = step == Step::Next;
    if is_front {
        return vec![(
            "ui_key".into(),
            json!({"chord": if down { "down" } else { "up" }}),
        )];
    }
    let (x, y) = w.bounds.center();
    vec![(
        "ui_scroll".into(),
        json!({"x": x.round(), "y": y.round(), "dy": if down { 3 } else { -3 }}),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Rect;
    use nf_screen::parse_tree;

    fn w(app: &str, title: &str, url: Option<&str>, tree: &str) -> WindowView {
        WindowView {
            app: app.into(),
            title: title.into(),
            url: url.map(str::to_string),
            bounds: Rect {
                x: 100.0,
                y: 50.0,
                w: 800.0,
                h: 600.0,
            },
            visible: 1.0,
            elements: parse_tree(tree),
            ..WindowView::default()
        }
    }

    #[test]
    fn the_feed_is_known_from_the_address_the_title_or_the_player_controls() {
        assert_eq!(
            feed_of(&w(
                "Google Chrome",
                "x - YouTube",
                Some("https://www.youtube.com/shorts/abc"),
                ""
            )),
            Some(Feed::Shorts)
        );
        assert_eq!(
            feed_of(&w(
                "Comet",
                "Instagram",
                Some("https://www.instagram.com/reels/xyz/"),
                ""
            )),
            Some(Feed::Reels)
        );
        assert_eq!(
            feed_of(&w("Safari", "TikTok - Make Your Day", None, "")),
            Some(Feed::TikTok)
        );
        let player = "e1 Button \"Next video\" @1,1,10,10\ne2 Button \"Previous video\" @1,1,10,10\ne3 Button \"Like this video\" @1,1,10,10";
        assert_eq!(
            feed_of(&w("Google Chrome", "x - YouTube", None, player)),
            Some(Feed::Shorts)
        );
        // the Shorts entry of the sidebar alone does not make a feed
        let sidebar = "e1 Link \"Shorts\" @0,0,10,10\ne2 Link \"Home\" @0,0,10,10";
        assert_eq!(feed_of(&w("Google Chrome", "YouTube", None, sidebar)), None);
        assert_eq!(
            feed_of(&w(
                "Google Chrome",
                "x - YouTube",
                Some("https://www.youtube.com/watch?v=1"),
                ""
            )),
            None
        );
    }

    #[test]
    fn swipes_and_nexts_of_the_demo_log() {
        for (t, s) in [
            ("Could you swipe to the next uh video.", Some(Step::Next)),
            (
                "Could you please swipe the uh could you swipe the screen?",
                Some(Step::Next),
            ),
            ("could you please swipe the window", Some(Step::Next)),
            ("swipe", Some(Step::Next)),
            ("swipe up", Some(Step::Next)),
            ("next video", Some(Step::Next)),
            ("next one", Some(Step::Next)),
            ("skip this video", Some(Step::Next)),
            ("swipe down", Some(Step::Previous)),
            ("previous video", Some(Step::Previous)),
            ("go to the previous one", Some(Step::Previous)),
            ("swipe back", Some(Step::Previous)),
            ("swipe left", None),
            ("next track", None),
            ("go to the next tab", None),
            ("open youtube", None),
        ] {
            assert_eq!(parse_step(t), s, "{t}");
        }
    }

    #[test]
    fn a_front_feed_takes_the_arrow_a_background_feed_takes_one_wheel_step() {
        let win = w(
            "Google Chrome",
            "x",
            Some("https://www.youtube.com/shorts/a"),
            "",
        );
        let c = step_calls(&win, Step::Next, true);
        assert_eq!(c, vec![("ui_key".to_string(), json!({"chord": "down"}))]);
        let c = step_calls(&win, Step::Previous, false);
        assert_eq!(c[0].0, "ui_scroll");
        assert_eq!(c[0].1, json!({"x": 500.0, "y": 350.0, "dy": -3}));
    }
}

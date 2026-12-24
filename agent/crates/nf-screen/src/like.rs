//! Liking a post, video or reel: a generic like button, no app list.
//!
//! "Could you like this video?" went to the chat reaction skill in demo v3 ("I do not see an
//! open conversation"). A like on a page is one click on the page's like button. Its state is
//! read first, so a post that is already liked is not unliked by the second request, and the
//! label is read again afterwards to confirm.

use crate::tree::Element;

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LikeIntent {
    /// "unlike", "remove my like": the like should be gone.
    pub unlike: bool,
}

/// What the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LikeState {
    /// No like control in the window.
    NotFound,
    /// A like button that is off.
    Off {
        /// Its ref.
        r#ref: String,
    },
    /// A like button that is on.
    On {
        /// Its ref.
        r#ref: String,
    },
}

const NOUNS: &[&str] = &[
    "video", "videos", "reel", "reels", "post", "posts", "photo", "photos", "picture", "pic",
    "short", "shorts", "story", "clip", "tweet", "song", "page", "image", "button", "this", "it",
    "that", "one", "heart",
];

const LEAD: &[&str] = &[
    "hey",
    "ok",
    "okay",
    "so",
    "please",
    "could",
    "can",
    "would",
    "you",
    "just",
    "also",
    "and",
    "then",
    "uh",
    "um",
    "now",
    "again",
    "yo",
    "kindly",
    "oh",
    "well",
    "actually",
    "or",
    "but",
    "basically",
    "alright",
    "fine",
    "anyway",
    "anyways",
    "yeah",
    "yes",
    "no",
    "hmm",
    "mm",
    "will",
    "go",
    "ahead",
];

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether the request is a like of a post, video or reel (not of a chat message).
pub fn parse_like(text: &str) -> Option<LikeIntent> {
    let t = tokens(text);
    let mut i = 0;
    loop {
        if i + 1 < t.len() && t[i] == "i" && t[i + 1] == "mean" {
            i += 2;
        } else if i < t.len() && LEAD.contains(&t[i].as_str()) {
            i += 1;
        } else {
            break;
        }
    }
    let rest = &t[i..];
    if rest.is_empty() || rest.len() > 12 {
        return None;
    }
    let verb = rest[0].as_str();
    let chat = rest.iter().any(|w| {
        matches!(
            w.as_str(),
            "message" | "messages" | "msg" | "text" | "reply" | "his" | "her" | "their" | "from"
        )
    });
    if chat {
        return None;
    }
    let obj = &rest[1..];
    // "click on like", "tap like once more": the like button named without the word button
    let bare_like = obj.contains(&"like".to_string())
        && obj.iter().all(|w| {
            matches!(
                w.as_str(),
                "on" | "the"
                    | "a"
                    | "an"
                    | "this"
                    | "that"
                    | "it"
                    | "once"
                    | "more"
                    | "again"
                    | "button"
                    | "please"
                    | "now"
                    | "like"
                    | "video"
                    | "short"
                    | "reel"
                    | "post"
            )
        });
    let mentions_like_button =
        bare_like || obj.windows(2).any(|p| p[0] == "like" && p[1] == "button");
    // "give this a thumbs up", "drop a like", "leave a heart", "thumbs up this video": a gesture
    // phrase for the like button. Every word must be a filler or a like word; a thumbs down,
    // a message or a question is not one.
    const GESTURE_VERBS: &[&str] = &[
        "give", "drop", "leave", "add", "throw", "send", "show", "put", "hit", "smash", "tap",
        "click", "press", "push", "double", "thumbs", "thumb",
    ];
    const GESTURE_FILLER: &[&str] = &[
        "a", "an", "the", "this", "that", "it", "video", "short", "reel", "post", "on", "to", "up",
        "button", "once", "more", "again", "please", "now", "some", "one", "and", "for", "me",
    ];
    const LIKE_WORDS: &[&str] = &["like", "thumbs", "thumb", "heart", "love"];
    let gesture = GESTURE_VERBS.contains(&verb)
        && (LIKE_WORDS.contains(&verb) || obj.iter().any(|w| LIKE_WORDS.contains(&w.as_str())))
        && !t
            .iter()
            .any(|w| matches!(w.as_str(), "down" | "not" | "dont" | "don't"))
        && obj
            .iter()
            .all(|w| LIKE_WORDS.contains(&w.as_str()) || GESTURE_FILLER.contains(&w.as_str()));
    if gesture && matches!(verb, "thumbs" | "thumb") && !obj.contains(&"up".to_string()) {
        return None;
    }
    if gesture {
        return Some(LikeIntent { unlike: false });
    }
    match verb {
        "like" | "love" | "heart" | "upvote" if !obj.is_empty() => obj
            .iter()
            .all(|w| {
                NOUNS.contains(&w.as_str())
                    || matches!(
                        w.as_str(),
                        "the" | "a" | "an" | "on" | "for" | "me" | "of" | "my" | "please" | "now"
                    )
            })
            .then_some(LikeIntent { unlike: false }),
        "unlike" | "dislike" if !obj.is_empty() => Some(LikeIntent { unlike: true }),
        "hit" | "click" | "press" | "tap" | "push" | "give" | "double" | "smash"
            if mentions_like_button || (verb == "give" && obj.iter().any(|w| w == "like")) =>
        {
            Some(LikeIntent { unlike: false })
        }
        _ => None,
    }
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// Whether a label names a like control (and not a count, a list of likers or a comment).
fn is_like_label(l: &str) -> Option<bool> {
    let l = lower(l);
    let l = l.trim();
    if l.is_empty() {
        return None;
    }
    // The like of a comment or a reply is not the like of the video ("Like this comment along
    // with 224 other people" on YouTube's comments sheet).
    if l.contains("comment") || l.contains("reply") || l.contains("replies") {
        return None;
    }
    // Counts and lists: "1,234 likes", "Liked by x", "View likes".
    if l.contains("likes") || l.contains("liked by") || l.starts_with("view ") {
        return None;
    }
    let first = l
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .next()
        .unwrap_or("");
    let on = l
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w == "unlike")
        || l.starts_with("you liked")
        || l.starts_with("undo like")
        || l.starts_with("remove from liked")
        || l.starts_with("remove like")
        || l.starts_with("remove your like")
        || first == "liked"
        || l.starts_with("you like this");
    if on {
        return Some(true);
    }
    // "Like", "Like this video", "like this video along with 3 other people" (off).
    if first == "like" || l.starts_with("heart") && l.len() <= 12 {
        return Some(false);
    }
    None
}

/// Whether a label names a like control: `Some(true)` when it shows the liked state,
/// `Some(false)` when it is the like button of an item not liked, `None` for anything else.
pub fn like_label_state(label: &str) -> Option<bool> {
    is_like_label(label)
}

/// Find the page's like control and say whether it is on.
pub fn find_like(els: &[Element]) -> LikeState {
    const ROLES: &[&str] = &[
        "Button",
        "ToolbarButton",
        "CheckBox",
        "Switch",
        "Link",
        "Image",
        "ToggleButton",
        "RadioButton",
        "Group",
    ];
    let mut best: Option<(&Element, bool, usize)> = None;
    for e in els {
        if !e.enabled || !ROLES.contains(&e.role.as_str()) {
            continue;
        }
        let Some(mut on) = is_like_label(e.lead()) else {
            continue;
        };
        // A pressed or selected toggle is on whatever its label says.
        if e.selected
            || e.checked
            || matches!(lower(&e.value).as_str(), "1" | "true" | "on" | "pressed")
        {
            on = true;
        }
        // The control with the shortest label is the button itself, not a wrapper around it.
        let len = e.label.chars().count();
        if best.is_none_or(|b| len < b.2) {
            best = Some((e, on, len));
        }
    }
    match best {
        None => LikeState::NotFound,
        Some((e, true, _)) => LikeState::On {
            r#ref: e.r#ref.clone(),
        },
        Some((e, false, _)) => LikeState::Off {
            r#ref: e.r#ref.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(r: &str, role: &str, label: &str) -> Element {
        Element {
            r#ref: r.into(),
            role: role.into(),
            label: label.into(),
            value: String::new(),
            frame: Some((0, 0, 40, 40)),
            enabled: true,
            focused: false,
            selected: false,
            checked: false,
            depth: 0,
            index: 0,
        }
    }

    #[test]
    fn likes_of_posts_are_parsed_and_chat_reactions_are_not() {
        for t in [
            "Could you like this video?",
            "like this reel",
            "please like it",
            "I mean could you hit the like button on this video?",
            "Uh could you uh again click on like button on this video?",
            "love this post",
            "Anyways, uh like the video.",
            "Yeah, like the video",
            "Also like the photo",
            "Uh basically click on like once more.",
            "tap like again",
        ] {
            assert_eq!(parse_like(t), Some(LikeIntent { unlike: false }), "{t}");
        }
        assert_eq!(
            parse_like("unlike this video"),
            Some(LikeIntent { unlike: true })
        );
        for t in [
            "like his last message",
            "react with a thumbs up to the message from Priya",
            "I like pizza",
            "open the video",
            "like",
        ] {
            assert_eq!(parse_like(t), None, "{t}");
        }
    }

    #[test]
    fn the_like_button_is_found_with_its_state() {
        let off = [
            el("e1", "Button", "Comment"),
            el("e2", "Button", "Like"),
            el("e3", "Button", "1,234 likes"),
        ];
        assert_eq!(find_like(&off), LikeState::Off { r#ref: "e2".into() });
        let on = [el("e1", "Button", "Unlike"), el("e2", "Link", "View likes")];
        assert_eq!(find_like(&on), LikeState::On { r#ref: "e1".into() });
        let yt = [el(
            "e5",
            "Button",
            "like this video along with 4,000 other people",
        )];
        assert_eq!(find_like(&yt), LikeState::Off { r#ref: "e5".into() });
        let mut pressed = el("e6", "Button", "Like");
        pressed.selected = true;
        assert_eq!(find_like(&[pressed]), LikeState::On { r#ref: "e6".into() });
        let mut checked = el("e7", "Button", "Like");
        checked.checked = true;
        assert_eq!(find_like(&[checked]), LikeState::On { r#ref: "e7".into() });
        assert_eq!(
            find_like(&[el("e1", "Button", "Share")]),
            LikeState::NotFound
        );
    }

    #[test]
    fn the_like_of_a_comment_is_not_the_like_of_the_video() {
        // real YouTube trees, rendered by the executor
        let sheet = crate::tree::parse_tree(include_str!(
            "../../../../exec/android/tests/fixtures/yt_comments_open.tree"
        ));
        assert_eq!(find_like(&sheet), LikeState::NotFound);
        let page = crate::tree::parse_tree(include_str!(
            "../../../../exec/android/tests/fixtures/yt_watch_no_sheet.tree"
        ));
        assert_eq!(find_like(&page), LikeState::NotFound);
        assert_eq!(
            like_label_state("Like this video along with 3 other people"),
            Some(false)
        );
    }

    #[test]
    fn gesture_phrases_for_the_like_button() {
        for t in [
            "give this a thumbs up",
            "thumbs up",
            "thumbs up this video",
            "drop a like",
            "leave a like on this reel",
            "add a like",
            "give it a heart",
            "throw a like on it",
            "hit the thumbs up",
            "like the video please",
        ] {
            assert_eq!(parse_like(t), Some(LikeIntent { unlike: false }), "{t}");
        }
        for t in [
            "give this a thumbs down",
            "I like this video",
            "give him a like message",
            "give me a minute",
            "add a comment",
            "thumbs",
            "drop the volume",
        ] {
            assert_eq!(parse_like(t), None, "{t}");
        }
    }
}

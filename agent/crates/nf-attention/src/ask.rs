//! Reading what a request points at: "open <name>", and the unnamed referents ("it", "this",
//! "the browser", "that tab", "the video", "here").

use crate::model::{Attention, WindowView};
use crate::video;

/// The verb of a pointing request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// "open X".
    Open,
    /// "click (on) X", "tap", "press", "hit".
    Click,
    /// "go to X", "take me to X".
    GoTo,
    /// "show (me) X".
    Show,
    /// "play X".
    Play,
}

/// "open shots on the screen": a verb and a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// The verb.
    pub verb: Verb,
    /// The name words as said, without articles and kind-of-thing words.
    pub name: String,
    /// The user said "app" or "application": a launch, never a click.
    pub app_word: bool,
    /// "on youtube", "in chrome": where to look, as said.
    pub scope: Option<String>,
}

const LEAD: &[&str] = &[
    "hey", "ok", "okay", "so", "please", "could", "can", "would", "you", "just", "also", "and",
    "then", "uh", "um", "now", "again", "yo", "kindly", "oh", "well", "actually", "but", "yeah",
    "mean", "i", "like", "will",
];

const ARTICLES: &[&str] = &["the", "a", "an", "my", "that", "this", "one", "ones", "me"];

const KIND: &[&str] = &[
    "tab", "button", "link", "page", "section", "option", "icon", "item", "menu", "entry",
];

const TAIL: &[&str] = &[
    "right", "now", "please", "for", "me", "again", "there", "here", "too", "thanks", "thank",
    "you",
];

const SCOPE: &[&str] = &["on", "in", "inside", "from", "within", "at"];

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Letters of a word spelled out ("s h o r t s"): a run of three or more single letters.
fn drop_spelling(t: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let mut j = i;
        while j < t.len() && t[j].chars().count() == 1 && t[j] != "a" && t[j] != "i" {
            j += 1;
        }
        if j - i >= 3 {
            i = j;
        } else {
            out.push(t[i].clone());
            i += 1;
        }
    }
    out
}

/// Parse "open X", "click on X", "go to X", "show X", "play X" with an `X` of one to four words.
/// Not an ask: no verb, an empty name, or a name that is only a pointing word ("open it").
pub fn parse_ask(text: &str) -> Option<Ask> {
    let t = tokens(text);
    let mut i = 0;
    while i < t.len() && LEAD.contains(&t[i].as_str()) {
        i += 1;
    }
    let (verb, rest): (Verb, &[String]) = match t.get(i).map(String::as_str) {
        Some("open") => (Verb::Open, &t[i + 1..]),
        Some("click" | "tap" | "press" | "hit" | "select" | "choose") => {
            let r = &t[i + 1..];
            let r = if r.first().is_some_and(|w| w == "on") {
                &r[1..]
            } else {
                r
            };
            (Verb::Click, r)
        }
        Some("go") if t.get(i + 1).is_some_and(|w| w == "to") => (Verb::GoTo, &t[i + 2..]),
        Some("take")
            if t.get(i + 1).is_some_and(|w| w == "me")
                && t.get(i + 2).is_some_and(|w| w == "to") =>
        {
            (Verb::GoTo, &t[i + 3..])
        }
        Some("show") => (Verb::Show, &t[i + 1..]),
        Some("play") => (Verb::Play, &t[i + 1..]),
        _ => return None,
    };
    let rest = drop_spelling(rest.to_vec());
    // The name runs up to a scope word ("on youtube", "in chrome", "on the screen").
    let cut = rest
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, w)| SCOPE.contains(&w.as_str()))
        .map_or(rest.len(), |(k, _)| k);
    let (name_part, scope_part) = rest.split_at(cut);
    let mut name: Vec<&str> = name_part
        .iter()
        .map(String::as_str)
        .filter(|w| !ARTICLES.contains(w))
        .collect();
    while name.last().is_some_and(|w| TAIL.contains(w)) {
        name.pop();
    }
    let app_word = name.iter().any(|w| matches!(*w, "app" | "application"));
    name.retain(|w| !KIND.contains(w) && !matches!(*w, "app" | "application"));
    if name.is_empty() || name.len() > 4 {
        return None;
    }
    if name
        .iter()
        .all(|w| matches!(*w, "it" | "this" | "that" | "something" | "anything"))
    {
        return None;
    }
    let scope: Vec<&str> = scope_part
        .iter()
        .skip(1)
        .map(String::as_str)
        .filter(|w| !ARTICLES.contains(w) && !matches!(*w, "screen" | "page" | "it"))
        .collect();
    Some(Ask {
        verb,
        name: name.join(" "),
        app_word,
        scope: (!scope.is_empty()).then(|| scope.join(" ")),
    })
}

/// What an unnamed phrase points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Referent {
    /// "it", "this", "that", "here", "the window", "the screen", "the app".
    Any,
    /// "the browser", "that tab", "the page", "the website".
    Browser,
    /// "the video", "the player", "the short", "the reel".
    Video,
    /// "the terminal", "the console".
    Terminal,
    /// "the editor".
    Editor,
}

/// The unnamed thing a request refers to, most specific first; `None` when it names a thing.
pub fn parse_referent(text: &str) -> Option<Referent> {
    let t = tokens(text);
    let has = |ws: &[&str]| t.iter().any(|w| ws.contains(&w.as_str()));
    if has(&[
        "browser", "tab", "tabs", "page", "website", "webpage", "site",
    ]) {
        Some(Referent::Browser)
    } else if has(&[
        "video", "videos", "player", "short", "shorts", "reel", "reels", "clip",
    ]) {
        Some(Referent::Video)
    } else if has(&["terminal", "console", "shell"]) {
        Some(Referent::Terminal)
    } else if has(&["editor", "ide"]) {
        Some(Referent::Editor)
    } else if has(&["it", "this", "that", "here", "window", "screen", "app"]) {
        Some(Referent::Any)
    } else {
        None
    }
}

fn app_kind(w: &WindowView, names: &[&str]) -> bool {
    let a = w.app.to_lowercase();
    names.iter().any(|n| a.contains(n))
}

impl Attention {
    /// The window an unnamed phrase refers to: the best visible window of that kind, not the
    /// host. `Any` is the attended window. A host referent ("the terminal") is the host window.
    pub fn resolve(&self, r: Referent) -> Option<&WindowView> {
        match r {
            Referent::Any => self.attended(),
            Referent::Browser => self.browser(),
            Referent::Video => self
                .visible()
                .find(|w| video::is_video_window(w))
                .or_else(|| self.visible().find(|w| w.is_browser()))
                .or_else(|| {
                    self.visible()
                        .find(|w| app_kind(w, &["vlc", "quicktime", "iina", "tv", "netflix"]))
                }),
            Referent::Terminal => self.windows().iter().find(|w| {
                w.is_visible()
                    && app_kind(
                        w,
                        &[
                            "terminal",
                            "iterm",
                            "warp",
                            "ghostty",
                            "wezterm",
                            "kitty",
                            "alacritty",
                        ],
                    )
            }),
            Referent::Editor => self.visible().find(|w| {
                app_kind(
                    w,
                    &[
                        "code", "xcode", "sublime", "zed", "cursor", "intellij", "pycharm",
                        "textedit", "nova", "bbedit",
                    ],
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Inputs, Snapshot};
    use serde_json::json;

    fn ask(t: &str) -> Option<(Verb, String, bool, Option<String>)> {
        parse_ask(t).map(|a| (a.verb, a.name, a.app_word, a.scope))
    }

    #[test]
    fn the_asks_of_the_demo_log() {
        assert_eq!(
            ask("Now please open shots."),
            Some((Verb::Open, "shots".into(), false, None))
        );
        assert_eq!(
            ask("Please open shots on the screen."),
            Some((Verb::Open, "shots".into(), false, None))
        );
        assert_eq!(
            ask("Could you please open shots on YouTube?"),
            Some((Verb::Open, "shots".into(), false, Some("youtube".into())))
        );
        assert_eq!(
            ask("Uh could you please open shorts on YouTube?"),
            Some((Verb::Open, "shorts".into(), false, Some("youtube".into())))
        );
        // spelled out, "on that"
        assert_eq!(
            ask("Could you please open shorts S-H-O-R-T S on that?"),
            Some((Verb::Open, "shorts".into(), false, None))
        );
        assert_eq!(
            ask("Okay now op uh now click on shorts."),
            None,
            "a garbled verb is not an ask"
        );
        assert_eq!(
            ask("click on shorts"),
            Some((Verb::Click, "shorts".into(), false, None))
        );
        assert_eq!(
            ask("open the subscriptions tab"),
            Some((Verb::Open, "subscriptions".into(), false, None))
        );
        assert_eq!(
            ask("open the Spotify app"),
            Some((Verb::Open, "spotify".into(), true, None))
        );
        assert_eq!(
            ask("go to subscriptions"),
            Some((Verb::GoTo, "subscriptions".into(), false, None))
        );
        assert_eq!(
            ask("show me the history"),
            Some((Verb::Show, "history".into(), false, None))
        );
        assert_eq!(ask("open it"), None);
        assert_eq!(ask("turn the volume down"), None);
        assert_eq!(ask("open alpha beta gamma delta epsilon"), None);
    }

    #[test]
    fn referents_by_kind() {
        for (t, r) in [
            ("switch to the first tab in the browser", Referent::Browser),
            ("close that tab", Referent::Browser),
            ("pause the video", Referent::Video),
            ("scroll this", Referent::Any),
            ("minimize it", Referent::Any),
            ("clear the terminal", Referent::Terminal),
        ] {
            assert_eq!(parse_referent(t), Some(r), "{t}");
        }
        assert_eq!(parse_referent("open spotify"), None);
    }

    #[test]
    fn the_browser_means_the_visible_browser_not_the_terminal_in_front() {
        let a = Attention::build(
            Snapshot::from_value(&json!({
                "front": {"app": "Terminal"},
                "windows": [
                    {"id": 1, "app": "Terminal", "title": "nf", "x": 0, "y": 0, "w": 500, "h": 300, "visible": 1.0, "focused": true},
                    {"id": 2, "app": "Comet", "title": "Inbox", "x": 0, "y": 0, "w": 1200, "h": 800, "visible": 0.7},
                    {"id": 3, "app": "Safari", "title": "Old", "x": 0, "y": 0, "w": 1200, "h": 800, "visible": 0.0}
                ],
            })),
            Inputs {
                host_apps: vec!["Terminal".into()],
                ..Inputs::default()
            },
        );
        assert_eq!(a.resolve(Referent::Browser).unwrap().app, "Comet");
        assert_eq!(a.resolve(Referent::Any).unwrap().app, "Comet");
        assert_eq!(a.resolve(Referent::Video).unwrap().app, "Comet");
        assert_eq!(a.resolve(Referent::Terminal).unwrap().app, "Terminal");
        assert!(a.resolve(Referent::Editor).is_none());
    }
}

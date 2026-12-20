//! Fast rules for the phone: exact or defer, like the host rules, over the Android tool slice.
//!
//! A phone request is short and mostly touch: open an app, back, home, volume, next Short. This
//! module has its own small rule set so the host rules (key chords, windows, tabs) are not
//! touched. A rule fires only when the whole clause matches; anything else is [`PhoneDecision::Defer`]
//! and the planner decides. A like is not a tool call (its button is not in the accessibility
//! tree of a playing video): it comes back as [`PhoneStep::Like`] for the agent's like skill.

use crate::engine::DeferReason;
use crate::norm::{normalize, split_compound};
use nf_core_types::{DeviceTarget, ToolCall};
use regex::Regex;
use serde_json::json;
use std::sync::OnceLock;

/// One step of a phone fast match.
#[derive(Debug, Clone, PartialEq)]
pub enum PhoneStep {
    /// Run this tool call.
    Call(ToolCall),
    /// Like (or unlike) the Short, Reel or post in front.
    Like {
        /// `true` for "unlike".
        unlike: bool,
    },
}

/// Result of [`PhoneRules::decide`].
#[derive(Debug, Clone, PartialEq)]
pub enum PhoneDecision {
    /// Exact match: run these steps in order.
    Match {
        /// Steps to run.
        steps: Vec<PhoneStep>,
        /// Names of the rules that matched, one per clause.
        rules: Vec<&'static str>,
    },
    /// Not exact: ask the planner.
    Defer(DeferReason),
}

/// The phone rule set.
#[derive(Debug, Clone)]
pub struct PhoneRules {
    step: i64,
    enabled: bool,
}

/// Apps whose main screen is a vertical feed of videos: "next video" there means a swipe up.
const FEED_APPS: &[&str] = &[
    "youtube",
    "instagram",
    "tiktok",
    "facebook",
    "snapchat",
    "reels",
    "shorts",
    "moj",
    "josh",
    "chingari",
    "x",
];

fn is_feed_app(front: Option<&str>) -> bool {
    front.is_some_and(|f| {
        let f = f.to_lowercase();
        FEED_APPS
            .iter()
            .any(|a| f == *a || f.contains(a) && a.len() > 2)
    })
}

struct Re {
    back: Regex,
    home: Regex,
    recents: Regex,
    notifications: Regex,
    quick: Regex,
    close_shade: Regex,
    volume: Regex,
    volume2: Regex,
    louder: Regex,
    mute: Regex,
    playpause: Regex,
    track_next: Regex,
    track_prev: Regex,
    feed_next: Regex,
    feed_prev: Regex,
    swipe: Regex,
    scroll: Regex,
    like: Regex,
    open: Regex,
}

fn re() -> &'static Re {
    static R: OnceLock<Re> = OnceLock::new();
    R.get_or_init(|| {
        let c = |p: &str| Regex::new(p).expect("phone rule pattern");
        Re {
            back: c(r"^(?:go |press |hit |tap )?(?:back|the back button|back button)$"),
            home: c(
                r"^(?:go |press |hit |tap |take me |bring me |get me )?(?:to |back )?(?:the )?(?:home|home screen|home button|main screen)$",
            ),
            recents: c(
                r"^(?:open |show |show me |go to |press )?(?:the )?(?:recents|recent apps|recent screen|app switcher|overview|multitasking)$",
            ),
            notifications: c(
                r"^(?:open |show |show me |pull down |pull down the |check |see )?(?:my |the )?(?:notifications|notification shade|notification panel|notification bar)$",
            ),
            quick: c(
                r"^(?:open |show |show me |pull down |pull down the )?(?:the )?(?:quick settings|quick panel|control panel)(?: panel)?$",
            ),
            close_shade: c(
                r"^(?:close|dismiss|hide|put away|collapse) (?:the )?(?:notifications|notification shade|notification panel|shade|quick settings|panel)$",
            ),
            volume: c(
                r"^(?:turn |make |put )?(?:the |my |phone )?(?:volume|sound) (up|down)(?: by (\d{1,3})(?: percent)?| (\d{1,3})(?: percent)?)?$",
            ),
            volume2: c(
                r"^(raise|lower|increase|decrease|reduce|bump up|drop) (?:the |my )?(?:volume|sound)(?: by (\d{1,3})(?: percent)?| (\d{1,3})(?: percent)?)?$",
            ),
            louder: c(r"^(?:make it |a bit |a little )?(louder|quieter|softer)$"),
            mute: c(r"^(?:mute|silence)(?: the)?(?: phone| sound| volume)?$"),
            playpause: c(
                r"^(play|pause|resume|stop)(?: the)?(?: music| song| media| playback| audio| podcast)?$",
            ),
            track_next: c(
                r"^(?:play |go to |skip to )?(?:the )?next (?:song|track|music|audio)$|^skip(?: this| the)?(?: song| track)?$",
            ),
            track_prev: c(
                r"^(?:play |go to |go back to )?(?:the )?(?:previous|last|prior) (?:song|track|music|audio)$",
            ),
            feed_next: c(
                r"^(?:go to |show |play |swipe to |scroll to |move to |switch to |skip to |go on to )?(?:the )?next (short|reel|clip|post|video|one)$|^(?:skip|swipe past|swipe away|get rid of) (?:this|the|that) (short|reel|clip|post|video)$|^swipe next$|^swipe to the next$",
            ),
            feed_prev: c(
                r"^(?:go to |show |play |go back to |swipe to |scroll to |move to |back to )?(?:the )?(?:previous|last|prior|earlier|one before) (short|reel|clip|post|video|one)$|^swipe (?:to the )?(?:previous|back)$|^(?:go back|back) (?:one|a) (short|reel|clip|post|video)$",
            ),
            swipe: c(r"^swipe (up|down|left|right)$"),
            scroll: c(r"^scroll (up|down)(?: a bit| a little| some)?$"),
            like: c(
                r"^(like|unlike|love|heart)(?: this| the| that| it| my)?(?: short| reel| video| post| photo| pic| picture| clip| one| it)*$|^(?:give|leave) (?:it|this|that) a like$|^(?:hit|tap|press|click|smash) (?:the )?like(?: button)?(?: on (?:this|the) (?:short|reel|video|post))?$",
            ),
            open: c(
                r"^(open|launch|start|run|bring up|switch to|go to|fire up) (?:the )?([a-z0-9][a-z0-9 .+&#]{0,34}?)(?: app| application)?$",
            ),
        }
    })
}

/// Which device a spoken request names, and the request without that part.
///
/// "on my phone, open YouTube", "phone: next reel", "tell my phone to go home", "go home on my
/// phone" go to the phone; the same with "mac", "laptop" or "computer" go to the host. Returns
/// `None` for the target when the text names no device (the configured default applies) and the
/// text unchanged. A bare "phone" or "open the phone app" names no device.
pub fn split_device(text: &str) -> (Option<DeviceTarget>, String) {
    static R: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    let (pre, tell, post) = R.get_or_init(|| {
        let dev = r"(?:phone|android|mobile|cell|cellphone|mac|macbook|laptop|computer|pc)";
        (
            Regex::new(&format!(
                r"(?i)^\s*(?:(?:please|hey|ok|okay)[ ,]+)*(?:(?:on|in|from|using|with) (?:my |the |our )?({dev})(?: device)?[ ,:;-]+|(?:my )?({dev})\s*[,:;-]+\s*)(.+)$"
            ))
            .expect("device prefix"),
            Regex::new(&format!(
                r"(?i)^\s*(?:(?:please|hey|ok|okay)[ ,]+)*(?:tell|ask|have|get|make|let) (?:my |the )?({dev}) (?:to )?(.+)$"
            ))
            .expect("device tell"),
            Regex::new(&format!(
                r"(?i)^(.+?)[ ,]+(?:on|in|from|using|with) (?:my |the |our )?({dev})(?: device)?(?: (?:please|now|for me))?\s*[.!?]*$"
            ))
            .expect("device suffix"),
        )
    });
    let target = |w: &str| {
        DeviceTarget::parse(
            &w.to_lowercase()
                .replace("macbook", "mac")
                .replace("cellphone", "phone")
                .replace("cell", "phone"),
        )
    };
    let text = text.trim();
    if let Some(c) = pre.captures(text) {
        let w = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
        if let Some(t) = target(w) {
            return (Some(t), c[3].trim().to_string());
        }
    }
    if let Some(c) = tell.captures(text) {
        if let Some(t) = target(&c[1]) {
            return (Some(t), c[2].trim().to_string());
        }
    }
    if let Some(c) = post.captures(text) {
        let first = c[1].split_whitespace().next().unwrap_or("").to_lowercase();
        let last = c[1].split_whitespace().last().unwrap_or("").to_lowercase();
        let question = matches!(
            first.as_str(),
            "what"
                | "where"
                | "who"
                | "which"
                | "how"
                | "why"
                | "when"
                | "is"
                | "are"
                | "do"
                | "does"
        ) || matches!(
            last.as_str(),
            "is" | "are" | "the" | "a" | "an" | "of" | "to" | "my"
        );
        if question {
            return (None, text.to_string());
        }
        if let Some(t) = target(&c[2]) {
            return (
                Some(t),
                c[1].trim().trim_end_matches(',').trim().to_string(),
            );
        }
    }
    (None, text.to_string())
}

/// Words that mean the thing after "open" is not an app on the phone.
const NOT_APPS: &[&str] = &[
    "it",
    "that",
    "this",
    "them",
    "tab",
    "tabs",
    "window",
    "windows",
    "website",
    "site",
    "page",
    "url",
    "file",
    "folder",
    "link",
    "dock",
    "trash",
    "finder",
    "terminal",
    "menu",
    "latest",
    "last",
    "next",
    "previous",
    "back",
    "home",
    "recents",
    "notifications",
    "volume",
    "brightness",
    "wifi",
    "bluetooth",
    "dark",
    "mode",
    "video",
    "short",
    "reel",
    "post",
    "message",
    "messages from",
];

fn name_is_app_like(name: &str) -> bool {
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.is_empty() || words.len() > 4 {
        return false;
    }
    if name.contains(".com") || name.contains("http") || name.contains(".org") {
        return false;
    }
    !words.iter().any(|w| NOT_APPS.contains(w)) && !NOT_APPS.contains(&name)
}

fn call(name: &str, args: serde_json::Value) -> PhoneStep {
    PhoneStep::Call(ToolCall::new(name, args))
}

fn nav(target: &str) -> PhoneStep {
    call("device_nav", json!({ "target": target }))
}

impl PhoneRules {
    /// Rules with this default volume step (percentage points).
    pub fn new(step: u32, enabled: bool) -> Self {
        Self {
            step: i64::from(step.clamp(1, 100)),
            enabled,
        }
    }

    /// Whether `text` is a fast phone command. `front` is the app in front, when known: it
    /// settles "next video" (a swipe in a feed app) and a bare "next" (a swipe, else a media
    /// key is not guessed).
    pub fn decide(&self, text: &str, front: Option<&str>) -> PhoneDecision {
        if !self.enabled {
            return PhoneDecision::Defer(DeferReason::Disabled);
        }
        let plain = normalize(text).to_lowercase();
        let plain = plain.trim().trim_end_matches('.').trim().to_string();
        if plain.is_empty() {
            return PhoneDecision::Defer(DeferReason::Empty);
        }
        if text.chars().count() > 160 {
            return PhoneDecision::Defer(DeferReason::NoMatch);
        }
        if let Some((s, r)) = self.clause(&plain, front) {
            return PhoneDecision::Match {
                steps: vec![s],
                rules: vec![r],
            };
        }
        let parts = split_compound(&plain);
        if parts.len() < 2 {
            return PhoneDecision::Defer(DeferReason::NoMatch);
        }
        if parts.len() > 4 {
            return PhoneDecision::Defer(DeferReason::CompoundPartial);
        }
        let mut steps = Vec::new();
        let mut rules = Vec::new();
        for p in &parts {
            match self.clause(p, front) {
                Some((s, r)) => {
                    steps.push(s);
                    rules.push(r);
                }
                None => return PhoneDecision::Defer(DeferReason::CompoundPartial),
            }
        }
        PhoneDecision::Match { steps, rules }
    }

    fn delta(&self, up: bool, n1: Option<&str>, n2: Option<&str>) -> Option<i64> {
        let n = match n1.or(n2) {
            Some(n) => {
                let v: i64 = n.parse().ok()?;
                if !(1..=100).contains(&v) {
                    return None;
                }
                v
            }
            None => self.step,
        };
        Some(if up { n } else { -n })
    }

    fn clause(&self, p: &str, front: Option<&str>) -> Option<(PhoneStep, &'static str)> {
        let r = re();
        if r.back.is_match(p) {
            return Some((nav("back"), "phone.back"));
        }
        if r.home.is_match(p) {
            return Some((nav("home"), "phone.home"));
        }
        if r.recents.is_match(p) {
            return Some((nav("recents"), "phone.recents"));
        }
        if r.close_shade.is_match(p) {
            return Some((nav("close_shade"), "phone.close_shade"));
        }
        if r.notifications.is_match(p) {
            return Some((nav("notifications"), "phone.notifications"));
        }
        if r.quick.is_match(p) {
            return Some((nav("quick_settings"), "phone.quick_settings"));
        }
        if let Some(c) = r.volume.captures(p) {
            let d = self.delta(
                &c[1] == "up",
                c.get(2).map(|m| m.as_str()),
                c.get(3).map(|m| m.as_str()),
            )?;
            return Some((
                call("audio_change_volume", json!({ "delta": d })),
                "phone.volume",
            ));
        }
        if let Some(c) = r.volume2.captures(p) {
            let up = matches!(&c[1], "raise" | "increase" | "bump up");
            let d = self.delta(
                up,
                c.get(2).map(|m| m.as_str()),
                c.get(3).map(|m| m.as_str()),
            )?;
            return Some((
                call("audio_change_volume", json!({ "delta": d })),
                "phone.volume",
            ));
        }
        if let Some(c) = r.louder.captures(p) {
            let d = if &c[1] == "louder" {
                self.step
            } else {
                -self.step
            };
            return Some((
                call("audio_change_volume", json!({ "delta": d })),
                "phone.volume",
            ));
        }
        if r.mute.is_match(p) {
            return Some((
                call("audio_change_volume", json!({ "delta": -100 })),
                "phone.mute",
            ));
        }
        if r.track_next.is_match(p) {
            return Some((call("media_next", json!({})), "phone.track_next"));
        }
        if r.track_prev.is_match(p) {
            return Some((call("media_previous", json!({})), "phone.track_prev"));
        }
        if r.playpause.is_match(p) {
            return Some((call("media_play_pause", json!({})), "phone.play_pause"));
        }
        if let Some(c) = r.feed_next.captures(p) {
            let noun = c.get(1).map_or("short", |m| m.as_str());
            if matches!(noun, "video" | "one") && !is_feed_app(front) {
                return None;
            }
            return Some((
                call("ui_swipe", json!({ "direction": "up" })),
                "phone.feed_next",
            ));
        }
        if let Some(c) = r.feed_prev.captures(p) {
            let noun = c
                .iter()
                .skip(1)
                .flatten()
                .map(|m| m.as_str())
                .next()
                .unwrap_or("short");
            if matches!(noun, "video" | "one") && !is_feed_app(front) {
                return None;
            }
            return Some((
                call("ui_swipe", json!({ "direction": "down" })),
                "phone.feed_prev",
            ));
        }
        if let Some(c) = r.swipe.captures(p) {
            return Some((
                call("ui_swipe", json!({ "direction": &c[1] })),
                "phone.swipe",
            ));
        }
        if let Some(c) = r.scroll.captures(p) {
            let dy = if &c[1] == "down" { 800 } else { -800 };
            return Some((call("ui_scroll", json!({ "dy": dy })), "phone.scroll"));
        }
        if let Some(c) = r.like.captures(p) {
            let unlike = c.get(1).is_some_and(|m| m.as_str() == "unlike");
            return Some((PhoneStep::Like { unlike }, "phone.like"));
        }
        if let Some(c) = r.open.captures(p) {
            let name = c[2].trim();
            if name_is_app_like(name) {
                return Some((call("app_open", json!({ "app": name })), "phone.open"));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> PhoneRules {
        PhoneRules::new(10, true)
    }

    fn steps(text: &str, front: Option<&str>) -> Vec<PhoneStep> {
        match rules().decide(text, front) {
            PhoneDecision::Match { steps, .. } => steps,
            d => panic!("{text:?} deferred: {d:?}"),
        }
    }

    fn one(text: &str, front: Option<&str>) -> (String, serde_json::Value) {
        match steps(text, front).remove(0) {
            PhoneStep::Call(c) => (c.name, c.arguments),
            s => panic!("{s:?}"),
        }
    }

    fn defers(text: &str, front: Option<&str>) {
        assert!(
            matches!(rules().decide(text, front), PhoneDecision::Defer(_)),
            "{text:?} should defer"
        );
    }

    #[test]
    fn navigation_and_shade() {
        for (t, target) in [
            ("go back", "back"),
            ("Back", "back"),
            ("press the back button", "back"),
            ("go home", "home"),
            ("take me to the home screen", "home"),
            ("home", "home"),
            ("show recent apps", "recents"),
            ("open notifications", "notifications"),
            ("pull down the notifications", "notifications"),
            ("open quick settings", "quick_settings"),
            ("close the notifications", "close_shade"),
        ] {
            assert_eq!(
                one(t, None),
                ("device_nav".into(), json!({"target": target})),
                "{t}"
            );
        }
    }

    #[test]
    fn volume_with_and_without_numbers() {
        assert_eq!(one("volume up", None).1, json!({"delta": 10}));
        assert_eq!(one("turn the volume down", None).1, json!({"delta": -10}));
        assert_eq!(
            one("turn the volume down 20 percent", None).1,
            json!({"delta": -20})
        );
        assert_eq!(one("raise the volume by 30", None).1, json!({"delta": 30}));
        assert_eq!(one("louder", None).1, json!({"delta": 10}));
        assert_eq!(one("mute", None).1, json!({"delta": -100}));
        defers("turn the volume up 400 percent", None);
        defers("turn it up", None);
    }

    #[test]
    fn media_keys() {
        assert_eq!(one("pause", None).0, "media_play_pause");
        assert_eq!(one("resume the music", None).0, "media_play_pause");
        assert_eq!(one("next song", None).0, "media_next");
        assert_eq!(one("previous track", None).0, "media_previous");
    }

    #[test]
    fn next_and_previous_in_a_feed() {
        for t in [
            "next short",
            "next reel",
            "go to the next reel",
            "skip this reel",
            "swipe next",
        ] {
            assert_eq!(
                one(t, None),
                ("ui_swipe".into(), json!({"direction": "up"})),
                "{t}"
            );
        }
        assert_eq!(
            one("previous reel", None),
            ("ui_swipe".into(), json!({"direction": "down"}))
        );
        assert_eq!(
            one("go back one short", None),
            ("ui_swipe".into(), json!({"direction": "down"}))
        );
        // "video" and "one" need a feed app in front
        defers("next video", None);
        defers("next video", Some("Spotify"));
        assert_eq!(one("next video", Some("YouTube")).0, "ui_swipe");
        assert_eq!(one("next one", Some("Instagram")).0, "ui_swipe");
        assert_eq!(one("swipe left", None).1, json!({"direction": "left"}));
        assert_eq!(
            one("scroll down", None),
            ("ui_scroll".into(), json!({"dy": 800}))
        );
    }

    #[test]
    fn open_an_app_and_what_is_not_an_app() {
        assert_eq!(
            one("open YouTube", None),
            ("app_open".into(), json!({"app": "youtube"}))
        );
        assert_eq!(
            one("launch the Instagram app", None).1,
            json!({"app": "instagram"})
        );
        assert_eq!(
            one("open google maps", None).1,
            json!({"app": "google maps"})
        );
        for t in [
            "open it",
            "open this tab",
            "open github.com",
            "open the latest video",
            "open the website",
            "open volume",
            "open one two three four five",
        ] {
            defers(t, None);
        }
    }

    #[test]
    fn likes_become_a_skill_step() {
        for t in [
            "like this reel",
            "like it",
            "like this video",
            "give it a like",
            "hit the like button",
        ] {
            assert_eq!(
                steps(t, None),
                vec![PhoneStep::Like { unlike: false }],
                "{t}"
            );
        }
        assert_eq!(
            steps("unlike this post", None),
            vec![PhoneStep::Like { unlike: true }]
        );
        defers("like his message", None);
        defers("dislike this", None);
    }

    #[test]
    fn compound_requests_need_every_part() {
        let s = steps("open youtube and swipe next", None);
        assert_eq!(s.len(), 2);
        let s = steps("next reel then like it", None);
        assert_eq!(s.len(), 2);
        assert!(matches!(s[1], PhoneStep::Like { unlike: false }));
        defers("open youtube and find a recipe for pasta", None);
    }

    #[test]
    fn spoken_device_routing() {
        let phone = Some(DeviceTarget::Phone);
        let host = Some(DeviceTarget::Host);
        for (said, rest) in [
            ("on my phone, open YouTube", "open YouTube"),
            ("On my phone open YouTube", "open YouTube"),
            ("phone: next reel", "next reel"),
            ("Hey, on my android go home", "go home"),
            ("tell my phone to go home", "go home"),
            ("ask the phone to like this reel", "like this reel"),
            ("go home on my phone", "go home"),
            ("open YouTube on my phone please", "open YouTube"),
            (
                "swipe to the next reel, on my phone",
                "swipe to the next reel",
            ),
        ] {
            assert_eq!(split_device(said), (phone, rest.to_string()), "{said}");
        }
        assert_eq!(
            split_device("on my mac open Safari"),
            (host, "open Safari".to_string())
        );
        assert_eq!(
            split_device("close the tab on my laptop"),
            (host, "close the tab".to_string())
        );
        for said in [
            "open the phone app",
            "open phone",
            "call mom",
            "turn the volume down",
            "what is on my phone",
        ] {
            let (t, rest) = split_device(said);
            assert_eq!((t, rest.as_str()), (None, said), "{said}");
        }
    }

    #[test]
    fn off_switch_and_garbage_defer() {
        assert!(matches!(
            PhoneRules::new(10, false).decide("go home", None),
            PhoneDecision::Defer(DeferReason::Disabled)
        ));
        defers("", None);
        defers("what is the weather", None);
        defers("send a message to Priya saying hello", None);
    }
}

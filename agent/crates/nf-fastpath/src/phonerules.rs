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
    /// Tap the tab of the bottom navigation bar with this name, read from the accessibility tree,
    /// and check it is selected ("open Shorts" is `app_open youtube`, then the Shorts tab).
    Tab {
        /// The label of the tab ("Shorts").
        name: String,
    },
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
    open_tab: Regex,
    again_tail: Regex,
    repeat: Regex,
    opener: Regex,
    comma: Regex,
    closer: Regex,
    count_after: Regex,
    count_before: Regex,
    count_noun: Regex,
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
            // a bare "scroll" is a scroll down (the demo of 2026-12-21 answered it with a question)
            scroll: c(r"^scroll(?: (up|down))?(?: a bit| a little| some| more)?$"),
            like: c(
                r"^(like|unlike|love|heart)(?: this| the| that| it| my)?(?: short| reel| video| post| photo| pic| picture| clip| one| it)*$|^(?:give|leave) (?:it|this|that) a like$|^(?:hit|tap|press|click|smash|push) (?:on )?(?:the )?like(?: button)?(?: on (?:this|the) (?:short|reel|video|post))?(?: again| once more)?$",
            ),
            comma: c(r"\s*[,;]\s*"),
            opener: c(
                r"^(?:(?:its|it is|okay|ok|alright|all right|fine|no wait|wait|never mind that|never mind|uh+|um+|er|erm|so|basically|actually|now|this time|this once|please|could you|can you|would you|will you|hey|yeah|yes|just|well|and|then|anyway|anyways|k|go ahead and|first|firstly|secondly|thirdly|finally|lastly|afterwards|after that|and then) )+",
            ),
            closer: c(r"(?: (?:please|for me|yeah|thanks|thank you|now|right now))+$"),
            count_after: c(
                r"^(scroll|swipe)(?: (up|down|left|right))? (?:(\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten) times?|(once|twice|thrice|a couple of times))(?: (up|down|left|right))?$",
            ),
            count_before: c(
                r"^(?:(\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten) times?|(once|twice|thrice|a couple of times)) (scroll|swipe)(?: (up|down|left|right))$",
            ),
            count_noun: c(
                r"^(\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten|a couple of) (scroll|swipe)s? (up|down|left|right)$",
            ),
            again_tail: c(
                r"^(.+?) (?:again|once more|one more time|one more|more|a bit more|a little more)(?: please)?$",
            ),
            repeat: c(
                r"^(?:(?:please|ok|okay|so|and) )*(?:do (?:it|that|this) )?(?:again|once more|one more(?: time)?|more|another one|same again|repeat(?: that| it| the last one)?|do it again|do that again)(?: please)?$",
            ),
            open_tab: c(
                r"^(?:open|go to|switch to|launch|show|show me|take me to|bring up|get me to|go on to)(?: up)? (?:the )?(?:youtube |you tube |yt |instagram |insta )?(shorts?|reels?)(?: tab| section| feed| page)?(?: in (?:youtube|you tube|instagram)| on (?:youtube|you tube|instagram))?$",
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
    static R: OnceLock<(Regex, Regex, Regex, Regex, Regex)> = OnceLock::new();
    let (pre, tell, post, fuzzy, correction) = R.get_or_init(|| {
        let dev = r"(?:phones?|android|mobile|cell|cellphone|mac|macbook|laptop|computer|pc)";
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
            // What a speech recogniser hears for "on my phone": "all my phones scroll up", "oh my
            // phone", "own the phone". Only with "my" or "the" and only for the phone.
            Regex::new(
                r"(?i)^\s*(?:(?:please|hey|ok|okay|no|nope)[ ,]+)*(?:all|oh|own|owned|un|and|a) (?:my|the|our) (?:cell ?)?phones?[ ,:;-]+(.+)$",
            )
            .expect("device fuzzy"),
            // "I asked you on my phone, scroll up", "no, I said on my phone scroll up": the
            // marker after a correction opener.
            Regex::new(
                r"(?i)^\s*(?:(?:no|nope|wait|sorry|actually|hey|ok|okay|please)[ ,.]+)*(?:(?:i|we) (?:just )?(?:asked|said|told|meant|wanted|want|was saying|was asking)(?: you)?(?: to)?|(?:i was )?(?:asking|saying)|(?:i )?(?:meant|mean))[ ,:;-]+(?:to )?(?:do (?:it|that|this) )?(.+)$",
            )
            .expect("device correction"),
        )
    });
    let target = |w: &str| {
        DeviceTarget::parse(
            &w.to_lowercase()
                .replace("phones", "phone")
                .replace("macbook", "mac")
                .replace("cellphone", "phone")
                .replace("cell", "phone"),
        )
    };
    let text = text.trim();
    // a correction names the device inside it ("I asked you on my phone, X")
    if let Some(c) = correction.captures(text) {
        if let (Some(t), rest) = split_device(c[1].trim()) {
            if !rest.is_empty() {
                return (Some(t), rest);
            }
        }
    }
    if let Some(c) = fuzzy.captures(text) {
        let rest = c[1].trim();
        let first = rest.split_whitespace().next().unwrap_or("").to_lowercase();
        // "all my phones are dead" is a remark, not a request
        let aux = matches!(
            first.as_str(),
            "is" | "are"
                | "was"
                | "were"
                | "has"
                | "have"
                | "had"
                | "does"
                | "did"
                | "will"
                | "would"
                | "can"
                | "could"
                | "should"
                | "isnt"
                | "arent"
                | "wont"
                | "to"
                | "of"
                | "and"
                | "the"
                | "a"
        );
        if !aux && !rest.is_empty() {
            return (Some(DeviceTarget::Phone), rest.to_string());
        }
    }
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
    // things on the screen, not apps: the name path of the agent taps them
    "chat",
    "chats",
    "conversation",
    "thread",
    "comment",
    "comments",
    "search",
    "bar",
    "box",
    "button",
    "tab",
    "icon",
    "field",
    "profile",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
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

/// A request without the words around it: "its okay uh unlike the video" becomes "unlike the
/// video"; "scroll down please" becomes "scroll down". The input is already normalised and
/// lower case.
/// The longest request the rules look at, and the most commands one request may hold.
const MAX_RAMBLE_CHARS: usize = 400;
const MAX_PARTS: usize = 8;
const MAX_RAMBLE_STEPS: usize = 30;

/// A part with nothing to do in it: "uh", "okay so", "alright".
fn is_filler_part(p: &str) -> bool {
    re().opener.replace(p.trim(), "").trim().is_empty()
        || matches!(
            p.trim(),
            "uh" | "um" | "erm" | "hmm" | "okay" | "ok" | "so" | "well" | "now" | "yeah" | "right"
        )
}

fn strip(p: &str) -> String {
    let p = p.trim().trim_end_matches('.').trim();
    let r = re();
    let q = r.opener.replace(p, "");
    let q = r.closer.replace(q.trim(), "");
    let q = q.trim();
    if q.is_empty() {
        p.to_string()
    } else {
        q.to_string()
    }
}

fn count_of(w: &str) -> Option<u32> {
    Some(match w {
        "once" => 1,
        "twice" | "a couple of times" | "a couple of" => 2,
        "thrice" => 3,
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        d => d.parse().ok().filter(|n| *n >= 1)?,
    })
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
        if text.chars().count() > MAX_RAMBLE_CHARS {
            return PhoneDecision::Defer(DeferReason::NoMatch);
        }
        if let Some((s, r)) = self.clause(&plain, front) {
            return PhoneDecision::Match {
                steps: s,
                rules: vec![r],
            };
        }
        // A long ramble of several commands: commas and sequence words ("first", "finally",
        // "after that") separate them like "and" does, and a part that is only filler is dropped.
        // (`normalize` drops commas, so they are turned into "and" before it runs)
        let spoken = normalize(&re().comma.replace_all(text, " and ")).to_lowercase();
        let parts: Vec<String> = split_compound(&spoken)
            .into_iter()
            .filter(|p| !is_filler_part(p))
            .collect();
        if parts.len() < 2 {
            return PhoneDecision::Defer(DeferReason::NoMatch);
        }
        if parts.len() > MAX_PARTS {
            return PhoneDecision::Defer(DeferReason::CompoundPartial);
        }
        let mut steps = Vec::new();
        let mut rules = Vec::new();
        // "scroll three times down and four times up": a clause with no verb takes the last one
        let mut verb: Option<&str> = None;
        for p in &parts {
            let hit = self
                .clause(p, front)
                .or_else(|| verb.and_then(|v| self.clause(&format!("{v} {}", strip(p)), front)));
            if let Some(w @ ("scroll" | "swipe")) = p.split_whitespace().next() {
                verb = Some(w);
            }
            match hit {
                Some((s, r)) => {
                    steps.extend(s);
                    rules.push(r);
                }
                None => return PhoneDecision::Defer(DeferReason::CompoundPartial),
            }
        }
        if steps.len() > MAX_RAMBLE_STEPS {
            return PhoneDecision::Defer(DeferReason::CompoundPartial);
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

    /// "scroll down again", "volume up once more", "next short one more time": the rule with the
    /// trailing repeat word dropped. Never for a like (a repeated like is not a repeat).
    fn clause(&self, p: &str, front: Option<&str>) -> Option<(Vec<PhoneStep>, &'static str)> {
        let p = strip(p);
        let p = p.as_str();
        if let Some(hit) = self.counted(p) {
            return Some(hit);
        }
        // "open Shorts": the YouTube app, then its Shorts tab (the alias table alone only opened
        // the app, and said so)
        if let Some(c) = re().open_tab.captures(p) {
            let (app, tab) = if c[1].starts_with("reel") {
                ("instagram", "Reels")
            } else {
                ("youtube", "Shorts")
            };
            return Some((
                vec![
                    call("app_open", json!({ "app": app })),
                    PhoneStep::Tab { name: tab.into() },
                ],
                "phone.open_tab",
            ));
        }
        if let Some((s, r)) = self.clause_once(p, front) {
            return Some((vec![s], r));
        }
        // "scroll down again", "like it once more": the rule with the repeat word dropped (a
        // like checks its own state first, so a second one never taps twice)
        let base = re().again_tail.captures(p)?[1].trim().to_string();
        // "scroll up for me again": the closer sits before the repeat word
        let base = strip(&base);
        let (s, r) = self.clause_once(&base, front)?;
        Some((vec![s], r))
    }

    /// "scroll down 3 times", "swipe up twice", "four times up", "one scroll down": N swipes, at
    /// most ten (the rule name then ends in `.capped` and the agent says so).
    fn counted(&self, p: &str) -> Option<(Vec<PhoneStep>, &'static str)> {
        let r = re();
        let (verb, dir, n) = if let Some(c) = r.count_after.captures(p) {
            let n = count_of(c.get(3).or_else(|| c.get(4))?.as_str())?;
            (
                c[1].to_string(),
                c.get(2).or_else(|| c.get(5))?.as_str().to_string(),
                n,
            )
        } else if let Some(c) = r.count_before.captures(p) {
            let n = count_of(c.get(1).or_else(|| c.get(2))?.as_str())?;
            (c[3].to_string(), c[4].to_string(), n)
        } else {
            let c = r.count_noun.captures(p)?;
            (c[2].to_string(), c[3].to_string(), count_of(&c[1])?)
        };
        let capped = n > 10;
        let n = n.clamp(1, 10);
        let call = if verb == "scroll" && matches!(dir.as_str(), "up" | "down") {
            let dy = if dir == "down" { 800 } else { -800 };
            ToolCall::new("ui_scroll", json!({ "dy": dy }))
        } else {
            ToolCall::new("ui_swipe", json!({ "direction": dir }))
        };
        Some((
            vec![PhoneStep::Call(call); n as usize],
            if capped {
                "phone.scroll.capped"
            } else {
                "phone.scroll.counted"
            },
        ))
    }

    /// Whether the whole request is "again", "do it again", "one more", "more": repeat the last
    /// phone action (the agent keeps it; this only recognises the words).
    pub fn is_repeat(&self, text: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let plain = strip(normalize(text).to_lowercase().trim().trim_end_matches('.'));
        re().repeat.is_match(&plain)
    }

    /// "scroll again", "scroll for me again", "swipe once more": a scroll or swipe with no
    /// direction and a repeat word. The verb, so the agent can repeat the last move of that verb
    /// (whichever way it went) instead of guessing a direction.
    pub fn bare_verb_again(&self, text: &str) -> Option<&'static str> {
        if !self.enabled {
            return None;
        }
        let plain = strip(normalize(text).to_lowercase().trim().trim_end_matches('.'));
        let base = strip(re().again_tail.captures(&plain)?[1].trim());
        match base.as_str() {
            "scroll" | "scroll a bit" | "scroll a little" | "scroll some" => Some("scroll"),
            "swipe" => Some("swipe"),
            _ => None,
        }
    }

    fn clause_once(&self, p: &str, front: Option<&str>) -> Option<(PhoneStep, &'static str)> {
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
            let up = c.get(1).is_some_and(|m| m.as_str() == "up");
            let dy = if up { -800 } else { 800 };
            let rule = if c.get(1).is_some() {
                "phone.scroll"
            } else {
                "phone.scroll.default_down"
            };
            return Some((call("ui_scroll", json!({ "dy": dy })), rule));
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
            "open the chat with rahul",
            "open the comments",
            "open the second chat",
            "open the search bar",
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
    fn a_long_ramble_of_commands_is_split_and_each_part_runs() {
        let tools = |text: &str| -> Vec<String> {
            steps(text, None)
                .into_iter()
                .map(|s| match s {
                    PhoneStep::Call(c) => c.name,
                    PhoneStep::Like { .. } => "like".into(),
                    PhoneStep::Tab { .. } => "tab".into(),
                })
                .collect()
        };
        assert_eq!(
            tools("One scroll down, one scroll up, then press home, and then open YouTube"),
            ["ui_scroll", "ui_scroll", "device_nav", "app_open"]
        );
        assert_eq!(
            tools("okay uh first scroll down twice, then scroll up once, after that go to the home screen, and finally open settings please"),
            ["ui_scroll", "ui_scroll", "ui_scroll", "device_nav", "app_open"]
        );
        // seven commands (the old limit was four) and no "and" at all
        let seven =
            "scroll down, scroll up, scroll down, scroll up, scroll down, scroll up, go home";
        assert_eq!(tools(seven).len(), 7);
        assert_eq!(
            tools("go back and press home and scroll down and scroll up and open youtube and go back and press home").len(),
            7
        );
        // one part the rules do not know hands the whole ramble to the planner
        defers(
            "scroll down, then find me a recipe for pasta, then go home",
            None,
        );
        // nine commands are too many for one request
        defers(
            "go back, go back, go back, go back, go back, go back, go back, go back, go home",
            None,
        );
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
        // sound-alikes of "on my phone" (the live demo heard "All my phones scroll up")
        for (said, rest) in [
            ("All my phones scroll up.", "scroll up."),
            ("all my phone, scroll up", "scroll up"),
            ("Oh my phone go home", "go home"),
            ("own the phone open youtube", "open youtube"),
            ("on my phones, volume down", "volume down"),
            ("on phone go home", "go home"),
            ("on the phone go home", "go home"),
            ("in my phone open settings", "open settings"),
            ("my phone: next short", "next short"),
            ("next short on my phones", "next short"),
        ] {
            assert_eq!(split_device(said), (phone, rest.to_string()), "{said}");
        }
        // a correction names the phone anywhere after its opener
        for (said, rest) in [
            ("I asked you on my phone, scroll up.", "scroll up."),
            ("I said on my phone scroll up", "scroll up"),
            ("No, I said on my phone, go home", "go home"),
            ("I told you to do it on my phone: next reel", "next reel"),
            ("I meant on my phone, volume up", "volume up"),
            ("sorry I asked on my phones, go home", "go home"),
        ] {
            assert_eq!(split_device(said), (phone, rest.to_string()), "{said}");
        }
        assert_eq!(
            split_device("I said on my mac, open Safari"),
            (host, "open Safari".to_string())
        );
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
            "call my phone",
            "where is my phone",
            "find my phone",
            "my phone is dead",
            "oh my god",
            "all my phones are dead",
            "oh my phone is broken",
            "I said hello to my phone",
            "I asked you what is on my phone",
            "I said open the phone app",
            "I meant it",
        ] {
            let (t, rest) = split_device(said);
            assert_eq!((t, rest.as_str()), (None, said), "{said}");
        }
    }

    #[test]
    fn open_shorts_opens_youtube_and_then_taps_its_shorts_tab() {
        for said in [
            "open shorts",
            "Could you please open Shorts?",
            "go to shorts",
            "open YouTube Shorts",
            "okay uh show me the shorts tab",
            "open shorts in youtube",
        ] {
            let st = steps(said, None);
            assert_eq!(st.len(), 2, "{said}: {st:?}");
            match &st[0] {
                PhoneStep::Call(c) => {
                    assert_eq!(
                        (c.name.as_str(), c.arguments["app"].as_str()),
                        ("app_open", Some("youtube")),
                        "{said}"
                    )
                }
                s => panic!("{s:?}"),
            }
            assert_eq!(
                st[1],
                PhoneStep::Tab {
                    name: "Shorts".into()
                },
                "{said}"
            );
        }
        let st = steps("open reels", None);
        assert_eq!(
            st[1],
            PhoneStep::Tab {
                name: "Reels".into()
            }
        );
        // plain app opens are unchanged
        assert_eq!(one("open youtube", None).0, "app_open");
        assert_eq!(steps("open youtube", None).len(), 1);
    }

    #[test]
    fn a_scroll_with_no_direction_scrolls_down_and_again_keeps_the_polite_words() {
        // the demo of 2026-12-21: "Could you please scroll for me?" got a question back, and
        // "...scroll up for me again" went to the grounder as a tap
        for (said, dy) in [
            ("Could you please scroll for me?", 800),
            ("scroll", 800),
            ("scroll a bit please", 800),
            ("Could you please scroll for me again?", 800),
            ("Please scroll up for me again.", -800),
            ("scroll down for me again", 800),
            ("okay uh scroll up for me once more", -800),
        ] {
            let (tool, args) = one(said, None);
            assert_eq!(
                (tool.as_str(), args["dy"].as_i64()),
                ("ui_scroll", Some(dy)),
                "{said}"
            );
        }
        match rules().decide("could you please scroll for me", None) {
            PhoneDecision::Match { rules, .. } => {
                assert_eq!(rules, vec!["phone.scroll.default_down"])
            }
            d => panic!("{d:?}"),
        }
    }

    #[test]
    fn a_verb_with_no_direction_and_again_is_named_for_the_repeat() {
        let r = rules();
        for t in [
            "scroll again",
            "Could you please scroll for me again?",
            "scroll once more",
        ] {
            assert_eq!(r.bare_verb_again(t), Some("scroll"), "{t}");
        }
        assert_eq!(r.bare_verb_again("swipe again"), Some("swipe"));
        for t in [
            "scroll up again",
            "scroll",
            "again",
            "next short again",
            "scroll down for me again",
        ] {
            assert_eq!(r.bare_verb_again(t), None, "{t}");
        }
    }

    #[test]
    fn a_trailing_again_matches_the_rule_and_a_bare_again_is_a_repeat() {
        for (said, tool) in [
            ("scroll down again", "ui_scroll"),
            ("Scroll down again.", "ui_scroll"),
            ("scroll down once more", "ui_scroll"),
            ("volume up one more time", "audio_change_volume"),
            ("next short again please", "ui_swipe"),
            ("swipe up more", "ui_swipe"),
            ("go back again", "device_nav"),
            ("next song again", "media_next"),
        ] {
            assert_eq!(one(said, None).0, tool, "{said}");
        }
        // a like is never made by a trailing word, and nothing else grows a rule
        defers("show me more", None);
        defers("play it again", None);
        defers("tell me a joke again", None);
        // a like with "again" is the like skill, which reads the state and never taps twice
        assert_eq!(
            steps("like this reel again", None),
            vec![PhoneStep::Like { unlike: false }]
        );
        let r = rules();
        for t in [
            "again",
            "Again.",
            "do it again",
            "do that again please",
            "one more",
            "one more time",
            "once more",
            "more",
            "repeat that",
            "okay again",
        ] {
            assert!(r.is_repeat(t), "{t}");
        }
        for t in [
            "scroll down",
            "again and again scroll",
            "open it again",
            "show me more",
            "more videos like this",
            "do it",
            "like it again",
        ] {
            assert!(!r.is_repeat(t), "{t}");
        }
        assert!(!PhoneRules::new(10, false).is_repeat("again"));
    }

    #[test]
    fn openers_and_closers_are_dropped_like_the_mac_does() {
        for (said, tool) in [
            ("It's okay, uh unlike the video.", "like"),
            ("Alright, like the video.", "like"),
            ("Uh basically click on like once more.", "like"),
            ("Okay, this time scroll up.", "ui_scroll"),
            ("Okay, so please scroll down.", "ui_scroll"),
            ("no wait, go home", "device_nav"),
            ("never mind that, scroll down please", "ui_scroll"),
            (
                "um could you turn the volume down for me yeah",
                "audio_change_volume",
            ),
        ] {
            let s = steps(said, None);
            assert_eq!(s.len(), 1, "{said}: {s:?}");
            match &s[0] {
                PhoneStep::Like { .. } => assert_eq!(tool, "like", "{said}"),
                PhoneStep::Tab { .. } => panic!("{said}"),
                PhoneStep::Call(c) => assert_eq!(c.name, tool, "{said}"),
            }
        }
        assert_eq!(
            steps("It's okay, uh unlike the video.", None),
            vec![PhoneStep::Like { unlike: true }]
        );
        for t in ["click tap smash like", "tap the like of her message"] {
            assert!(
                !matches!(rules().decide(t, None), PhoneDecision::Match { .. }),
                "{t}"
            );
        }
    }

    #[test]
    fn counted_scrolls_and_swipes() {
        let n = |t: &str| steps(t, None).len();
        assert_eq!(n("scroll down 3 times"), 3);
        assert_eq!(n("scroll up twice"), 2);
        assert_eq!(n("swipe up four times"), 4);
        assert_eq!(n("scroll three times down"), 3);
        assert_eq!(n("three times scroll down"), 3);
        assert_eq!(n("one scroll down"), 1);
        // the demo utterance: three down, four up, in order
        let s = steps("Scroll three times down and four times up.", None);
        assert_eq!(s.len(), 7);
        let dys: Vec<i64> = s
            .iter()
            .map(|x| match x {
                PhoneStep::Call(c) => c.arguments["dy"].as_i64().unwrap(),
                PhoneStep::Like { .. } | PhoneStep::Tab { .. } => 0,
            })
            .collect();
        assert_eq!(dys, vec![800, 800, 800, -800, -800, -800, -800]);
        // capped at ten and named so
        match rules().decide("scroll down 50 times", None) {
            PhoneDecision::Match { steps, rules } => {
                assert_eq!(steps.len(), 10);
                assert_eq!(rules, vec!["phone.scroll.capped"]);
            }
            d => panic!("{d:?}"),
        }
        defers("scroll down 0 times", None);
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

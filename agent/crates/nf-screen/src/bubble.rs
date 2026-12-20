//! Messages of an open conversation: who said what and when, and "which message did the user
//! mean" ("the message about the meeting", "his last message", "my last message").

use crate::afford::{Affordance, Analysis};
use crate::names::{same_word, topic_overlap, topic_words, words};
use crate::text::{is_status, is_time};
use crate::tree::Element;

/// One message read from a bubble label.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parsed {
    /// Who wrote it, when the label says.
    pub sender: Option<String>,
    /// When, as written ("10:42 AM").
    pub time: Option<String>,
    /// The message text.
    pub text: String,
    /// Sent by the user (the sender is "You" or "Me", or the label says "Your message").
    pub mine: bool,
}

fn is_me(s: &str) -> bool {
    matches!(
        s.trim().to_lowercase().as_str(),
        "you" | "me" | "you sent" | "i"
    )
}

/// A short capitalised run of words, or "me" and "you": the way a sender is written.
fn looks_like_sender(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 32 || s.contains(['?', '!', '.', ':', ',']) {
        return false;
    }
    if is_me(s) {
        return true;
    }
    let ws: Vec<&str> = s.split_whitespace().collect();
    !ws.is_empty()
        && ws.len() <= 4
        && ws
            .iter()
            .all(|w| w.chars().next().is_some_and(char::is_uppercase))
}

/// Read a bubble label. Understands the executor's `A | B | C` join of the texts inside a row
/// and the spoken-style labels some apps give (`Message from X, text, 10:42, Delivered`).
pub fn parse_bubble(label: &str) -> Parsed {
    let mut out = Parsed::default();
    let mut rest = label.trim().to_string();
    for p in [
        "Your message, ",
        "Your message: ",
        "You sent, ",
        "Sent by you, ",
    ] {
        if let Some(r) = rest.strip_prefix(p) {
            out.mine = true;
            rest = r.to_string();
            break;
        }
    }
    for p in ["Message from ", "Message by "] {
        if let Some(r) = rest.strip_prefix(p) {
            if let Some((who, text)) = r.split_once([',', ':']) {
                out.sender = Some(who.trim().to_string());
                rest = text.trim().to_string();
            }
            break;
        }
    }
    let segs: Vec<String> = if rest.contains(" | ") {
        rest.split(" | ").map(|s| s.trim().to_string()).collect()
    } else {
        // "text, 10:42 AM, Delivered": peel the tail.
        let mut parts: Vec<String> = rest.split(", ").map(|s| s.trim().to_string()).collect();
        let mut tail: Vec<String> = Vec::new();
        while parts.len() > 1 {
            let last = parts.last().cloned().unwrap_or_default();
            if is_status(&last) || is_time(&last) {
                tail.push(parts.pop().unwrap_or_default());
            } else {
                break;
            }
        }
        let mut v = vec![parts.join(", ")];
        v.extend(tail.into_iter().rev());
        v
    };
    let mut kept: Vec<String> = Vec::new();
    for s in segs {
        if is_time(&s) && out.time.is_none() {
            out.time = Some(s);
        } else if is_status(&s) || s.is_empty() {
            continue;
        } else {
            kept.push(s);
        }
    }
    if out.sender.is_none() && kept.len() >= 2 && looks_like_sender(&kept[0]) {
        out.sender = Some(kept.remove(0));
    }
    // "Priya: see you" in one segment.
    if out.sender.is_none() && kept.len() == 1 {
        if let Some((who, text)) = kept[0].split_once(": ") {
            if looks_like_sender(who) && !text.trim().is_empty() {
                out.sender = Some(who.trim().to_string());
                kept[0] = text.trim().to_string();
            }
        }
    }
    if let Some(s) = &out.sender {
        if is_me(s) {
            out.mine = true;
        }
    }
    out.text = kept.join(" ");
    out
}

/// A message found on the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Bubble {
    /// Index of the element.
    pub idx: usize,
    /// Ref to pass to `ui_click`.
    pub r#ref: String,
    /// Sender, when known.
    pub sender: Option<String>,
    /// Time as written, when shown.
    pub time: Option<String>,
    /// The text.
    pub text: String,
    /// Sent by the user.
    pub mine: bool,
    /// Top edge, for reading order.
    pub y: i64,
}

/// The messages of the open conversation, top to bottom.
pub fn bubbles_of(els: &[Element], an: &Analysis) -> Vec<Bubble> {
    let mut v: Vec<Bubble> = an
        .of(Affordance::MessageBubble)
        .into_iter()
        .map(|i| {
            let e = &els[i];
            let p = parse_bubble(&e.label);
            let mut mine = p.mine;
            if !mine && p.sender.is_none() {
                // Own messages sit on the right of the conversation.
                if let (Some((x0, x1)), Some(f)) = (an.conv_x, e.frame) {
                    let mid = (x0 + x1) / 2;
                    let width = (x1 - x0).max(1);
                    mine = f.0 + f.2 / 2 > mid + width * 12 / 100 && f.2 * 10 < width * 7;
                }
            }
            Bubble {
                idx: i,
                r#ref: e.r#ref.clone(),
                sender: p.sender,
                time: p.time,
                text: p.text,
                mine,
                y: e.frame.map_or(i64::MAX, |f| f.1),
            }
        })
        .collect();
    v.sort_by_key(|b| (b.y, b.idx));
    v
}

/// Which message of those that fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Which {
    /// Not said.
    #[default]
    Unsaid,
    /// The newest.
    Last,
    /// The oldest on screen.
    First,
}

/// Who wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Author {
    /// Anyone.
    #[default]
    Any,
    /// The user.
    Me,
    /// The other side ("his", "her", "their").
    Them,
    /// A named person.
    Name(Vec<String>),
}

/// "Which message", as the user described it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MessageQuery {
    /// Words of the topic ("meeting").
    pub topic: Vec<String>,
    /// Newest or oldest.
    pub which: Which,
    /// Author.
    pub from: Author,
}

impl MessageQuery {
    /// Nothing said: "this one", the open message.
    pub fn is_empty(&self) -> bool {
        self.topic.is_empty() && self.which == Which::Unsaid && self.from == Author::Any
    }
}

const TOPIC_MARKERS: &[&str] = &[
    "about",
    "regarding",
    "concerning",
    "says",
    "saying",
    "containing",
    "mentioning",
    "mentions",
    "with",
    "on",
];

/// Parse a description such as "the message about the meeting", "his last message",
/// "my last message", "the message from Priya", "the one that says see you at 5".
pub fn parse_message_query(desc: &str) -> MessageQuery {
    let toks = words(desc);
    let mut q = MessageQuery::default();
    let has = |w: &str| toks.iter().any(|t| t == w);
    if has("last")
        || has("latest")
        || has("newest")
        || toks.windows(2).any(|w| w == ["most", "recent"])
    {
        q.which = Which::Last;
    } else if has("first") || has("earliest") || has("oldest") {
        q.which = Which::First;
    }
    if has("my") || has("mine") || has("own") || toks.windows(2).any(|w| w == ["i", "sent"]) {
        q.from = Author::Me;
    } else if has("his") || has("her") || has("their") || has("him") || has("them") {
        q.from = Author::Them;
    }
    // "from Priya Sharma about ..." or "Priya's message".
    let mut name: Vec<String> = Vec::new();
    let mut skip: Vec<usize> = Vec::new();
    if let Some(i) = toks.iter().position(|t| t == "from") {
        for (j, t) in toks.iter().enumerate().skip(i + 1) {
            if TOPIC_MARKERS.contains(&t.as_str())
                || matches!(t.as_str(), "that" | "which" | "where" | "in")
            {
                break;
            }
            name.push(t.clone());
            skip.push(j);
        }
        skip.push(i);
    } else if let Some(j) = toks.iter().position(|t| t.ends_with("'s") && t.len() > 2) {
        name.push(toks[j].trim_end_matches("'s").to_string());
        skip.push(j);
    }
    if !name.is_empty() {
        q.from = Author::Name(name);
    }
    let marker = toks
        .iter()
        .position(|t| TOPIC_MARKERS.contains(&t.as_str()));
    let topic_src: Vec<String> = match marker {
        Some(m) => toks[m + 1..]
            .iter()
            .enumerate()
            .filter(|(k, _)| !skip.contains(&(m + 1 + k)))
            .map(|(_, t)| t.clone())
            .collect(),
        None => toks
            .iter()
            .enumerate()
            .filter(|(k, _)| !skip.contains(k))
            .map(|(_, t)| t.clone())
            .collect(),
    };
    q.topic = topic_words(&topic_src.join(" "))
        .into_iter()
        .filter(|w| {
            !matches!(
                w.as_str(),
                "newest"
                    | "earliest"
                    | "oldest"
                    | "own"
                    | "mine"
                    | "him"
                    | "them"
                    | "us"
                    | "we"
                    | "our"
                    | "most"
                    | "chat"
                    | "conversation"
            )
        })
        .collect();
    q
}

/// The matcher's answer.
#[derive(Debug, Clone, PartialEq)]
pub enum MsgPick {
    /// Index into the bubble list.
    One(usize),
    /// Several fit equally (indices).
    Ambiguous(Vec<usize>),
    /// Nothing fits.
    None,
}

fn sender_fits(name: &[String], sender: &str) -> bool {
    let sw = words(sender);
    !name.is_empty() && name.iter().all(|n| sw.iter().any(|w| same_word(n, w)))
}

/// Find the message the user described among `bubbles` (top to bottom).
pub fn match_message(q: &MessageQuery, bubbles: &[Bubble]) -> MsgPick {
    let pool: Vec<usize> = (0..bubbles.len())
        .filter(|&i| {
            let b = &bubbles[i];
            match &q.from {
                Author::Any => true,
                Author::Me => b.mine,
                Author::Them => !b.mine,
                Author::Name(n) => b.sender.as_deref().is_some_and(|s| sender_fits(n, s)),
            }
        })
        .collect();
    if pool.is_empty() {
        return MsgPick::None;
    }
    if q.topic.is_empty() {
        let i = match q.which {
            Which::First => pool[0],
            _ => pool[pool.len() - 1],
        };
        return MsgPick::One(i);
    }
    let scored: Vec<(usize, f64)> = pool
        .iter()
        .map(|&i| (i, topic_overlap(&q.topic, &bubbles[i].text)))
        .filter(|(_, s)| *s >= 0.5)
        .collect();
    let Some(best) = scored
        .iter()
        .map(|(_, s)| *s)
        .fold(None, |a: Option<f64>, s| Some(a.map_or(s, |x| x.max(s))))
    else {
        return MsgPick::None;
    };
    let top: Vec<usize> = scored
        .iter()
        .filter(|(_, s)| (best - s).abs() < 1e-9)
        .map(|(i, _)| *i)
        .collect();
    match (top.len(), q.which) {
        (1, _) => MsgPick::One(top[0]),
        (_, Which::Last) => MsgPick::One(top[top.len() - 1]),
        (_, Which::First) => MsgPick::One(top[0]),
        _ => MsgPick::Ambiguous(top.into_iter().take(3).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_in_every_shape() {
        let p = parse_bubble("Vaibhav Naudiyal | see you at 5 | 10:02");
        assert_eq!(p.sender.as_deref(), Some("Vaibhav Naudiyal"));
        assert_eq!(p.text, "see you at 5");
        assert_eq!(p.time.as_deref(), Some("10:02"));
        let p = parse_bubble("ok na | 10:03 | Delivered");
        assert_eq!(p.sender, None);
        assert_eq!(p.text, "ok na");
        let p = parse_bubble("You | I'll be late | 10:05 AM");
        assert!(p.mine);
        assert_eq!(p.text, "I'll be late");
        let p = parse_bubble("Message from Priya Sharma, lunch tomorrow?, 12:40 PM, Read");
        assert_eq!(p.sender.as_deref(), Some("Priya Sharma"));
        assert_eq!(p.text, "lunch tomorrow?");
        assert_eq!(p.time.as_deref(), Some("12:40 PM"));
        let p = parse_bubble("Your message, running late, 9:15 AM, Delivered");
        assert!(p.mine);
        assert_eq!(p.text, "running late");
        let p = parse_bubble("Rahul: the meeting moved to 4");
        assert_eq!(p.sender.as_deref(), Some("Rahul"));
        assert_eq!(p.text, "the meeting moved to 4");
    }

    #[test]
    fn message_descriptions() {
        let q = parse_message_query("the message about the meeting");
        assert_eq!(q.topic, ["meeting"]);
        assert_eq!(q.from, Author::Any);
        let q = parse_message_query("his last message");
        assert_eq!((q.which, &q.from), (Which::Last, &Author::Them));
        assert!(q.topic.is_empty());
        let q = parse_message_query("my last message");
        assert_eq!(q.from, Author::Me);
        let q = parse_message_query("the message from Priya Sharma about lunch");
        assert_eq!(q.from, Author::Name(vec!["priya".into(), "sharma".into()]));
        assert_eq!(q.topic, ["lunch"]);
        let q = parse_message_query("Priya's message");
        assert_eq!(q.from, Author::Name(vec!["priya".into()]));
        assert!(parse_message_query("this one").is_empty());
    }

    fn b(i: usize, sender: Option<&str>, text: &str, mine: bool) -> Bubble {
        Bubble {
            idx: i,
            r#ref: format!("e{i}"),
            sender: sender.map(str::to_string),
            time: None,
            text: text.into(),
            mine,
            y: i as i64 * 50,
        }
    }

    #[test]
    fn picking_a_message() {
        let v = vec![
            b(1, Some("Vaibhav"), "the meeting moved to 4", false),
            b(2, None, "ok", true),
            b(3, Some("Vaibhav"), "also lunch?", false),
            b(4, None, "sure", true),
        ];
        let pick = |s: &str| match_message(&parse_message_query(s), &v);
        assert_eq!(pick("the message about the meeting"), MsgPick::One(0));
        assert_eq!(pick("his last message"), MsgPick::One(2));
        assert_eq!(pick("my last message"), MsgPick::One(3));
        assert_eq!(pick("the message about the dinner"), MsgPick::None);
        // A close spelling of the topic still finds it.
        assert_eq!(pick("the message about the meetings"), MsgPick::One(0));
        let two = vec![
            b(1, Some("A"), "meeting at 4", false),
            b(2, Some("A"), "meeting at 5", false),
        ];
        let q = parse_message_query("the message about the meeting");
        assert!(matches!(match_message(&q, &two), MsgPick::Ambiguous(_)));
        let q = parse_message_query("the last message about the meeting");
        assert_eq!(match_message(&q, &two), MsgPick::One(1));
    }
}

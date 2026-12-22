//! Reference store: the few things "his", "her", "that", "it", "the second one" and "again" can
//! mean, kept by the host from what the user and the agent just did. Nothing here is sent to the
//! planner; a request that holds a reference word is rewritten with the thing it names, so the
//! fast path, the screen route and the planner all see an explicit target. A reference with no
//! fresh referent is left alone (the normal routes ask).
//!
//! Every slot is a single value or a short list with an age limit, so the store never grows.

use std::collections::VecDeque;

const PERSON_TTL: u64 = 30 * 60;
const ELEMENT_TTL: u64 = 10 * 60;
const LIST_TTL: u64 = 5 * 60;
const MAX_LIST: usize = 8;

/// One item of an ordinal list: the label to say and, when the screen has not changed since, the
/// ref to click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What the item is called (the lead of its label).
    pub label: String,
    /// Ref valid at `Store::set_list` time (the caller checks the screen epoch).
    pub r#ref: Option<String>,
}

#[derive(Debug, Clone)]
struct List {
    items: Vec<Item>,
    at: u64,
    epoch: u64,
    /// Only seen on screen, never offered: once the screen changes it is not the list meant.
    seen: bool,
}

/// What a reference word resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Run the request with this text instead.
    Rewrite {
        /// The new request text.
        text: String,
        /// Which slot answered (for the log).
        slot: &'static str,
    },
    /// Click this ref (an item of a list shown a moment ago, screen unchanged).
    Click {
        /// Ref.
        r#ref: String,
        /// Its label.
        label: String,
    },
    /// Nothing fresh to resolve the word against, or no reference word.
    None,
}

/// The store.
#[derive(Debug, Clone, Default)]
pub struct Store {
    person: Option<(String, u64)>,
    people: VecDeque<String>,
    element: Option<(String, u64)>,
    app: Option<(String, u64)>,
    lists: VecDeque<List>,
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn ordinal(w: &str) -> Option<i32> {
    Some(match w {
        "first" | "1st" => 1,
        "second" | "2nd" => 2,
        "third" | "3rd" => 3,
        "fourth" | "4th" => 4,
        "fifth" | "5th" => 5,
        "last" => -1,
        _ => return None,
    })
}

const POSSESSIVE: &[&str] = &["his", "her", "their", "hers", "theirs"];
const OBJECT: &[&str] = &["him", "them"];
const THINGS: &[&str] = &[
    "chat",
    "profile",
    "message",
    "messages",
    "contact",
    "number",
    "status",
    "photo",
    "conversation",
    "thread",
    "page",
];
/// Longest utterance (in words) the reference words are resolved in.
const MAX_REFERENCE_WORDS: usize = 16;
const CLICK_VERBS: &[&str] = &["click", "press", "tap", "hit", "select", "choose", "pick"];
/// Words after which a reference means "the thing to carry out" and must not be rewritten from
/// the screen (sends and deletes go through the draft and the safety floor).
const GUARDED: &[&str] = &[
    "send", "delete", "remove", "erase", "quit", "pay", "buy", "post", "submit",
];

impl Store {
    /// A person was named or opened ("Aryan Bains").
    pub fn note_person(&mut self, now: u64, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.people.retain(|p| !p.eq_ignore_ascii_case(name));
        self.people.push_front(name.to_string());
        self.people.truncate(4);
        self.person = Some((name.to_string(), now));
    }

    /// An element was clicked (its label, lead only).
    pub fn note_click(&mut self, now: u64, label: &str) {
        let l = label.trim();
        if !l.is_empty() {
            self.element = Some((l.to_string(), now));
        }
    }

    /// An app or site was opened or focused.
    pub fn note_app(&mut self, now: u64, name: &str) {
        let n = name.trim();
        if !n.is_empty() {
            self.app = Some((n.to_string(), now));
        }
    }

    /// A list of things shown or offered, top to bottom. `epoch` is the screen change counter at
    /// the time, so a click by ref is only used while it is unchanged.
    pub fn set_list(&mut self, now: u64, epoch: u64, items: Vec<Item>) {
        if items.len() < 2 {
            return;
        }
        let mut items = items;
        items.truncate(MAX_LIST);
        self.lists.push_front(List {
            items,
            at: now,
            epoch,
            seen: false,
        });
        self.lists.truncate(3);
    }

    /// A list read off the screen. It serves "the second one" only while that screen stands.
    pub fn set_view(&mut self, now: u64, epoch: u64, items: Vec<Item>) {
        if items.len() < 2 {
            return;
        }
        self.set_list(now, epoch, items);
        if let Some(l) = self.lists.front_mut() {
            l.seen = true;
        }
    }

    /// Forget everything ("forget that").
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The person last named, if recent.
    pub fn person(&self, now: u64) -> Option<&str> {
        self.person
            .as_ref()
            .filter(|(_, at)| now.saturating_sub(*at) <= PERSON_TTL)
            .map(|(n, _)| n.as_str())
    }

    /// The last clicked element, if recent.
    pub fn element(&self, now: u64) -> Option<&str> {
        self.element
            .as_ref()
            .filter(|(_, at)| now.saturating_sub(*at) <= ELEMENT_TTL)
            .map(|(n, _)| n.as_str())
    }

    /// The last opened app or site, if recent.
    pub fn app(&self, now: u64) -> Option<&str> {
        self.app
            .as_ref()
            .filter(|(_, at)| now.saturating_sub(*at) <= PERSON_TTL)
            .map(|(n, _)| n.as_str())
    }

    /// The names the conversation holds right now: the person, the last element, the app and the
    /// labels of the list in view, for the pointer cascade to pick between candidates.
    pub fn names(&self, now: u64) -> Vec<String> {
        let mut out: Vec<String> = [self.person(now), self.element(now), self.app(now)]
            .into_iter()
            .flatten()
            .map(str::to_string)
            .collect();
        if let Some(l) = self.list(now) {
            out.extend(l.items.iter().map(|i| i.label.clone()));
        }
        out
    }

    fn list(&self, now: u64) -> Option<&List> {
        self.lists
            .iter()
            .find(|l| now.saturating_sub(l.at) <= LIST_TTL)
    }

    /// Resolve the reference words of `text`. `epoch` is the current screen change counter.
    pub fn resolve(&self, text: &str, now: u64, epoch: u64) -> Resolved {
        let w = words(text);
        if w.is_empty() || w.iter().any(|x| GUARDED.contains(&x.as_str())) {
            return Resolved::None;
        }
        // A long utterance is a ramble: rewriting it to one short click would drop what else it
        // said. A scroll or a swipe is never a click on a remembered element ("scroll for me
        // again" is not "click Shorts again").
        if w.len() > MAX_REFERENCE_WORDS
            || w.iter().any(|x| {
                matches!(
                    x.as_str(),
                    "scroll" | "scrolling" | "swipe" | "swiping" | "scrolls" | "swipes"
                )
            })
        {
            return Resolved::None;
        }
        // "the second option at the bottom" names a place on the screen, not an item of a list
        // that was asked about before (the bottom bar is the phone agent's own lookup).
        let placed = w.iter().any(|x| {
            matches!(
                x.as_str(),
                "bottom"
                    | "tab"
                    | "tabs"
                    | "icon"
                    | "icons"
                    | "navigation"
                    | "under"
                    | "below"
                    | "underneath"
            )
        });
        // "the second one", "the last one", "second result": an item of the list in view.
        if let Some(at) = w
            .iter()
            .position(|x| ordinal(x).is_some())
            .filter(|_| !placed)
        {
            let n = ordinal(&w[at]).unwrap_or(0);
            let tail = &w[at + 1..];
            let refers = tail
                .first()
                .is_some_and(|t| matches!(t.as_str(), "one" | "result" | "option" | "item"));
            let again = w
                .iter()
                .any(|x| x == "again" || x == "re-click" || x == "reclick");
            if refers && !again {
                if let Some(l) = self.list(now) {
                    let idx = if n < 0 {
                        l.items.len().checked_sub(1)
                    } else {
                        Some(n as usize - 1)
                    };
                    if let Some(item) = idx.and_then(|i| l.items.get(i)) {
                        if let (Some(r), true) = (&item.r#ref, l.epoch == epoch) {
                            return Resolved::Click {
                                r#ref: r.clone(),
                                label: item.label.clone(),
                            };
                        }
                        if l.seen {
                            return Resolved::None;
                        }
                        let from = if at > 0 && w[at - 1] == "the" {
                            at - 1
                        } else {
                            at
                        };
                        let text = rewrite(&w, from, at + 2, &item.label);
                        return Resolved::Rewrite { text, slot: "list" };
                    }
                }
                return Resolved::None;
            }
        }
        // "again", "re-click the last one", "click it again": the last click.
        let again = w
            .iter()
            .any(|x| x == "again" || x == "re-click" || x == "reclick");
        let has_click = w
            .iter()
            .any(|x| CLICK_VERBS.contains(&x.as_str()) || x == "re-click" || x == "reclick");
        // a bare "again" / "one more time" repeats the last click, when nothing else is said
        let bare_again = again
            && w.iter().all(|x| {
                matches!(
                    x.as_str(),
                    "again"
                        | "please"
                        | "ok"
                        | "okay"
                        | "uh"
                        | "um"
                        | "so"
                        | "and"
                        | "do"
                        | "it"
                        | "that"
                        | "this"
                        | "once"
                        | "more"
                        | "one"
                        | "time"
                        | "re-click"
                        | "reclick"
                )
            });
        if again && (has_click || bare_again) {
            if let Some(e) = self.element(now) {
                return Resolved::Rewrite {
                    text: format!("click {e}"),
                    slot: "element",
                };
            }
            return Resolved::None;
        }
        // "his chat", "her profile", "message him".
        if let Some(i) = w
            .iter()
            .position(|x| POSSESSIVE.contains(&x.as_str()))
            .filter(|i| w.get(i + 1).is_some_and(|n| THINGS.contains(&n.as_str())))
        {
            return match self.person(now) {
                Some(p) => Resolved::Rewrite {
                    text: rewrite(&w, i, i + 1, p),
                    slot: "person",
                },
                None => Resolved::None,
            };
        }
        if let Some(i) = w.iter().position(|x| OBJECT.contains(&x.as_str())) {
            return match self.person(now) {
                Some(p) => Resolved::Rewrite {
                    text: rewrite(&w, i, i + 1, p),
                    slot: "person",
                },
                None => Resolved::None,
            };
        }
        // "click it", "open that one", "select that": the last clicked element.
        let click_at = w.iter().position(|x| CLICK_VERBS.contains(&x.as_str()));
        if let Some(c) = click_at {
            let rest = &w[c + 1..];
            let said_that = rest
                .first()
                .is_some_and(|x| x == "it" || x == "that" || x == "this")
                && rest.len() <= 3
                && rest
                    .iter()
                    .skip(1)
                    .all(|x| matches!(x.as_str(), "one" | "please" | "again"));
            if said_that {
                if let Some(e) = self.element(now) {
                    return Resolved::Rewrite {
                        text: format!("{} {e}", w[c]),
                        slot: "element",
                    };
                }
            }
        }
        Resolved::None
    }
}

/// `w` with words `from..to` replaced by `with` (the original casing of the rest is lost, which
/// the routes do not care about).
fn rewrite(w: &[String], from: usize, to: usize, with: &str) -> String {
    let mut out: Vec<String> = w[..from].to_vec();
    out.push(with.to_string());
    out.extend(w[to.min(w.len())..].iter().cloned());
    let has_verb = out.iter().any(|x| {
        CLICK_VERBS.contains(&x.as_str()) || matches!(x.as_str(), "open" | "message" | "call")
    });
    let s = out.join(" ");
    if has_verb {
        s
    } else {
        format!("select {s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(v: &[&str]) -> Vec<Item> {
        v.iter()
            .enumerate()
            .map(|(i, l)| Item {
                label: (*l).into(),
                r#ref: Some(format!("e{}", i + 1)),
            })
            .collect()
    }

    #[test]
    fn his_chat_after_clicking_a_person_demo_220703() {
        let mut s = Store::default();
        s.note_person(100, "Aryan Bains");
        assert_eq!(
            s.resolve("open his chat", 130, 0),
            Resolved::Rewrite {
                text: "open Aryan Bains chat".into(),
                slot: "person"
            }
        );
        assert_eq!(
            s.resolve("Could you please message him", 130, 0),
            Resolved::Rewrite {
                text: "could you please message Aryan Bains".into(),
                slot: "person"
            }
        );
    }

    #[test]
    fn a_stale_person_is_not_used() {
        let mut s = Store::default();
        s.note_person(0, "Aryan Bains");
        assert_eq!(s.resolve("open his chat", 31 * 60, 0), Resolved::None);
        assert_eq!(
            Store::default().resolve("open his chat", 5, 0),
            Resolved::None
        );
    }

    #[test]
    fn ordinals_use_the_list_in_view_and_click_by_ref_while_the_screen_is_unchanged() {
        let mut s = Store::default();
        s.set_list(10, 4, items(&["Mum", "Priya Sharma", "Aryan Bains"]));
        assert_eq!(
            s.resolve("the second one", 20, 4),
            Resolved::Click {
                r#ref: "e2".into(),
                label: "Priya Sharma".into()
            }
        );
        assert_eq!(
            s.resolve("open the last one", 20, 4),
            Resolved::Click {
                r#ref: "e3".into(),
                label: "Aryan Bains".into()
            }
        );
        // The screen changed: the label is said instead.
        assert_eq!(
            s.resolve("open the second one", 20, 5),
            Resolved::Rewrite {
                text: "open Priya Sharma".into(),
                slot: "list"
            }
        );
        // An old list is not a referent.
        assert_eq!(s.resolve("the second one", 10 + 6 * 60, 4), Resolved::None);
    }

    #[test]
    fn a_list_only_seen_is_not_the_list_after_the_screen_changed() {
        let mut s = Store::default();
        s.set_view(10, 4, items(&["Standup", "Design review", "Dentist"]));
        assert!(matches!(
            s.resolve("click the first one", 20, 4),
            Resolved::Click { .. }
        ));
        // what stands there now is counted on the screen, never named after the old list
        assert_eq!(s.resolve("click the first one", 20, 5), Resolved::None);
    }

    #[test]
    fn again_repeats_the_last_click_and_it_means_that_element() {
        let mut s = Store::default();
        s.note_click(0, "Shorts");
        for (t, want) in [
            ("click it again", "click Shorts"),
            ("re-click the last one", "click Shorts"),
            ("click that", "click Shorts"),
            ("please press it", "press Shorts"),
        ] {
            assert_eq!(
                s.resolve(t, 30, 0),
                Resolved::Rewrite {
                    text: want.into(),
                    slot: "element"
                },
                "{t}"
            );
        }
    }

    #[test]
    fn a_scroll_or_a_long_ramble_is_never_turned_into_a_click() {
        let mut s = Store::default();
        s.note_click(0, "YouTube");
        for t in [
            "Could you please scroll for me again?",
            "Please scroll up for me again.",
            "swipe down once more",
            // the 2026-12-21 demo: a 90-word complaint became "click YouTube"
            "But and once again it it doesn't even understand that for some reason. I don't know. At one point I I ask it to open um YouTube it does. But when I'm trying to click it, uh I mean asking it to click it on the screen for shorts, it's not. I don't know what's the issue.",
        ] {
            assert_eq!(s.resolve(t, 5, 0), Resolved::None, "{t}");
        }
        // a bare "again" still repeats the last click
        assert!(matches!(s.resolve("again", 5, 0), Resolved::Rewrite { .. }));
        assert!(matches!(
            s.resolve("okay do it again please", 5, 0),
            Resolved::Rewrite { .. }
        ));
    }

    #[test]
    fn an_ordinal_with_a_place_is_not_an_item_of_the_list_in_view() {
        let mut s = Store::default();
        s.set_list(0, 0, items(&["Rahul Sharma", "Rahul Verma"]));
        for t in ["click the second option at the bottom", "tap the first tab"] {
            assert_eq!(s.resolve(t, 5, 0), Resolved::None, "{t}");
        }
        assert!(matches!(
            s.resolve("the second one", 5, 0),
            Resolved::Click { .. }
        ));
    }

    #[test]
    fn sends_and_deletes_are_never_rewritten_and_plain_requests_pass() {
        let mut s = Store::default();
        s.note_person(0, "Aryan Bains");
        s.note_click(0, "Shorts");
        for t in [
            "send it",
            "delete that one",
            "send him a message",
            "open Chrome",
            "increase the volume by ten percent",
            "click on Shorts",
        ] {
            assert_eq!(s.resolve(t, 5, 0), Resolved::None, "{t}");
        }
    }

    #[test]
    fn the_store_is_bounded() {
        let mut s = Store::default();
        for i in 0..500 {
            s.note_person(i, &format!("Person {i}"));
            s.set_list(
                i,
                0,
                items(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]),
            );
        }
        assert!(s.people.len() <= 4);
        assert!(s.lists.len() <= 3);
        assert!(s.lists.iter().all(|l| l.items.len() <= MAX_LIST));
    }

    #[test]
    fn the_names_in_view_are_the_person_element_app_and_list() {
        let mut s = Store::default();
        s.note_person(100, "Aryan Rao");
        s.note_click(100, "Send");
        s.note_app(100, "Mail");
        s.set_list(
            100,
            1,
            vec![
                Item {
                    label: "Docs".into(),
                    r#ref: None,
                },
                Item {
                    label: "Pricing".into(),
                    r#ref: None,
                },
            ],
        );
        assert_eq!(
            s.names(120),
            ["Aryan Rao", "Send", "Mail", "Docs", "Pricing"]
        );
        // old things age out
        assert!(s.names(100 + 31 * 60).is_empty());
    }
}

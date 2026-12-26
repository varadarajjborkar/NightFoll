//! Evidence for the values of a planned action.
//!
//! Every action goes through `authorize_and_run`; before anything runs, the values that can be
//! made up are traced to a source: the user's words, what is on the screen or in the tabs, or the
//! site tables that ship with the agent. A web address with a made-up path or a made-up search
//! form is replaced by the real one or by the site itself (and the reply says so), an address
//! nobody mentioned is not opened, and text the agent wrote itself (prompt headings, its own
//! questions) is never a thing to click.

use super::{Agent, CancelToken, RequestReport, Route};
use nf_chains::search::adapters::{Source, TABLE};
use nf_core_types::ToolCall;
use nf_fastpath::{known_domain, lookup_site};
use nf_screen::{is_echo, mask_echo, Element};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Where a value may come from. `said` holds only the user's words; `seen` only what was read
/// from the machine (tab addresses and titles, window titles, screen labels).
pub(crate) struct Sources<'a> {
    pub said: &'a [String],
    pub seen: &'a [String],
}

#[derive(Debug, PartialEq)]
pub(crate) enum Verdict {
    Ok,
    /// Run this address instead; the note (if any) is told to the user.
    Replace(String, Option<&'static str>),
    Refuse(String),
}

pub(crate) const SITE_ONLY: &str =
    "I do not know the address of that page, so I opened the site itself.";

/// How many of the last requests are looked for on the screen.
const HEARD: usize = 4;

/// The user's last requests, shared with the screen reader that masks their echo.
#[derive(Clone, Default)]
pub(crate) struct Heard(Arc<Mutex<VecDeque<String>>>);

impl Heard {
    pub(crate) fn add(&self, request: &str) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.push_back(request.to_string());
        while g.len() > HEARD {
            g.pop_front();
        }
    }

    fn all(&self) -> Vec<String> {
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().cloned().collect()
    }

    /// Mask the printed requests in every screen read of `mcp`.
    pub(crate) fn watch(&self, mcp: &nf_mcp::McpClient) {
        let heard = self.clone();
        mcp.set_outcome_filter(Box::new(move |tool, outcome| {
            let said = heard.all();
            let mask = |v: &mut Value| {
                if let Some(m) = v.as_str().and_then(|t| mask_echo(t, &said)) {
                    *v = Value::String(m);
                }
            };
            match tool {
                "ui_tree" => {
                    if let Some(tree) = outcome.data.get_mut("tree") {
                        mask(tree);
                    }
                }
                "attention_read" => {
                    let trees = outcome.data.get_mut("trees").and_then(Value::as_array_mut);
                    for tree in trees.into_iter().flatten() {
                        if let Some(tree) = tree.get_mut("tree") {
                            mask(tree);
                        }
                    }
                }
                _ => {}
            }
        }));
    }
}

/// Headings of the agent's own prompt and words of its own questions.
const OWN_TEXT: &[&str] = &[
    "the request may refer to them",
    "the last request and what was done",
    "the last requests and what was done",
    "what the request most likely points at",
    "the window in front now",
    "other open apps and browser tabs",
    "machine terms the request names",
    "the task in progress",
    "the spot i found",
    "do you mean",
    "which do you mean",
];

/// Search forms of hosts the adapters do not list.
const MORE_SEARCH: &[&str] = &[
    "https://duckduckgo.com/?q={q}",
    "https://google.com/search?q={q}",
    "https://bing.com/search?q={q}",
];

/// Words a search may add without anyone having said them.
const FILLER: &[&str] = &["the", "and", "for", "with", "from", "how", "what", "are"];

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(if b[i] == b'+' { b' ' } else { b[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An address without scheme, `www.` and the closing slash, host lowercased.
fn bare(url: &str) -> String {
    let u = url.trim();
    let u = u.split_once("://").map_or(u, |(_, r)| r);
    let cut = u.find(['/', '?', '#']).unwrap_or(u.len());
    let host = u[..cut].to_lowercase();
    format!("{}{}", host.trim_start_matches("www."), &u[cut..])
        .trim_end_matches('/')
        .to_string()
}

struct Parts {
    host: String,
    path: String,
    query: String,
}

fn parts(bare: &str) -> Parts {
    let bare = bare.split('#').next().unwrap_or("");
    let (head, query) = bare.split_once('?').unwrap_or((bare, ""));
    let (host, path) = head.split_once('/').unwrap_or((head, ""));
    Parts {
        host: host.to_string(),
        path: path.trim_end_matches('/').to_string(),
        query: query.to_string(),
    }
}

/// The name of a host: "youtube" of "m.youtube.com", "amazon" of "amazon.co.in".
fn name_of(host: &str) -> &str {
    let labels: Vec<&str> = host.split('.').collect();
    let mut i = labels.len().saturating_sub(2);
    if i > 0 && matches!(labels[i], "co" | "com" | "org" | "net" | "ac" | "gov") {
        i -= 1;
    }
    labels.get(i).copied().unwrap_or(host)
}

impl Sources<'_> {
    fn all(&self) -> impl Iterator<Item = &String> {
        self.said.iter().chain(self.seen)
    }

    /// The whole address was said or read.
    fn has_address(&self, b: &str) -> bool {
        let b = b.to_lowercase();
        b.len() >= 4 && self.all().any(|t| t.to_lowercase().contains(&b))
    }

    /// Whether a word of a value was said or read, allowing endings and one wrong letter.
    fn has_word(&self, w: &str) -> bool {
        if w.chars().count() < 3 || FILLER.contains(&w) {
            return true;
        }
        self.all().any(|t| {
            squash(t).contains(w)
                || words(t)
                    .iter()
                    .any(|s| (s.len() >= 3 && w.starts_with(s.as_str())) || near(s, w))
        })
    }

    fn has_host(&self, host: &str) -> bool {
        // "news.ycombinator.com" is a part of a listed domain.
        let parent = host.split_once('.').map(|(_, p)| p);
        if known_domain(host) || parent.is_some_and(|p| p.contains('.') && known_domain(p)) {
            return true;
        }
        let name = squash(name_of(host));
        if name.len() >= 3 && self.all().any(|t| squash(t).contains(&name)) {
            return true;
        }
        self.named_by_the_user(host)
            || self.said.iter().any(|t| {
                let w = words(t);
                (1..=3).any(|n| {
                    w.windows(n).any(|s| {
                        lookup_site(&s.join(" "), false)
                            .is_some_and(|h| bare(&h.domain) == bare(host))
                    })
                })
            })
    }
}

impl Sources<'_> {
    /// Whether the user said the site's name: the name in its address ("x" of "x.com") or
    /// another name the site tables give it ("twitter"), also with one letter misheard.
    fn named_by_the_user(&self, host: &str) -> bool {
        let mut names = vec![name_of(host).to_string()];
        for a in TABLE {
            if let Source::Url(t) = a.source {
                if name_of(&parts(&bare(t)).host) == name_of(host) {
                    names.extend(a.names.iter().map(|n| n.to_string()));
                }
            }
        }
        self.said.iter().any(|t| {
            let w = words(t);
            names.iter().any(|name| {
                let name = words(name);
                !name.is_empty()
                    && w.windows(name.len())
                        .any(|s| s.iter().zip(&name).all(|(a, b)| a == b || near(a, b)))
            })
        })
    }
}

fn near(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len() < 5 || b.len() < 5 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    pre + suf >= a.len().max(b.len()) - 1
}

/// The search form of the site, as (path, key), when the agent knows one.
fn search_forms(host: &str) -> Vec<(String, String)> {
    let adapters = TABLE.iter().filter_map(|a| match a.source {
        Source::Url(t) => Some(t),
        _ => None,
    });
    adapters
        .chain(MORE_SEARCH.iter().copied())
        .filter_map(|t| {
            let p = parts(&bare(t));
            let (key, _) = p.query.split_once("={q}")?;
            (name_of(&p.host) == name_of(host)).then(|| (p.path.clone(), key.to_string()))
        })
        .collect()
}

/// Whether a web address is supported by a source, and what to run if it is not.
pub(crate) fn url(url: &str, src: &Sources<'_>) -> Verdict {
    let lower = url.trim().to_lowercase();
    let web = !lower.contains(':') || lower.starts_with("http") || lower.contains(".com:");
    let b = bare(url);
    let p = parts(&b);
    if !web || !p.host.contains('.') || src.has_address(&b) {
        return Verdict::Ok;
    }
    let refuse = || Verdict::Refuse(format!("I have not seen the address {}.", p.host));
    if !src.has_host(&p.host) {
        return refuse();
    }
    if p.path.is_empty() && p.query.is_empty() {
        return Verdict::Ok;
    }
    let root = format!("https://{}", p.host);
    let pairs: Vec<(&str, String)> = p
        .query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k, decode(v)))
        .collect();
    let searched = pairs.iter().find(|(k, _)| {
        matches!(
            *k,
            "q" | "query" | "search" | "search_query" | "k" | "keywords"
        )
    });
    if let Some((key, value)) = searched {
        if words(value).iter().all(|w| src.has_word(w)) {
            let forms = search_forms(&p.host);
            if forms.is_empty() || forms.iter().any(|(path, k)| *path == p.path && k == key) {
                return Verdict::Ok;
            }
            let (path, k) = &forms[0];
            let v = nf_chains::search::adapters::encode(value);
            let path = if path.is_empty() {
                String::new()
            } else {
                format!("/{path}")
            };
            return Verdict::Replace(format!("{root}{path}?{k}={v}"), None);
        }
        return Verdict::Replace(root, Some(SITE_ONLY));
    }
    let path_said = p.query.is_empty()
        && p.path
            .split('/')
            .all(|seg| words(&decode(seg)).iter().all(|w| src.has_word(w)));
    if path_said {
        Verdict::Ok
    } else {
        Verdict::Replace(root, Some(SITE_ONLY))
    }
}

/// Whether a click or type target is taken from the agent's own text: a prompt heading or one of
/// its own questions, not said by the user and not on the screen.
pub(crate) fn own_text_target(target: &str, src: &Sources<'_>) -> bool {
    let t = target.to_lowercase();
    OWN_TEXT
        .iter()
        .any(|own| t.contains(own) && !src.all().any(|s| s.to_lowercase().contains(own)))
}

const COUNTS: &[&str] = &[
    "two", "three", "four", "five", "six", "seven", "eight", "nine",
];

/// The number of tabs or windows the request counts: "the two tabs", "3 windows".
fn asked_count(request: &str) -> Option<(usize, &'static str)> {
    let w = words(request);
    let (at, thing) = w.iter().enumerate().find_map(|(i, x)| match x.as_str() {
        "tabs" => Some((i, "tabs")),
        "windows" => Some((i, "windows")),
        _ => None,
    })?;
    // The number stands just before the thing: "two tabs", "two of the tabs".
    w[at.saturating_sub(3)..at]
        .iter()
        .find_map(|x| {
            let n = COUNTS.iter().position(|c| c == x).map(|p| p + 2);
            n.or_else(|| x.parse().ok().filter(|n| (2..=20).contains(n)))
        })
        .map(|n| (n, thing))
}

/// What to add when fewer things were closed than the request counted.
pub(crate) fn shortfall(request: &str, closed: usize) -> Option<String> {
    let (asked, thing) = asked_count(request)?;
    (closed > 0 && closed < asked)
        .then(|| format!("You asked for {asked} {thing}; only {closed} closed."))
}

/// Tabs and windows closed by the calls that worked, as `(tool, summary)`.
pub(crate) fn closed_count<'a>(done: impl Iterator<Item = (&'a str, &'a str)>) -> usize {
    done.filter(|(tool, _)| matches!(*tool, "browser_tab_close" | "window_close"))
        .map(|(_, s)| {
            s.strip_prefix("Closed ")
                .and_then(|r| r.split_once(' '))
                .and_then(|(n, _)| n.parse().ok())
                .unwrap_or(1)
        })
        .sum()
}

/// Verbs that open a command.
const COMMAND_VERBS: &[&str] = &[
    "open",
    "close",
    "click",
    "select",
    "choose",
    "scroll",
    "type",
    "write",
    "search",
    "find",
    "play",
    "pause",
    "resume",
    "send",
    "go",
    "switch",
    "show",
    "hide",
    "turn",
    "set",
    "increase",
    "decrease",
    "raise",
    "lower",
    "reduce",
    "minimise",
    "minimize",
    "maximise",
    "maximize",
    "mute",
    "unmute",
    "press",
    "hit",
    "move",
    "drag",
    "copy",
    "paste",
    "delete",
    "remove",
    "quit",
    "reload",
    "refresh",
    "zoom",
    "put",
    "add",
    "create",
    "make",
    "take",
    "start",
    "stop",
    "launch",
    "focus",
    "save",
    "rename",
    "message",
    "reply",
    "check",
    "read",
    "tap",
    "skip",
    "like",
    "unlike",
    "download",
    "install",
    "empty",
    "lock",
    "subscribe",
    "unsubscribe",
    "follow",
    "unfollow",
    "archive",
    "rotate",
    "crop",
    "enable",
    "disable",
    "undo",
    "redo",
    "print",
    "filter",
    "bookmark",
];
/// Verbs that are as often the name of a thing ("the call was great"): a request when what they
/// act on follows at once ("sort these by price").
const LOOSE_VERBS: &[&str] = &[
    "sort", "flag", "star", "mark", "share", "call", "book", "cancel", "change", "drop", "get",
    "give", "let", "pin", "swap", "fill",
];
const DETERMINERS: &[&str] = &[
    "the", "this", "that", "these", "those", "it", "my", "all", "a", "an", "me", "them", "him",
    "her", "us",
];
/// Sounds and lead-ins that may stand before the verb.
const LEAD_INS: &[&str] = &[
    "uh", "um", "okay", "ok", "yeah", "yes", "so", "and", "then", "now", "anyway", "anyways", "no",
    "well", "hey", "please", "also", "just", "quickly", "kindly", "actually", "alright",
];
/// Words that turn a verb into a request wherever they stand.
const FRAMES: &[&str] = &[
    "could you",
    "can you",
    "would you",
    "will you",
    "i want you to",
    "i need you to",
    "i'm asking you to",
    "i am asking you to",
    "i would like you to",
    "i'd like you to",
    "let's",
    "please",
];

/// Whether a dialog is open and the utterance holds the whole name of a button, of two words or more: "not now,
/// remind me about this later" over a dialog with "Remind Me Later".
pub(crate) fn names_option(utterance: &str, els: &[nf_screen::Element]) -> bool {
    let split = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let said = split(utterance);
    let open = els
        .iter()
        .any(|e| matches!(e.role.as_str(), "Sheet" | "Dialog" | "Popover"));
    open && els
        .iter()
        .filter(|e| e.role == "Button" && e.enabled)
        .any(|e| {
            let l = split(&e.label);
            let mut rest = said.iter();
            l.len() >= 2 && l.len() <= 6 && l.iter().all(|w| rest.any(|x| x == w))
        })
}

/// "And the email is devika at example dot org" over a form with a box "Email": what goes into a
/// box is said, not remarked.
pub(crate) fn fills_a_box(utterance: &str, els: &[nf_screen::Element]) -> bool {
    let split = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .replace("'s", " is")
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let said = split(utterance);
    let boxes: Vec<Vec<String>> = els
        .iter()
        .filter(|e| e.enabled && e.is_text_input())
        .map(|e| split(&e.label))
        .collect();
    // One box alone is a search or a chat; a form has more.
    boxes.len() > 1
        && said.iter().enumerate().any(|(i, w)| {
            w.len() > 3
                && !matches!(w.as_str(), "your" | "search" | "with" | "this" | "that")
                && boxes.iter().flatten().any(|b| b == w)
                && said.get(i + 1).is_some_and(|n| n == "is")
                && said.len() > i + 2
                && !utterance.trim_end().ends_with('?')
        })
}

/// Whether the words plainly ask for an action: a command clause ("close that tab"), a polite
/// frame with a verb ("could you open it"), what was not done ("you didn't open it") or a correction ("no, the other one"). Such a request
/// is never vetoed by the model's "was anything asked".
pub(crate) fn clearly_asks(utterance: &str) -> bool {
    if nf_chains::gate::says_not_done(utterance) {
        return true;
    }
    let said_no = utterance
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("no"));
    utterance
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split(['.', '?', '!', ',', ';'])
        .any(|clause| {
            let w: Vec<&str> = clause
                .split(|c: char| !(c.is_alphanumeric() || c == '\''))
                .filter(|w| !w.is_empty())
                .collect();
            let at = w.iter().position(|x| !LEAD_INS.contains(x));
            let command = at.is_some_and(|i| {
                w.get(i + 1).is_some_and(|next| {
                    // "like when we were in college" compares; "like this one" asks.
                    let compares = w[i] == "like" && !DETERMINERS.contains(next);
                    (COMMAND_VERBS.contains(&w[i]) && !compares)
                        || (LOOSE_VERBS.contains(&w[i]) && DETERMINERS.contains(next))
                })
            });
            let text = format!(" {} ", w.join(" "));
            let framed = FRAMES.iter().any(|f| {
                text.split_once(&format!(" {f} ")).is_some_and(|(_, rest)| {
                    rest.split(' ').take(4).any(|x| COMMAND_VERBS.contains(&x))
                })
            });
            // "no, I said the other tab": what was said before is asked for again.
            let again = at.is_some_and(|i| {
                w[i] == "i"
                    && w.get(i + 1)
                        .is_some_and(|v| ["said", "asked", "meant", "told"].contains(v))
                    && w.len() > i + 2
                    && said_no
            });
            // "I asked you to close the assistant": it was not done, and is asked for once more.
            let repeated = at.is_some_and(|i| {
                w[i] == "i"
                    && w.get(i + 1).is_some_and(|v| ["asked", "told"].contains(v))
                    && w.get(i + 2) == Some(&"you")
                    && w.get(i + 3) == Some(&"to")
                    && w.get(i + 4).is_some_and(|v| COMMAND_VERBS.contains(v))
                    && !w[i + 4..]
                        .windows(2)
                        .any(|p| matches!(p[0], "and" | "but") && matches!(p[1], "you" | "it"))
            });
            // "Timer for one hour": the thing first, then how it is to be set.
            let thing = at.is_some_and(|i| {
                matches!(w[i], "timer" | "alarm" | "reminder")
                    && w.get(i + 1)
                        .is_some_and(|n| matches!(*n, "for" | "at" | "in" | "to"))
                    && w.len() > i + 2
            });
            command
                || thing
                || framed
                || again
                || repeated
                || text.contains(" the other one ")
                || text.starts_with(" not that ")
        })
}

/// Words that carry a task on: "further down", "the next one", "that one instead".
const GOES_ON: &[&str] = &[
    "further", "farther", "more", "next", "previous", "back", "down", "up", "again", "another",
    "instead", "same", "first", "second", "third", "fourth", "last", "top", "bottom", "one",
];
/// Words that take note of what was just done.
const NODS: &[&str] = &[
    "right", "oh", "ah", "hmm", "great", "nice", "cool", "perfect", "good", "wow",
];
/// Openings of a remark about how things are.
const REMARK_OPENERS: &[&str] = &[
    "it", "it's", "its", "this", "that's", "thats", "you", "why", "how", "what", "i", "i'm", "we",
    "they", "he", "she", "there's", "so",
];

/// Whether words said while a task is under way carry it on: they ask or correct, or they are a
/// short sentence, not a remark, that points further or names something on the screen.
pub(crate) fn moves_on<'a>(utterance: &str, labels: impl Iterator<Item = &'a str>) -> bool {
    if nf_chains::gate::has_request(utterance) || nf_chains::gate::is_correction(utterance) {
        return true;
    }
    let words = |s: &str| -> Vec<String> {
        s.to_lowercase()
            .replace('\u{2019}', "'")
            .split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let mut said = words(utterance);
    let lead = said
        .iter()
        .take_while(|w| LEAD_INS.contains(&w.as_str()) || NODS.contains(&w.as_str()))
        .count();
    said.drain(..lead);
    let remark = said
        .first()
        .is_none_or(|w| REMARK_OPENERS.contains(&w.as_str()));
    if remark || said.len() > 7 {
        return false;
    }
    said.iter().any(|w| GOES_ON.contains(&w.as_str()))
        || labels
            .flat_map(words)
            .any(|l| l.len() > 3 && said.contains(&l))
}

/// Past forms that make "I ..." a report of something done.
const DONE_VERBS: &[&str] = &[
    "opened", "closed", "clicked", "typed", "searched", "sent", "turned", "set", "moved",
    "scrolled", "pressed", "deleted", "switched", "quit", "saved", "played", "paused", "selected",
    "started", "stopped", "checked", "open", "close", "click", "type", "search", "send", "did",
];

/// A reply that says what the agent did, or did not do, or will do. Only the record of actions
/// may say that, so the model's sentence is replaced by it. `last` is the summary of the last
/// action that worked.
pub(crate) fn own_claim(reply: &str, last: Option<&str>) -> Option<String> {
    let mut claims_done = false;
    let mut promises = false;
    for sentence in reply.split(['.', '!', ',', ';']) {
        let w: Vec<String> = sentence
            .replace('\u{2019}', "'")
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let Some(at) = w
            .iter()
            .position(|x| x == "i" || x == "i've" || x == "i'll")
        else {
            continue;
        };
        let rest: Vec<&str> = w[at + 1..].iter().map(String::as_str).collect();
        match (w[at].as_str(), rest.first().copied()) {
            ("i'll", _) | ("i", Some("will")) => promises = true,
            // "I did not open it", "I have closed it", "I opened it".
            ("i", Some("did")) if matches!(rest.get(1), Some(&"not")) => claims_done = true,
            ("i", Some("didn't")) => claims_done = true,
            ("i" | "i've", Some(v)) => {
                let v = if v == "have" || v == "already" || v == "just" {
                    rest.get(1).copied().unwrap_or("")
                } else {
                    v
                };
                // "I open apps for you" describes; only a past form or "did" reports.
                claims_done |= (v.ends_with("ed") || matches!(v, "set" | "quit" | "sent" | "did"))
                    && DONE_VERBS.contains(&v);
            }
            _ => {}
        }
    }
    if claims_done {
        return Some(match last {
            Some(l) => format!("The last thing I did: {l}"),
            None => "I have not done anything yet.".into(),
        });
    }
    promises.then(|| "Okay.".into())
}

/// Whether the request says to go to the thing of this name.
fn goes_to(request: &str, label: &str) -> bool {
    let (r, l) = (words(request), words(label));
    !l.is_empty()
        && r.iter().enumerate().any(|(i, x)| {
            x == "go"
                && r[i + 1..]
                    .iter()
                    .position(|x| !matches!(x.as_str(), "to" | "the" | "back" | "h"))
                    .is_some_and(|k| r[i + 1 + k..].starts_with(&l))
        })
}

/// The scroll that a request asks for when its plan only clicks: "scroll up for the notes panel"
/// must not press the panel. `None` unless the words ask to scroll, one way, and nothing else.
pub(crate) fn scroll_instead(call: &ToolCall, request: &str) -> Option<ToolCall> {
    let w = words(request);
    let has = |x: &str| w.iter().any(|y| y == x);
    let other = ["click", "select", "press", "tap", "open", "choose"];
    if call.name != "ui_click" || !has("scroll") || other.iter().any(|x| has(x)) {
        return None;
    }
    let dy = match (has("up"), has("down")) {
        (true, false) => -5,
        (false, true) => 5,
        _ => return None,
    };
    let mut args = serde_json::json!({ "dy": dy });
    for k in ["ref", "x", "y"] {
        if let Some(v) = call.arguments.get(k) {
            args[k] = v.clone();
        }
    }
    Some(ToolCall::new("ui_scroll", args))
}

/// The smallest element under a screen point.
fn element_at(elements: &[Element], x: i64, y: i64) -> Option<&Element> {
    elements
        .iter()
        .filter_map(|e| e.frame.map(|f| (e, f)))
        .filter(|(_, (l, t, w, h))| x >= *l && x < l + w && y >= *t && y < t + h)
        .min_by_key(|(_, (_, _, w, h))| w * h)
        .map(|(e, _)| e)
}

/// The element a click lands on: its ref, or the one under its point.
fn clicked<'a>(call: &ToolCall, elements: &'a [Element]) -> Option<&'a Element> {
    if call.name != "ui_click" {
        return None;
    }
    if let Some(r) = call.arguments.get("ref").and_then(Value::as_str) {
        return elements.iter().find(|e| e.r#ref == r);
    }
    let x = call.arguments.get("x")?.as_f64()?;
    let y = call.arguments.get("y")?.as_f64()?;
    element_at(elements, x as i64, y as i64)
}

/// The targets of a call that name something on the screen in words.
pub(crate) fn screen_targets(call: &ToolCall) -> Vec<&str> {
    call.arguments
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .filter_map(Value::as_str)
        .filter(|s| s.starts_with("screen:"))
        .collect()
}

const URL_TOOLS: &[&str] = &["browser_open_url", "browser_tab_new"];

impl Agent {
    /// What was read from the machine for this request. The window of the app the agent runs in
    /// shows the agent's own words, so its contents are not a source.
    fn seen_now(&self) -> Vec<String> {
        let snap = self.context_snapshot();
        let host = snap.frontmost_app.as_deref().is_some_and(|f| {
            let g = self.host_apps.lock().unwrap_or_else(|e| e.into_inner());
            g.iter().any(|h| h.eq_ignore_ascii_case(f))
        });
        let mut seen: Vec<String> = [snap.browser_url, snap.tab_title, snap.window_title]
            .into_iter()
            .flatten()
            .collect();
        if !host {
            for e in self.px.last_elements() {
                seen.extend([e.label, e.value].into_iter().filter(|s| !s.is_empty()));
            }
        }
        let g = self.mlock();
        if let Some(t) = g.machine.as_ref().and_then(|(m, _, _)| m.tabs.as_ref()) {
            for tab in &t.tabs {
                seen.extend([tab.url.clone(), tab.title.clone()]);
            }
        }
        seen
    }

    /// Check the values of a plan against their sources. Calls with no source are fixed or
    /// dropped; `false` means nothing is left to run and the report says why.
    pub(super) async fn check_evidence(
        &self,
        calls: &mut Vec<ToolCall>,
        request: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        // The fast path builds its addresses from the site tables and its own offers; an address
        // is made up only where a model wrote it.
        let written = rep.route != Route::Fast;
        let address = |c: &ToolCall| {
            (written && URL_TOOLS.contains(&c.name.as_str()))
                .then(|| c.arguments.get("url").and_then(Value::as_str))
                .flatten()
                .map(str::to_string)
        };
        if !calls
            .iter()
            .any(|c| c.name == "ui_click" || address(c).is_some() || !screen_targets(c).is_empty())
        {
            return true;
        }
        let mut said = self.sal_requests();
        said.push(request.to_string());
        let heard = self
            .last_said
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        said.extend(heard);
        let elements = self.px.last_elements();
        let mut seen = self.seen_now();
        // An address that looks unsupported is checked once against the tabs as they are now.
        let unsupported = calls.iter().filter_map(&address).any(|u| {
            let src = Sources {
                said: &said,
                seen: &seen,
            };
            url(&u, &src) != Verdict::Ok
        });
        if unsupported {
            for tab in self.tabs_of("", cancel).await.unwrap_or_default() {
                seen.extend([tab.url, tab.title]);
            }
        }
        let src = Sources {
            said: &said,
            seen: &seen,
        };
        let mut why: Option<String> = None;
        let mut keep = Vec::with_capacity(calls.len());
        for mut call in calls.drain(..) {
            if clicked(&call, &elements).is_some_and(|e| is_echo(&e.role, &e.label, &said)) {
                rep.refusals.push(format!(
                    "{}: the target repeats the request (evidence.echo)",
                    call.name
                ));
                why.get_or_insert(
                    "I did not click: the only match on the screen was your own words.".into(),
                );
                continue;
            }
            // "... the scrolling I spoke of, go to home": what is pressed was named, and is pressed.
            let named = clicked(&call, &elements).is_some_and(|e| goes_to(request, &e.label));
            if let Some(scroll) = scroll_instead(&call, request).filter(|_| !named) {
                rep.rules.push("evidence.click_to_scroll".into());
                call = scroll;
            }
            let own = screen_targets(&call)
                .iter()
                .any(|t| own_text_target(t, &src));
            // A scroll with a made-up pane still has a plain meaning: the window in front.
            if own && call.name == "ui_scroll" {
                if let Some(o) = call.arguments.as_object_mut() {
                    o.remove("ref");
                    rep.rules.push("evidence.scroll_target_dropped".into());
                }
            } else if own {
                rep.refusals.push(format!(
                    "{}: own text as target (evidence.target)",
                    call.name
                ));
                why.get_or_insert("I could not find that on the screen.".into());
                continue;
            }
            if let Some(a) = address(&call) {
                match url(&a, &src) {
                    Verdict::Ok => {}
                    Verdict::Replace(to, note) => {
                        rep.rules.push("evidence.url_replaced".into());
                        call.arguments["url"] = Value::String(to);
                        rep.guards.extend(note.map(str::to_string));
                    }
                    Verdict::Refuse(reason) => {
                        rep.refusals
                            .push(format!("{}: {reason} (evidence.url)", call.name));
                        why.get_or_insert(format!(
                            "I did not open it. {reason} Say the name of the site."
                        ));
                        continue;
                    }
                }
            }
            keep.push(call);
        }
        *calls = keep;
        if !calls.is_empty() {
            return true;
        }
        let said = why.unwrap_or_else(|| "I did not find what that names.".into());
        rep.route = Route::Reply;
        rep.message = said.clone();
        rep.reply = Some(said);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_for_a_box_of_the_form_is_asked_for() {
        let form = nf_screen::parse_tree(
            "e1 TextField \"Your name\" @10,10,200,30\ne2 TextField \"Email\" @10,60,200,30",
        );
        assert!(fills_a_box(
            "And the email is devika at example dot org.",
            &form
        ));
        assert!(!fills_a_box("Is the email right?", &form));
        assert!(!fills_a_box("That email was long", &form));
        assert!(!fills_a_box("And the email is long", &form[..1]));
        assert!(clearly_asks(
            "Timer for one hour and, uh, no sorry, one and a half hours."
        ));
        assert!(!clearly_asks("The timer is nearly done"));
        assert!(!clearly_asks(
            "Yeah, on repeat, like when we were in college."
        ));
        assert!(clearly_asks("Okay, like this video"));
    }

    fn check(u: &str, said: &str, seen: &[&str]) -> Verdict {
        let said = vec![said.to_string()];
        let seen: Vec<String> = seen.iter().map(|s| s.to_string()).collect();
        url(
            u,
            &Sources {
                said: &said,
                seen: &seen,
            },
        )
    }

    fn replaced(u: &str, note: Option<&'static str>) -> Verdict {
        Verdict::Replace(u.to_string(), note)
    }

    #[test]
    fn made_up_search_form_becomes_the_real_one() {
        assert_eq!(
            check(
                "youtube.com/search?query=Marvel+Comics",
                "search for Marvel Comics on YouTube",
                &[]
            ),
            replaced(
                "https://youtube.com/results?search_query=Marvel+Comics",
                None
            )
        );
        assert_eq!(
            check(
                "https://en.wikipedia.org/search?q=black+holes",
                "look up black holes on wikipedia",
                &[]
            ),
            replaced(
                "https://en.wikipedia.org/w/index.php?search=black+holes",
                None
            )
        );
    }

    #[test]
    fn made_up_path_opens_the_site_and_says_so() {
        assert_eq!(
            check("github.com/settings/tokens/new", "open github", &[]),
            replaced("https://github.com", Some(SITE_ONLY))
        );
        assert_eq!(
            check(
                "youtube.com/results?search_query=cooking+with+gordon",
                "open youtube",
                &[]
            ),
            replaced("https://youtube.com", Some(SITE_ONLY))
        );
    }

    #[test]
    fn address_nobody_mentioned_is_not_opened() {
        assert!(matches!(
            check("zorblat-pay.io/login", "open my payments", &[]),
            Verdict::Refuse(_)
        ));
        assert!(matches!(
            check("https://qwertzu.example", "show me the thing", &[]),
            Verdict::Refuse(_)
        ));
    }

    #[test]
    fn a_site_the_user_named_is_a_source_for_its_address() {
        for (address, said) in [
            (
                "https://x.com",
                "open Safari, then open twitter and search for a keyboard",
            ),
            ("https://x.com", "open Edge phir open x phir search rust"),
            ("x.com", "go to Twitter"),
            ("https://www.linkedin.com", "open linked in for me"),
            ("https://github.com", "open the githup page"),
        ] {
            assert_eq!(check(address, said, &[]), Verdict::Ok, "{address} {said}");
        }
        assert!(matches!(
            check("https://x.com", "open the next tab", &[]),
            Verdict::Refuse(_)
        ));
    }

    #[test]
    fn supported_addresses_stay() {
        for (u, said, seen) in [
            ("youtube.com", "open youtube", vec![]),
            (
                "https://www.youtube.com/results?search_query=lofi+beats",
                "play some lofi beats",
                vec![],
            ),
            ("https://news.ycombinator.com", "open hacker news", vec![]),
            (
                "https://google.com/search?q=weather+in+pune",
                "what's the weather in Pune",
                vec![],
            ),
            ("github.com/rust-lang", "go to github rust lang", vec![]),
            (
                "https://intra.acme-team.dev/board/42",
                "open the board",
                vec!["https://intra.acme-team.dev/board/42 Sprint board"],
            ),
            (
                "https://duckduckgo.com/?q=%5Cacme",
                "open the acme website",
                vec![],
            ),
            ("file:///tmp/a.pdf", "open it", vec![]),
        ] {
            assert_eq!(check(u, said, &seen), Verdict::Ok, "{u}");
        }
    }

    #[test]
    fn words_that_carry_a_task_on() {
        let labels = ["Inbox", "Ananya Rao", "Downloads"];
        for said in [
            "further down",
            "the next one",
            "a bit more",
            "okay, back",
            "that one",
            "the second result",
            "Ananya.",
            "downloads folder",
            "and then the last one",
        ] {
            assert!(moves_on(said, labels.into_iter()), "{said}");
        }
        for said in [
            "it keeps going down by itself",
            "why is it so slow",
            "that was quick",
            "I am going to get some food",
            "nice weather today",
            "you are getting better",
            "the meeting ran long yesterday and nobody said why",
        ] {
            assert!(!moves_on(said, labels.into_iter()), "{said}");
        }
    }

    #[test]
    fn a_counted_close_that_fell_short_says_so() {
        assert_eq!(
            shortfall("please close the two tabs", 1).as_deref(),
            Some("You asked for 2 tabs; only 1 closed.")
        );
        assert!(shortfall("shut the last 3 of the windows", 2).is_some());
        assert_eq!(shortfall("please close the two tabs", 2), None);
        assert_eq!(shortfall("close this tab", 1), None);
        assert_eq!(shortfall("I have two monitors, close the tabs", 1), None);
        // Nothing closed is a failure the report already states.
        assert_eq!(shortfall("close two tabs", 0), None);
        let done = [
            ("browser_tab_close", "Closed 2 tab(s): A, B."),
            ("window_close", "Closed the window."),
            ("app_open", "Opened Notes."),
        ];
        assert_eq!(closed_count(done.into_iter()), 3);
    }

    #[test]
    fn what_the_agent_did_comes_from_the_record() {
        let last = Some("Opened youtube.com.");
        for reply in [
            "I did not open a new tab.",
            "I opened youtube.com.",
            "I've already closed it.",
            "Sure, I have sent the message.",
        ] {
            assert_eq!(
                own_claim(reply, last).as_deref(),
                Some("The last thing I did: Opened youtube.com."),
                "{reply}"
            );
        }
        assert_eq!(
            own_claim("I closed the tab.", None).as_deref(),
            Some("I have not done anything yet.")
        );
        assert_eq!(
            own_claim("Okay, I will make the output more structured.", last).as_deref(),
            Some("Okay.")
        );
        for reply in [
            "Which tab do I close?",
            "I can't set up a VM yet.",
            "I could not find it.",
            "I need the name of the file.",
            "Okay.",
            "Volume is at 40 percent.",
        ] {
            assert_eq!(own_claim(reply, last), None, "{reply}");
        }
    }

    #[test]
    fn plain_requests_are_never_put_to_the_veto() {
        for said in [
            "Could you please open the settings?",
            "Uh, okay, close that tab.",
            "This is slow. Scroll down the list.",
            "I want you to send it.",
            "No, the other one.",
            "please go back",
            "no, I said the second tab",
            "No no, I meant the blue one.",
            "You did not open the editor.",
        ] {
            assert!(clearly_asks(said), "{said}");
        }
        for said in [
            "You never get the simple ones right.",
            "Why are you clicking on that?",
            "Yeah, we should set this up on the other machine some day.",
            "It is really getting worse.",
            "Just fix it.",
            "Open.",
            "Well, that works.",
        ] {
            assert!(!clearly_asks(said), "{said}");
        }
    }

    /// `NF_UTTERANCES=in NF_VERDICTS=out cargo test verdicts -- --ignored`, one utterance a line.
    #[test]
    #[ignore = "measurement, not a test"]
    fn verdicts() {
        let (Ok(i), Ok(o)) = (std::env::var("NF_UTTERANCES"), std::env::var("NF_VERDICTS")) else {
            return;
        };
        let text = std::fs::read_to_string(i).unwrap_or_default();
        let out: String = text
            .lines()
            .map(|l| format!("{}\n", u8::from(clearly_asks(l))))
            .collect();
        let _ = std::fs::write(o, out);
    }

    /// See `evals/asked/run.py`: what the code alone says of each follow-up sentence.
    #[test]
    #[ignore = "measurement, not a test"]
    fn followup_verdicts() {
        let (Ok(i), Ok(o)) = (std::env::var("NF_FOLLOWUPS"), std::env::var("NF_VERDICTS")) else {
            return;
        };
        let out: String = std::fs::read_to_string(i)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .map(|r| {
                let say = r["say"].as_str().unwrap_or("");
                let labels = r["labels"].as_array().cloned().unwrap_or_default();
                let labels = labels.iter().filter_map(|x| x.as_str());
                format!("{}\n", u8::from(clearly_asks(say) || moves_on(say, labels)))
            })
            .collect();
        let _ = std::fs::write(o, out);
    }

    #[test]
    fn a_scroll_request_never_presses_the_pane_it_names() {
        let click = ToolCall::new("ui_click", serde_json::json!({ "ref": "e12" }));
        let got = scroll_instead(&click, "scroll up for the notes panel").unwrap();
        assert_eq!(got.name, "ui_scroll");
        assert_eq!(got.arguments, serde_json::json!({ "dy": -5, "ref": "e12" }));
        for said in [
            "click the scroll up button",
            "scroll up and then down",
            "open the notes panel",
        ] {
            assert!(scroll_instead(&click, said).is_none(), "{said}");
        }
    }

    #[test]
    fn own_text_is_no_target() {
        let said = vec!["plan a long demo".to_string()];
        let seen = vec!["Send".to_string()];
        let src = Sources {
            said: &said,
            seen: &seen,
        };
        assert!(own_text_target(
            "screen:the last request and what was done; the request may refer to them",
            &src
        ));
        assert!(own_text_target("screen:the spot I found at the top", &src));
        assert!(!own_text_target("screen:the Send button", &src));
        let said = vec!["click the do you mean link".to_string()];
        let src = Sources {
            said: &said,
            seen: &[],
        };
        assert!(!own_text_target("screen:the do you mean link", &src));
    }
}

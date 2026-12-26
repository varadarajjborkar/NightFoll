//! Act, look, continue. A request is over when the screen shows it, not when the first step ran.
//!
//! "Set a timer for four minutes" pressed Timers and stopped; "open the older draft" selected the
//! file and stopped. After a request whose last step was a click, a key or typing, the screen is
//! read again and the model is asked what is still missing and which one control does it. Up to
//! [`MAX_STEPS`] further steps run, each through the same guards as any other call.
//!
//! The request is repeated on every look, with a line of what is done and what the last commands
//! were. A step that changed nothing is said to have changed nothing, screen text is data and
//! never an instruction, and a long list keeps the focused control and everything the request
//! names.

use super::parts::{another_page, is_a_form, wants_it_taken};
use super::*;
use nf_screen::Element;
use std::collections::{HashSet, VecDeque};

/// Further steps after the first plan.
const MAX_STEPS: usize = 8;
/// Controls and texts shown to the model; a longer list is cut by relevance.
const MAX_LISTED: usize = 100;

pub(super) const FILLERS: &[&str] = &[
    "uh", "um", "okay", "ok", "so", "and", "yeah", "well", "then", "now", "also", "hey", "please",
    "can", "could", "would", "will", "you", "just", "actually", "wait", "no", "oh", "kindly",
];
/// Requests that one press, key or scroll fulfils, whatever it leads to.
const SINGLE: &[&str] = &[
    "click", "tap", "press", "hit", "scroll", "close", "quit", "hide", "minimize", "minimise",
    "maximize", "maximise", "go", "back", "next", "previous", "pause", "play", "resume", "mute",
    "unmute", "undo", "redo", "copy", "zoom", "refresh", "reload", "swipe", "stop", "skip", "like",
    "dismiss", "cancel", "select",
];

/// A press that is hard to take back, by the words of its label, and the words of a request that
/// ask for it.
const COMMITS: &[(&[&str], &[&str])] = &[
    (
        &[
            "delete", "remove", "erase", "trash", "discard", "empty", "clear",
        ],
        &[
            "delet", "remov", "eras", "trash", "bin", "rid", "discard", "empt", "clear", "throw",
            "wipe",
        ],
    ),
    (
        &[
            "buy",
            "pay",
            "order",
            "purchase",
            "checkout",
            "subscribe",
            "book",
            "donate",
        ],
        &[
            "buy", "pay", "order", "purchas", "check", "subscrib", "book", "donat",
        ],
    ),
    (
        &[
            "send", "post", "submit", "share", "publish", "reply", "tweet",
        ],
        &[
            "send", "post", "submit", "shar", "publish", "repl", "tweet", "messag", "tell", "text",
        ],
    ),
    (
        &[
            "uninstall",
            "reset",
            "restart",
            "shut",
            "block",
            "unfollow",
            "leave",
            "sign",
            "log",
        ],
        &[
            "uninstall",
            "reset",
            "restart",
            "shut",
            "block",
            "unfollow",
            "leav",
            "sign",
            "log",
            "off",
        ],
    ),
    (
        &["quit", "close", "exit"],
        &["quit", "clos", "exit", "kill", "shut", "end", "stop"],
    ),
];

pub(super) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The words of the request from its verb on: "Um, I want you to press the plus sign" and "go
/// ahead and press the plus sign" are both "press the plus sign".
pub(super) fn order(goal: &str) -> Vec<String> {
    const LEADS: &[&[&str]] = &[
        &["i", "want", "you", "to"],
        &["i", "need", "you", "to"],
        &["i", "d", "like", "you", "to"],
        &["i", "would", "like", "you", "to"],
        &["i", "want", "to"],
        &["i", "wanted", "you", "to"],
        &["i", "wanted", "to"],
        &["i", "need", "to"],
        &["i", "meant", "to"],
        &["i", "m", "trying", "to"],
        &["i", "am", "trying", "to"],
        &["i", "was", "trying", "to"],
        &["i", "d", "like", "to"],
        &["i", "would", "like", "to"],
        &["go", "ahead", "and"],
        &["go", "ahead"],
        &["ahead", "and"],
        &["go", "on", "and"],
        &["i", "d", "say"],
        &["i", "would", "say"],
        &["let", "me", "have", "you"],
        &["let", "s", "have", "you"],
        &["try", "to"],
        &["try", "and"],
        &["let", "s"],
        &["on", "this", "screen"],
        &["on", "the", "screen"],
        &["on", "this", "page"],
        &["in", "this", "window"],
        &["we"],
        &["alright"],
        &["anyway"],
        &["anyways"],
        &["like"],
    ];
    let w = words(goal);
    let mut rest = &w[..];
    loop {
        let n = rest
            .iter()
            .take_while(|x| FILLERS.contains(&x.as_str()))
            .count();
        let mut after = &rest[n..];
        // "I I want you to".
        while after.len() > 1 && after[0] == "i" && after[1] == "i" {
            after = &after[1..];
        }
        let lead = LEADS
            .iter()
            .find(|l| after.len() > l.len() && l.iter().zip(after).all(|(a, b)| a == b))
            .map_or(0, |l| l.len());
        let done = rest.len() == after.len() && lead == 0;
        rest = &after[lead..];
        if done {
            return rest.to_vec();
        }
    }
}

/// Whether presses alone did all of a request with several parts: "open Asha and then Neel, one
/// after the other". Every part only brings something up, and one of the names pressed is in it.
fn each_part_pressed(goal: &str, pressed: &[&str]) -> bool {
    let w = order(asking_part(goal));
    let parts: Vec<String> = w
        .split(|x| x == "and" || x == "then")
        .filter(|p| !p.is_empty())
        .map(|p| p.join(" "))
        .collect();
    let mut left: Vec<&str> = pressed.to_vec();
    parts.len() > 1
        && parts.iter().enumerate().all(|(i, part)| {
            let own = order(part);
            let brings_up = own.first().is_some_and(|f| {
                matches!(
                    f.as_str(),
                    "open"
                        | "select"
                        | "choose"
                        | "pick"
                        | "show"
                        | "view"
                        | "click"
                        | "press"
                        | "tap"
                )
            });
            let at = left.iter().position(|l| label_is_named(part, l));
            if let Some(at) = at {
                left.remove(at);
            }
            // A later part is a name alone, or says again what to do with it.
            let name_only = i > 0
                && at.is_some()
                && !own.iter().any(|x| {
                    matches!(
                        x.as_str(),
                        "set"
                            | "change"
                            | "type"
                            | "write"
                            | "fill"
                            | "make"
                            | "put"
                            | "add"
                            | "rename"
                            | "enter"
                            | "turn"
                            | "start"
                            | "create"
                            | "send"
                            | "delete"
                            | "remove"
                            | "move"
                            | "play"
                            | "search"
                            | "tell"
                            | "save"
                            | "close"
                    )
                });
            at.is_some() && (brings_up || name_only)
        })
}

/// Whether the request holds a second part ("open Notes and start a new one").
fn has_more_parts(goal: &str) -> bool {
    order(goal)
        .iter()
        .any(|x| ["and", "then", "with", "to", "for", "called", "named"].contains(&x.as_str()))
}

/// The sentence that asks, out of talk: "That's not a profile. Could you select the last one?".
/// All of it when several sentences ask, or none clearly does.
pub(super) fn asking_part(said: &str) -> &str {
    let mut asks = said
        .split_inclusive(['.', '?', '!'])
        .map(str::trim)
        .filter(|s| evidence::clearly_asks(s));
    match (asks.next(), asks.next()) {
        (Some(one), None) => one,
        _ => said,
    }
}

/// "Open the last email", "switch to the last tab", "open Asha's chat": one thing is brought up and
/// that is all. Once it was pressed, another thing is never the next step.
pub(super) fn opens_one_thing(goal: &str) -> bool {
    let g = order(asking_part(goal));
    g.first().is_some_and(|w| {
        matches!(
            w.as_str(),
            "open" | "switch" | "select" | "choose" | "pick" | "show" | "go" | "view" | "take"
        )
    }) && !g
        .iter()
        .any(|w| matches!(w.as_str(), "and" | "then" | "with" | "called"))
}

/// "Click on GitHub", "hit the third one": one press is asked for, and one press is all of it.
fn presses_one_thing(goal: &str) -> bool {
    let g = order(asking_part(goal));
    g.first().is_some_and(|w| {
        matches!(
            w.as_str(),
            "click" | "tap" | "hit" | "press" | "push" | "touch" | "select" | "choose" | "pick"
        )
    }) && !g
        .iter()
        .any(|w| matches!(w.as_str(), "and" | "then" | "with" | "to"))
}

/// Whether the names of a control say it only opens a list to choose from.
fn opens_a_list(e: &Element) -> bool {
    matches!(
        e.role.as_str(),
        "PopUpButton" | "MenuButton" | "ComboBox" | "DisclosureTriangle"
    )
}

/// Whether everything the request names is in the address that was opened: "search YouTube" and
/// youtube.com, "search for desk lamps" and a search address that holds both words.
fn is_the_page(goal: &str, url: &str) -> bool {
    const HOW: &[&str] = &[
        "search", "find", "look", "open", "go", "to", "for", "up", "on", "in", "the", "a", "web",
        "google", "site", "website", "page", "me", "my", "browser", "visit", "show", "dot", "com",
        "anyway", "anyways", "quickly", "again",
    ];
    let url = url.to_lowercase();
    let named: Vec<String> = words(goal)
        .into_iter()
        .filter(|w| !HOW.contains(&w.as_str()) && !FILLERS.contains(&w.as_str()))
        .collect();
    !named.is_empty() && named.iter().all(|w| url.contains(w.as_str()))
}

/// Whether a control bears a name the request says, words for kinds and places left out.
fn is_named(goal: &str, e: &Element) -> bool {
    label_is_named(asking_part(goal), &e.label)
}

/// [`is_named`] for a label alone, within one part of a request.
fn label_is_named(part: &str, label: &str) -> bool {
    const KINDS: &[&str] = &[
        "open", "switch", "select", "choose", "pick", "show", "view", "take", "first", "second",
        "third", "last", "next", "top", "bottom", "result", "results", "email", "mail", "message",
        "chat", "tab", "link", "page", "file", "video", "item", "row", "one", "the", "this",
        "that", "which", "for", "from", "with",
    ];
    let own = words(label);
    words(part)
        .iter()
        .filter(|w| w.len() > 2 && !KINDS.contains(&w.as_str()) && !FILLERS.contains(&w.as_str()))
        .any(|w| {
            own.iter().any(|o| {
                o == w
                    || (o.len() > 3
                        && w.len() > 3
                        && (o.starts_with(w.as_str()) || w.starts_with(o.as_str())))
            })
        })
}

/// Whether what ran may be only the start of the request.
fn may_be_unfinished(goal: &str, last_tool: &str) -> bool {
    let goal = asking_part(goal);
    let w = words(goal);
    // Talk around a request is not a second part of it: a long ramble ends with what was done.
    if w.len() > 30 {
        return false;
    }
    let w = order(goal);
    let first = w.first();
    // "Type happy birthday" ends with the words in the box, never with a press of Send.
    let single = first.is_none_or(|f| {
        SINGLE.contains(&f.as_str())
            || (last_tool == "ui_type"
                && matches!(f.as_str(), "type" | "write" | "dictate" | "paste"))
    });
    // "Play Tin Roof Rain" names what to play; "play it" is one press. "Stop it from sharing my
    // data" is a setting, "stop" is a press.
    let single = single
        && !(first.is_some_and(|f| matches!(f.as_str(), "play" | "stop"))
            && w.iter()
                .filter(|x| !FILLERS.contains(&x.as_str()) && x.len() > 2)
                .count()
                > 2);
    let joined = w.iter().any(|x| x == "and" || x == "then");
    match last_tool {
        "ui_click" | "ui_type" => !single || joined,
        // A key or a menu command does its work without showing it: only a request with more parts
        // goes on ("select all of it and make it bold").
        "ui_key" | "menu_select" => joined,
        "app_open" | "app_focus" | "browser_open_url" | "settings_open" | "browser_tab_new"
        | "browser_tab_switch" => {
            // "Start the stopwatch" opened the clock, and that starts nothing.
            const OPENS: &[&str] = &[
                "open", "launch", "show", "bring", "switch", "pull", "get", "visit", "take", "i",
            ];
            let opens = first.is_none_or(|f| OPENS.contains(&f.as_str()));
            !single && (!opens || has_more_parts(goal))
        }
        _ => false,
    }
}

/// "take it off my calendar", "take that out of the list": said in place of "delete".
fn takes_it_away(goal: &[String]) -> bool {
    goal.iter()
        .position(|w| matches!(w.as_str(), "take" | "get" | "pull"))
        .is_some_and(|i| {
            goal[i + 1..]
                .iter()
                .take(6)
                .any(|w| matches!(w.as_str(), "off" | "out" | "away"))
        })
}

/// A press the request did not ask for and that is hard to take back.
pub(super) fn unasked_commit(goal: &str, label: &str) -> bool {
    let l: Vec<String> = words(label).into_iter().take(3).collect();
    let mut g = words(goal);
    if takes_it_away(&g) {
        g.push("remove".into());
    }
    COMMITS.iter().any(|(on, asked)| {
        l.iter().any(|w| on.contains(&w.as_str()))
            && !g.iter().any(|w| asked.iter().any(|a| w.starts_with(a)))
    })
}

/// "Save", "Print", "Export as PDF" from the menus, when nobody said so: what a document is kept as
/// and where it goes is for the user to say.
fn unasked_file_act(said: &str, path: &[String]) -> bool {
    const ACTS: &[(&str, &[&str])] = &[
        ("save", &["sav", "keep", "stor"]),
        ("print", &["print", "paper"]),
        ("export", &["export", "pdf", "convert"]),
        ("rename", &["renam", "name", "call"]),
        ("revert", &["rever", "undo", "back"]),
        ("move", &["mov", "put"]),
    ];
    let Some(first) = path.last().and_then(|l| words(l).into_iter().next()) else {
        return false;
    };
    let said = words(said);
    ACTS.iter().any(|(act, asked)| {
        *act == first && !said.iter().any(|w| asked.iter().any(|a| w.starts_with(a)))
    })
}

/// Whether a menu command is the whole request: every word of its name was said, and the request
/// has no second part.
fn is_the_command(goal: &str, path: &[String]) -> bool {
    let said = order(asking_part(goal));
    let name = path.last().map(|l| words(l)).unwrap_or_default();
    !name.is_empty() && name.iter().all(|w| said.contains(w)) && !has_more_parts(asking_part(goal))
}

/// Whether the text is what they said: every word of it was said, now or just before, and a number
/// in it comes from a number they gave ("half an hour" may become 30). Names of boxes and
/// placeholders the model fills in by itself are not.
fn was_said(text: &str, said: &str) -> bool {
    const COUNTS: &[&str] = &[
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "sixty",
        "seventy",
        "eighty",
        "ninety",
        "hundred",
        "thousand",
        "half",
        "quarter",
        "noon",
        "midnight",
        "couple",
        "dozen",
        "a",
        "an",
        "first",
        "second",
        "third",
        "today",
        "tomorrow",
        "yesterday",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    let heard = words(said);
    let joined = heard.concat();
    let counted = heard
        .iter()
        .any(|w| w.chars().any(|c| c.is_ascii_digit()) || COUNTS.contains(&w.as_str()));
    words(text).iter().all(|w| {
        if w.chars().all(|c| c.is_ascii_digit()) {
            return counted;
        }
        // "devika at example dot org", "am" of "seven in the morning"
        heard.contains(w)
            || joined.contains(w.as_str()) && w.len() > 3
            || counted && matches!(w.as_str(), "am" | "pm")
    })
}

/// Whether a double click does anything here: a file in a list, or a row that is only selected.
/// A card or a link that was pressed is open already.
pub(super) fn opens_by_double_click(e: &Element, els: &[Element], app: &str) -> bool {
    let file =
        e.label.trim().rsplit_once('.').is_some_and(|(_, x)| {
            (2..=5).contains(&x.len()) && x.chars().all(char::is_alphanumeric)
        });
    let inside = |a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)| {
        a.0 <= b.0 && a.1 <= b.1 && a.0 + a.2 >= b.0 + b.2 && a.1 + a.3 >= b.1 + b.3
    };
    let selected = e.selected
        || els.iter().any(|s| {
            s.selected
                && matches!(s.role.as_str(), "Row" | "Cell" | "ListItem")
                && s.frame
                    .zip(e.frame)
                    .is_some_and(|(a, b)| inside(a, b) || inside(b, a))
        });
    file || selected || matches!(app, "Finder" | "File Explorer" | "Files")
}

/// The request holds an act that is hard to take back, and this control is not that act.
fn strays_from_commit(goal: &str, label: &str) -> bool {
    let g = words(goal);
    let l = words(label);
    COMMITS.iter().any(|(on, asked)| {
        g.iter()
            .any(|w| asked.iter().any(|a| w.starts_with(a)) && on.contains(&w.as_str()))
            && !l.iter().any(|w| on.contains(&w.as_str()))
    })
}

/// "Get rid of this picture", and the picture was not found: a way to another page, or a thing the
/// request does not name, takes nothing away. What was said before does not make it fit.
fn takes_nothing_away(goal: &str, e: &Element) -> bool {
    const WAYS: &[&str] = &[
        "close", "dismiss", "hide", "cancel", "x", "more", "options", "actions", "menu", "edit",
        "manage", "select",
    ];
    let g = words(goal);
    let l = words(&e.label);
    let (on, asked) = COMMITS[0];
    let removes = takes_it_away(&g) || g.iter().any(|w| asked.iter().any(|a| w.starts_with(a)));
    removes
        && !l
            .iter()
            // "Clear" empties a box: it is meant only when it was said.
            .any(|w| {
                on.contains(&w.as_str()) && (w != "clear" || g.contains(w))
                    || WAYS.contains(&w.as_str())
            })
        && (matches!(e.role.as_str(), "Link" | "Tab")
            || l.iter().any(|w| w == "clear")
            || !has_to_do(goal, e))
}

/// An icon without a name in the row of a box that holds text sends it, in any chat.
fn sends_what_is_typed(e: &Element, els: &[Element], typed: bool) -> bool {
    let Some((_, y, _, h)) = e.frame else {
        return false;
    };
    e.label.trim().is_empty()
        && !is_field(e)
        && els.iter().any(|f| {
            is_field(f)
                && (typed || !f.value.trim().is_empty())
                && f.frame
                    .is_some_and(|(_, b, _, d)| y < b + d + 8 && b < y + h + 8)
        })
}

/// The item of a list that a request names. `None` when it names none of them, `Some(None)` when
/// two fit equally well.
fn named_item<'a>(
    request: &str,
    button: &Element,
    els: &'a [Element],
) -> Option<Option<&'a Element>> {
    const LOOSE: &[&str] = &[
        "one", "the", "this", "that", "it", "my", "me", "mail", "message", "photo", "picture",
        "file", "song", "note", "event", "item", "thing", "from", "of", "in", "on", "for", "so",
        "dont", "don", "not", "forget", "to", "a", "an", "is", "about", "with", "make", "put",
    ];
    let act = words(&button.label);
    let told: Vec<String> = words(request)
        .into_iter()
        .filter(|w| {
            w.len() > 2
                && !LOOSE.contains(&w.as_str())
                && !FILLERS.contains(&w.as_str())
                && !act.iter().any(|a| a == w)
        })
        .collect();
    let near = |a: &str, b: &str| {
        a == b || (a.len() > 3 && b.len() > 3 && (a.starts_with(b) || b.starts_with(a)))
    };
    let mut best: Option<(usize, &Element)> = None;
    let mut tie = false;
    for e in els
        .iter()
        .filter(|e| is_item(e) && e.enabled && !e.label.trim().is_empty())
    {
        let own = words(&e.label);
        let n = told
            .iter()
            .filter(|t| own.iter().any(|o| near(o, t)))
            .count();
        if n == 0 {
            continue;
        }
        let same_place = |b: &Element| {
            b.frame
                .zip(e.frame)
                .is_some_and(|(a, c)| holds(a, c) || holds(c, a))
        };
        match best {
            Some((m, _)) if n > m => (best, tie) = (Some((n, e)), false),
            // A cell of the row that already fits is the same item.
            Some((m, b)) if n == m && !same_place(b) => tie = true,
            None => best = Some((n, e)),
            _ => {}
        }
    }
    best.map(|(_, e)| (!tie).then_some(e))
}

/// The item to select before an action of the bar is pressed: "archive the one from the bank" with
/// Archive about to be pressed and the bank's row not selected. Only one item may fit best, and the
/// button must be the only one of its name (a button on every card already belongs to its item).
/// `with_before` is the request with the one before it: it counts only when the request itself
/// names no item, so "and rotate the receipt" is never about the picture before it.
fn select_first(
    request: &str,
    with_before: &str,
    button: &Element,
    els: &[Element],
) -> Option<String> {
    if !matches!(button.role.as_str(), "Button" | "MenuItem")
        || button.label.trim().is_empty()
        || els
            .iter()
            .filter(|e| e.role == button.role && e.label == button.label)
            .count()
            > 1
    {
        return None;
    }
    let item = named_item(request, button, els).or_else(|| {
        (!points_elsewhere(request))
            .then(|| named_item(with_before, button, els))
            .flatten()
    })??;
    (!is_chosen(item, els)).then(|| item.r#ref.clone())
}

/// Words that place an item among others: "save the second one" is not about the one before.
fn points_elsewhere(request: &str) -> bool {
    words(request).iter().any(|w| {
        matches!(
            w.as_str(),
            "first"
                | "second"
                | "third"
                | "fourth"
                | "fifth"
                | "last"
                | "next"
                | "other"
                | "another"
                | "top"
                | "bottom"
                | "left"
                | "right"
                | "middle"
                | "above"
                | "below"
        )
    })
}

/// How far two frames are apart, 0 when they touch.
fn gap(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> i64 {
    (b.0 - (a.0 + a.2)).max(a.0 - (b.0 + b.2)).max(0)
        + (b.1 - (a.1 + a.3)).max(a.1 - (b.1 + b.3)).max(0)
}

/// Which button of a kind that stands on every card or row belongs to what was named.
#[derive(Debug, PartialEq)]
enum Own<'a> {
    /// This one, and no other.
    Is(&'a Element),
    /// Several things of the name that was said, each with its own button.
    Several(String),
    /// Nothing is named, or no button is clearly the nearest.
    Unknown,
}

/// The place words put among equals: "the one in the bottom row", "the second one".
fn by_place<'a>(
    request: &str,
    found: &[(&'a Element, &'a Element)],
) -> Option<(&'a Element, &'a Element)> {
    let g = words(request);
    let said = |w: &[&str]| g.iter().any(|x| w.contains(&x.as_str()));
    let at = |e: &Element| e.frame.map_or((0, 0), |f| (f.1, f.0));
    let mut order = found.to_vec();
    order.sort_by_key(|(e, _)| at(e));
    let only = |v: Vec<(&'a Element, &'a Element)>| match v.as_slice() {
        [one] => Some(*one),
        _ => None,
    };
    let (ys, xs): (Vec<i64>, Vec<i64>) = order.iter().map(|(e, _)| at(e)).unzip();
    let pick = |f: &dyn Fn((i64, i64)) -> bool| {
        only(order.iter().copied().filter(|(e, _)| f(at(e))).collect())
    };
    if said(&["bottom", "lower", "below"]) {
        let y = *ys.iter().max()?;
        return pick(&|p| p.0 == y);
    }
    if said(&["top", "upper", "above"]) {
        let y = *ys.iter().min()?;
        return pick(&|p| p.0 == y);
    }
    if said(&["left"]) {
        let x = *xs.iter().min()?;
        return pick(&|p| p.1 == x);
    }
    if said(&["right"]) {
        let x = *xs.iter().max()?;
        return pick(&|p| p.1 == x);
    }
    let nth = [["first", "1st"], ["second", "2nd"], ["third", "3rd"]];
    if let Some(i) = nth.iter().position(|w| said(w)) {
        return order.get(i).copied();
    }
    said(&["last"]).then(|| order.last().copied()).flatten()
}

/// Every card has its own "Add to cart", every row its own bin: the one that belongs to the item
/// the request names. `aim` is what the plan presses: one of those buttons, or the item itself when
/// the request asks for what the button does ("and the mug as well").
fn own_button<'a>(request: &str, with_before: &str, aim: &Element, els: &'a [Element]) -> Own<'a> {
    const LOOSE: &[&str] = &[
        "one", "the", "this", "that", "for", "later", "from", "with", "about", "too", "also",
        "well", "same", "want", "please",
    ];
    // Buttons of one kind: the same name, or for icons without a name the same size.
    let twins = |b: &Element| -> Vec<&'a Element> {
        let size = |e: &Element| e.frame.map(|f| (f.2, f.3));
        els.iter()
            .filter(|e| e.role == "Button" && e.label == b.label && e.frame.is_some())
            .filter(|e| !b.label.trim().is_empty() || size(e) == size(b))
            .collect()
    };
    let strong = |t: &str| -> Vec<String> {
        words(t)
            .into_iter()
            .filter(|w| {
                w.len() > 2 && !LOOSE.contains(&w.as_str()) && !FILLERS.contains(&w.as_str())
            })
            .collect()
    };
    let near = |a: &str, b: &str| {
        a == b || (a.len() > 3 && b.len() > 3 && (a.starts_with(b) || b.starts_with(a)))
    };
    let hits = |t: &[String], e: &Element| {
        let own = words(&e.label);
        t.iter().filter(|t| own.iter().any(|o| near(o, t))).count()
    };
    let own = strong(request);
    let all = strong(with_before);
    let placed = points_elsewhere(request);
    let mut row = if aim.role == "Button" {
        twins(aim)
    } else {
        Vec::new()
    };
    // Something else is pressed: only when what is asked for stands on the buttons of the item.
    let goes_on = placed
        || words(request)
            .iter()
            .any(|w| matches!(w.as_str(), "too" | "also" | "well" | "same"));
    if row.len() < 2 && (hits(&own, aim) > 0 || (placed && !all.is_empty())) {
        let asked = if goes_on { &all } else { &own };
        row = els
            .iter()
            .filter(|e| e.role == "Button" && e.enabled)
            .filter(|e| {
                let l = strong(&e.label);
                !l.is_empty() && l.iter().all(|x| asked.iter().any(|a| near(a, x)))
            })
            .map(twins)
            .find(|t| t.len() > 1)
            .unwrap_or_default();
    }
    if row.len() < 2 {
        return Own::Unknown;
    }
    let act = words(&row[0].label);
    let about = |t: &[String]| -> Vec<String> {
        t.iter()
            .filter(|w| !act.iter().any(|a| a == *w))
            .cloned()
            .collect()
    };
    let nearest = |e: &Element| -> Option<&'a Element> {
        let f = e.frame?;
        let mut far: Vec<(i64, &'a Element)> = row
            .iter()
            .filter_map(|b| Some((gap(f, b.frame?), *b)))
            .collect();
        far.sort_by_key(|(d, _)| *d);
        (far[0].0 + 8 < far[1].0 && far[0].0 < 900).then_some(far[0].1)
    };
    // The best fitting items, each with its button. A row and its text share one.
    let pick = |told: &[String]| -> Vec<(&'a Element, &'a Element)> {
        let found: Vec<(usize, &'a Element, &'a Element)> = els
            .iter()
            .filter(|e| {
                !matches!(
                    e.role.as_str(),
                    "Window" | "WebArea" | "Toolbar" | "ScrollArea" | "Tab" | "Button"
                ) && !is_field(e)
                    && !e.label.trim().is_empty()
            })
            .filter_map(|e| {
                let n = hits(told, e);
                (n > 0).then(|| nearest(e).map(|b| (n, e, b))).flatten()
            })
            .collect();
        let most = found.iter().map(|f| f.0).max().unwrap_or(0);
        let mut out: Vec<(&Element, &Element)> = Vec::new();
        for (_, e, b) in found.iter().filter(|f| f.0 == most) {
            if !out.iter().any(|(_, o)| o.r#ref == b.r#ref) {
                out.push((e, b));
            }
        }
        out
    };
    let mut found = pick(&about(&own));
    if found.is_empty() || (placed && found.len() > 1) {
        let before = pick(&about(&all));
        // A place alone picks among equals: with one match "the second one" is another thing.
        if !placed {
            found = before;
        } else if before.len() > 1 {
            found = by_place(request, &before).into_iter().collect();
        }
    }
    match found.as_slice() {
        [] => Own::Unknown,
        [(_, b)] => Own::Is(b),
        [(first, _), rest @ ..] => {
            if rest.iter().all(|(e, _)| e.label == first.label) {
                Own::Several(cut(&first.label, 60))
            } else {
                Own::Unknown
            }
        }
    }
}

/// "Get rid of everything here" is not "Delete account": what ends an account, a membership or a
/// history is pressed only when that very thing was said.
fn ends_unsaid(said: &str, label: &str) -> bool {
    const GRAVE: &[&str] = &[
        "account",
        "membership",
        "subscription",
        "history",
        "profile",
        "disk",
        "device",
    ];
    const ENDS: &[&str] = &[
        "delete",
        "erase",
        "remove",
        "close",
        "cancel",
        "clear",
        "deactivate",
        "reset",
        "end",
    ];
    let l = words(label);
    let g = words(said);
    l.iter().any(|w| ENDS.contains(&w.as_str()))
        && l.iter()
            .any(|w| GRAVE.contains(&w.as_str()) && !g.iter().any(|x| x.starts_with(w.as_str())))
}

/// "rent day at ten thirty" for a box "Title" with a box "Starts" beside it: the time goes there.
fn without_the_time(text: &str, into: &Element, els: &[Element]) -> String {
    const TIMES: &[&str] = &[
        "time", "start", "starts", "from", "when", "hour", "at", "begins", "ends", "date", "day",
    ];
    let is_time = |e: &Element| words(&e.label).iter().any(|w| TIMES.contains(&w.as_str()));
    let other = els
        .iter()
        .any(|e| is_field(e) && e.r#ref != into.r#ref && is_time(e));
    let parts: Vec<&str> = text.split_whitespace().collect();
    let Some(i) = parts
        .iter()
        .rposition(|w| w.eq_ignore_ascii_case("at"))
        .filter(|i| *i > 0 && other && !is_time(into) && into.role != "TextArea")
    else {
        return text.to_string();
    };
    const CLOCK: &[&str] = &[
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "fifteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "half",
        "quarter",
        "past",
        "to",
        "noon",
        "midnight",
        "am",
        "pm",
        "o",
        "clock",
        "in",
        "the",
        "morning",
        "evening",
        "afternoon",
        "night",
    ];
    let after = words(&parts[i + 1..].join(" "));
    let clock = !after.is_empty()
        && after
            .iter()
            .all(|w| CLOCK.contains(&w.as_str()) || w.starts_with(|c: char| c.is_ascii_digit()));
    if clock {
        parts[..i].join(" ")
    } else {
        text.to_string()
    }
}

/// Words of a box that takes a time of day.
fn takes_a_time(e: &Element) -> bool {
    words(&e.label).iter().any(|w| {
        matches!(
            w.as_str(),
            "time" | "start" | "starts" | "begins" | "end" | "ends" | "when" | "at" | "from"
        )
    })
}

/// "ten thirty" as a time box takes it: 10:30; "seven thirty in the morning": 7:30 AM.
/// `None` when the words are not a time of day.
fn clock_form(text: &str) -> Option<String> {
    const ONES: &[&str] = &[
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: &[(&str, u32)] = &[("twenty", 20), ("thirty", 30), ("forty", 40), ("fifty", 50)];
    if text.contains(':') {
        return None;
    }
    let mut half = "";
    let mut n: Vec<u32> = Vec::new();
    let mut open = false;
    for w in words(text) {
        let one = ONES.iter().position(|o| *o == w).map(|i| i as u32 + 1);
        let ten = TENS.iter().find(|(t, _)| *t == w).map(|(_, v)| *v);
        match w.as_str() {
            "am" | "morning" => half = " AM",
            "pm" | "evening" | "afternoon" | "night" => half = " PM",
            "in" | "the" | "at" | "o" | "clock" => {}
            _ => match (one, ten, w.parse::<u32>().ok()) {
                (Some(v), _, _) if open && v < 10 => {
                    *n.last_mut()? += v;
                    open = false;
                }
                (Some(v), _, _) | (_, _, Some(v)) => {
                    n.push(v);
                    open = false;
                }
                (_, Some(v), _) => {
                    n.push(v);
                    open = true;
                }
                _ => return None,
            },
        }
    }
    let (h, m) = match n.as_slice() {
        [h] => (*h, 0),
        [h, m] => (*h, *m),
        _ => return None,
    };
    let fits = m < 60
        && if half.is_empty() {
            h < 24
        } else {
            (1..=12).contains(&h)
        };
    fits.then(|| format!("{h}:{m:02}{half}"))
}

/// "Change travel to three thousand" with the cell "Travel" chosen: the number beside the name is
/// what changes, not the name.
fn value_cell<'a>(goal: &str, e: &Element, els: &'a [Element]) -> Option<&'a Element> {
    let g = words(goal);
    let sets = g
        .iter()
        .find(|w| !FILLERS.contains(&w.as_str()))
        .is_some_and(|w| matches!(w.as_str(), "change" | "set" | "make" | "update" | "put"));
    let number = |t: &str| {
        let t = t.trim();
        t.chars().any(|c| c.is_ascii_digit()) && !t.chars().any(char::is_alphabetic)
    };
    let to = g.iter().position(|w| w == "to")?;
    let counted = was_said("1", &g[to + 1..].join(" "));
    if !sets || !counted || e.role != "Cell" || number(&e.label) {
        return None;
    }
    let (x, y, w, h) = e.frame?;
    els.iter()
        .filter(|c| c.role == "Cell" && (number(&c.label) || number(&c.value)))
        .filter(|c| {
            c.frame
                .is_some_and(|(a, b, _, d)| a >= x + w && (b + d / 2 - y - h / 2).abs() < h / 2)
        })
        .min_by_key(|c| c.frame.map_or(i64::MAX, |f| f.0))
}

/// A plan of presses, without those that would undo or spoil the rest: a second row of one list
/// (it takes the place of the first), and a button that has nothing to do with the request beside
/// one that has. A lone link that has nothing to do with a setting to change is not pressed at all:
/// an empty plan stands for "look first".
fn tidy_presses(
    request: &str,
    said: &str,
    calls: &[ToolCall],
    els: &[Element],
) -> Option<(Vec<ToolCall>, &'static str)> {
    let aims: Vec<&Element> = calls
        .iter()
        .map(|c| {
            (c.name == "ui_click")
                .then(|| Agent::guard_target(c, els))
                .flatten()
        })
        .collect::<Option<_>>()?;
    let g = words(request);
    if let [one] = aims.as_slice() {
        let sets = g
            .iter()
            .find(|w| !FILLERS.contains(&w.as_str()))
            .is_some_and(|w| {
                matches!(
                    w.as_str(),
                    "set" | "change" | "turn" | "switch" | "make" | "adjust"
                )
            });
        let stray = one.role == "Link" && !one.label.trim().is_empty() && !has_to_do(said, one);
        return (sets && stray && !points_elsewhere(request)).then(|| (Vec::new(), "look_first"));
    }
    if !g.iter().any(|w| w == "and") {
        let column = |e: &Element| e.frame.filter(|_| e.role == "Row").map(|f| (f.0, f.2));
        let second = (1..aims.len()).find(|i| {
            column(aims[*i]).is_some_and(|c| aims[..*i].iter().any(|a| column(a) == Some(c)))
        });
        if let Some(i) = second {
            return Some((calls[..i].to_vec(), "one_of_a_list"));
        }
    }
    let stray = |e: &Element| {
        matches!(e.role.as_str(), "Button" | "Link")
            && !e.label.trim().is_empty()
            && !has_to_do(said, e)
    };
    if !aims.iter().any(|e| stray(e)) || !aims.iter().any(|e| has_to_do(said, e)) {
        return None;
    }
    let kept: Vec<ToolCall> = calls
        .iter()
        .zip(&aims)
        .filter(|(_, e)| !stray(e))
        .map(|(c, _)| c.clone())
        .collect();
    Some((kept, "stray_dropped"))
}

/// The pane of a settings window that the request names, when that window is in front.
fn pane_in_view<'a>(request: &str, front: &str, els: &'a [Element]) -> Option<&'a Element> {
    if !is_settings(front) {
        return None;
    }
    let g = words(request);
    let mut fits = els.iter().filter(|e| {
        let l = words(&e.label);
        matches!(e.role.as_str(), "Row" | "Tab" | "Cell" | "RadioButton")
            && !l.is_empty()
            && l.iter().all(|w| g.contains(w))
    });
    let one = fits.next()?;
    fits.next().is_none().then_some(one)
}

pub(super) fn is_settings(front: &str) -> bool {
    words(front)
        .iter()
        .any(|w| matches!(w.as_str(), "settings" | "preferences"))
}

/// "The newer one, v4" and a file named "draft v3": the version that was said is not this one.
fn another_version(request: &str, label: &str) -> bool {
    let versions = |t: &str| -> Vec<(String, String)> {
        words(t)
            .iter()
            .filter_map(|w| {
                let at = w.find(|c: char| c.is_ascii_digit())?;
                let (a, n) = w.split_at(at);
                (matches!(a, "v" | "version" | "rev" | "r")
                    && n.chars().all(|c| c.is_ascii_digit()))
                .then(|| (a.to_string(), n.trim_start_matches('0').to_string()))
            })
            .collect()
    };
    let (said, own) = (versions(request), versions(label));
    !said.is_empty() && !own.is_empty() && !said.iter().any(|s| own.contains(s))
}

/// "Play it" with a video file selected in the file manager: the file is opened, the player that
/// runs somewhere else is not started.
fn chosen_media(request: &str, app: &str, els: &[Element]) -> Option<String> {
    const MEDIA: &[&str] = &[
        "mp4", "mov", "mkv", "avi", "webm", "m4v", "mp3", "m4a", "wav", "flac", "aac",
    ];
    if !words(request).iter().any(|w| w == "play")
        || !matches!(app, "Finder" | "File Explorer" | "Files")
    {
        return None;
    }
    let mut fits = els.iter().filter(|e| {
        is_item(e)
            && is_chosen(e, els)
            && e.label
                .trim()
                .rsplit_once('.')
                .is_some_and(|(_, x)| MEDIA.contains(&x.to_lowercase().as_str()))
    });
    let one = fits.next()?;
    fits.all(|e| e.label == one.label)
        .then(|| one.r#ref.clone())
}

/// A tab that only leads to where the thing is: pressing it did not do what was asked.
fn only_leads(goal: &str, e: &Element) -> bool {
    const GOES: &[&str] = &[
        "click", "press", "tap", "hit", "open", "go", "show", "switch", "select", "take", "choose",
    ];
    matches!(e.role.as_str(), "Tab" | "TabItem" | "RadioButton")
        && !has_to_do(goal, e)
        && words(goal)
            .iter()
            .find(|w| !FILLERS.contains(&w.as_str()))
            .is_some_and(|w| !GOES.contains(&w.as_str()))
}

/// Whether the request says the name of this box ("now the name, it's Devika Rao").
fn names_the_field(request: &str, e: &Element) -> bool {
    let said = words(request);
    words(&e.label).iter().any(|w| {
        w.len() > 3 && !matches!(w.as_str(), "your" | "search" | "type") && said.contains(w)
    })
}

/// How the icon looks that does what is left: the pointing model finds "an arrow to the right"
/// where it does not find "show the next one".
fn icon_for(left: &str, goal: &str) -> String {
    const LOOKS: &[(&[&str], &str)] = &[
        (&["next", "forward"], "arrow pointing right"),
        (&["previous", "back", "earlier"], "arrow pointing left"),
        (&["add", "new", "create"], "plus icon"),
        (&["search", "find"], "magnifying glass icon"),
        (&["settings", "preferences"], "gear icon"),
        (&["close", "dismiss", "cancel"], "cross icon"),
        (&["share"], "share icon"),
        (&["like", "heart"], "heart icon"),
        (&["edit", "rename"], "pencil icon"),
        (&["download"], "download icon"),
        (&["menu"], "three lines icon"),
        (&["more", "options"], "three dots icon"),
    ];
    [goal, left]
        .iter()
        .find_map(|t| {
            let w = words(t);
            LOOKS
                .iter()
                .find(|(said, _)| w.iter().any(|x| said.contains(&x.as_str())))
        })
        .map_or_else(
            || format!("the icon to {}", left.trim()),
            |(_, look)| (*look).to_string(),
        )
}

/// "Delete the gym one" planned as a click and the delete key, with a Delete button in view: the
/// button says what it does, the key may do nothing or something else.
fn button_for_delete_key<'a>(calls: &[ToolCall], els: &'a [Element]) -> Option<&'a Element> {
    let chord = calls.last().filter(|c| c.name == "ui_key")?;
    let key = chord.arguments.get("chord").and_then(Value::as_str)?;
    if !matches!(key, "delete" | "backspace" | "del" | "forwarddelete") {
        return None;
    }
    let mut fits = els.iter().filter(|e| {
        e.role == "Button"
            && e.enabled
            && words(&e.label)
                .first()
                .is_some_and(|w| matches!(w.as_str(), "delete" | "remove" | "trash"))
    });
    let one = fits.next()?;
    fits.next().is_none().then_some(one)
}

/// The one button that leads to what can be set here, for a request that sets something.
fn way_to_settings(goal: &str, list: &[&Element]) -> Option<usize> {
    let sets = words(goal)
        .iter()
        .find(|w| !FILLERS.contains(&w.as_str()))
        .is_some_and(|w| {
            matches!(
                w.as_str(),
                "set" | "change" | "turn" | "switch" | "make" | "adjust"
            )
        });
    let mut fits = list.iter().enumerate().filter(|(_, e)| {
        matches!(e.role.as_str(), "Button" | "MenuButton" | "PopUpButton")
            && e.enabled
            && matches!(
                e.label.trim().to_lowercase().as_str(),
                "settings" | "options" | "more" | "more options" | "preferences"
            )
    });
    let (i, _) = fits.next().filter(|_| sets)?;
    fits.next().is_none().then_some(i)
}

/// Something of a list or a grid that can be selected.
fn is_item(e: &Element) -> bool {
    matches!(
        e.role.as_str(),
        "Row" | "Cell" | "Image" | "ListItem" | "DataItem"
    )
}

/// Whether the first frame holds the second one.
fn holds(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> bool {
    a.0 <= b.0 && a.1 <= b.1 && a.0 + a.2 >= b.0 + b.2 && a.1 + a.3 >= b.1 + b.3
}

/// Whether an item, or the row that holds it, is selected.
fn is_chosen(e: &Element, els: &[Element]) -> bool {
    e.selected
        || els.iter().any(|s| {
            s.selected && is_item(s) && s.frame.zip(e.frame).is_some_and(|(a, c)| holds(a, c))
        })
}

/// "Play Tin Roof Rain" with its row selected and nothing playing: one more click selects it
/// again, a double click plays it. Only for a request that opens or plays.
fn wants_it_opened(goal: &str) -> bool {
    words(goal)
        .iter()
        .find(|w| !FILLERS.contains(&w.as_str()))
        .is_some_and(|w| {
            matches!(
                w.as_str(),
                "open" | "play" | "launch" | "start" | "run" | "view"
            )
        })
}

/// Whether a control has to do with the request, by a word or a kind of act they share.
fn has_to_do(goal: &str, e: &Element) -> bool {
    let g = words(goal);
    let l = words(&format!("{} {}", e.label, e.value));
    // The way to anything that can be set.
    if matches!(l.as_slice(), [w] if ["settings", "options", "preferences", "more"].contains(&w.as_str()))
        && g.iter().any(|w| {
            matches!(
                w.as_str(),
                "set" | "change" | "turn" | "switch" | "make" | "adjust"
            )
        })
    {
        return true;
    }
    let near = |a: &str, b: &str| {
        a == b || (a.len() > 3 && b.len() > 3 && (a.starts_with(b) || b.starts_with(a)))
    };
    l.iter()
        .any(|x| !FILLERS.contains(&x.as_str()) && g.iter().any(|y| near(x, y)))
        || COMMITS.iter().any(|(on, asked)| {
            l.iter().any(|x| on.contains(&x.as_str()))
                && g.iter().any(|y| asked.iter().any(|a| y.starts_with(a)))
        })
}

pub(super) fn is_field(e: &Element) -> bool {
    matches!(
        e.role.as_str(),
        "TextField" | "TextArea" | "SearchField" | "ComboBox" | "Edit"
    )
}

fn cut(s: &str, n: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}

/// What the model is shown of the screen, in screen order. A long list keeps what has the focus,
/// what the request names, and controls before plain text.
fn listed<'a>(els: &'a [Element], goal: &str) -> Vec<&'a Element> {
    let all: Vec<&Element> = els
        .iter()
        .filter(|e| e.frame.is_none_or(|(_, _, w, h)| w > 0 && h > 0))
        .filter(|e| {
            !(e.label.trim().is_empty() && e.value.trim().is_empty())
                || is_field(e)
                // An icon; the dots that close and shrink a window are smaller.
                || (e.role == "Button" && e.frame.is_some_and(|(_, _, w, h)| w >= 20 && h >= 20))
        })
        .collect();
    if all.len() <= MAX_LISTED {
        return all;
    }
    let goal: HashSet<String> = words(goal)
        .into_iter()
        .filter(|w| w.len() > 2 && !FILLERS.contains(&w.as_str()))
        .collect();
    let mut scored: Vec<(i32, usize)> = all
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let named = words(&format!("{} {}", e.label, e.value))
                .iter()
                .filter(|w| goal.contains(*w))
                .count() as i32;
            let mut s = 12 * named.min(4);
            s += if e.focused { 100 } else { 0 };
            s += if e.is_actionable() { 8 } else { 0 };
            s -= if e.enabled { 0 } else { 3 };
            (-s, i)
        })
        .collect();
    scored.sort_unstable();
    let mut keep: Vec<usize> = scored.iter().take(MAX_LISTED).map(|(_, i)| *i).collect();
    keep.sort_unstable();
    keep.into_iter().map(|i| all[i]).collect()
}

/// The text nearest to a control that shares its name with others: which of the eight "Archive"
/// buttons this one is.
fn belongs_to(e: &Element, list: &[&Element]) -> Option<String> {
    let (x, y, w, h) = e.frame?;
    list.iter()
        .filter(|o| {
            !o.label.trim().is_empty()
                && o.label != e.label
                && !matches!(
                    o.role.as_str(),
                    "Window" | "WebArea" | "Group" | "ScrollArea"
                )
        })
        .filter_map(|o| {
            let (a, b, c, d) = o.frame?;
            let dx = (a - (x + w)).max(x - (a + c)).max(0);
            let dy = (b - (y + h)).max(y - (b + d)).max(0);
            (dx.min(dy) == 0 && dx + dy < 200).then(|| (dx + dy, cut(&o.label, 40)))
        })
        .min_by_key(|(far, _)| *far)
        .map(|(_, t)| t)
}

/// What a switch without a name is for: the text at its left in the same row.
fn row_name(e: &Element, els: &[Element]) -> Option<String> {
    if !matches!(e.role.as_str(), "Switch" | "CheckBox") || !e.label.trim().is_empty() {
        return None;
    }
    let (x, y, _, h) = e.frame?;
    els.iter()
        .filter(|o| o.role == "StaticText" && !o.label.trim().is_empty())
        .filter_map(|o| {
            let (a, b, c, d) = o.frame?;
            ((b + d / 2 - y - h / 2).abs() < h.max(d) / 2 && a < x)
                .then(|| ((x - a - c).abs(), o.label.trim().to_string()))
        })
        .min_by_key(|(far, _)| *far)
        .map(|(_, l)| l)
}

/// The switch under the point of a click, which has no name to be found by.
fn switch_at<'a>(c: &ToolCall, els: &'a [Element]) -> Option<&'a Element> {
    let at = |k: &str| c.arguments.get(k).and_then(Value::as_f64);
    let (x, y) = (at("x")?, at("y")?);
    els.iter().find(|e| {
        matches!(e.role.as_str(), "Switch" | "CheckBox")
            && e.frame.is_some_and(|(a, b, w, h)| {
                (a as f64..=(a + w) as f64).contains(&x) && (b as f64..=(b + h) as f64).contains(&y)
            })
    })
}

/// Left, top, width and height of an element.
type Frame = (i64, i64, i64, i64);

/// What the player on the screen says about a "pause" or a "play".
#[derive(Debug, PartialEq)]
enum Player {
    /// This button does it.
    Press(String),
    /// It is so already.
    Already(&'static str),
    /// No player is in view.
    Unseen,
}

/// The button of the player in view: it is called "Pause" while something plays and "Play" while
/// nothing does.
fn player_button(request: &str, els: &[Element]) -> Player {
    let w = words(request);
    let pause = w.iter().any(|x| x == "pause" || x == "stop");
    let play = w
        .iter()
        .any(|x| matches!(x.as_str(), "play" | "resume" | "unpause"));
    if pause == play {
        return Player::Unseen;
    }
    // "Pause (k)", "Play", never "Play Tin Roof Rain".
    let named = |n: &str| -> Vec<&Element> {
        els.iter()
            .filter(|e| e.role == "Button" && e.enabled)
            .filter(|e| {
                let l = words(&e.label);
                l.first().is_some_and(|x| x == n)
                    && (l.len() == 1 || l.len() == 2 && l[1].len() == 1)
            })
            .collect()
    };
    let (want, other) = if pause {
        ("pause", "play")
    } else {
        ("play", "pause")
    };
    match (named(want).as_slice(), named(other).as_slice()) {
        ([one], _) => Player::Press(one.r#ref.clone()),
        ([], [_]) if pause => Player::Already("It is paused already."),
        ([], [_]) => Player::Already("It is playing already."),
        _ => Player::Unseen,
    }
}

/// "Pause (k)" pressed for a request that says to play and nothing about stopping.
fn stops_what_plays(request: &str, e: &Element) -> bool {
    matches!(
        player_button(request, std::slice::from_ref(e)),
        Player::Already(_)
    ) && words(&e.label).first().is_some_and(|w| w == "pause")
}

/// Whether an earlier press of this request went to the same spot: an icon the pointing model finds
/// a second time was pressed already.
fn pressed_there<'a>(c: &ToolCall, mut before: impl Iterator<Item = &'a Value>) -> bool {
    let at = |a: &Value| Some((a.get("x")?.as_f64()?, a.get("y")?.as_f64()?));
    let Some((x, y)) = at(&c.arguments) else {
        return false;
    };
    before.any(|b| at(b).is_some_and(|(bx, by)| (bx - x).abs() <= 10.0 && (by - y).abs() <= 10.0))
}

/// "The next one", "go back a month" with two icons without a name side by side: the right one
/// leads on, the left one leads back.
fn arrow_of_pair<'a>(goal: &str, els: &'a [Element]) -> Option<&'a Element> {
    let w = words(goal);
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    let on = has(&["next", "forward", "following", "later"]);
    let back = has(&["previous", "back", "earlier", "before"]);
    if on == back {
        return None;
    }
    let icons: Vec<(&Element, Frame)> = els
        .iter()
        .filter(|e| e.role == "Button" && e.enabled && e.label.trim().is_empty())
        .filter_map(|e| Some((e, e.frame?)))
        .filter(|(_, f)| f.2 >= 20 && f.3 >= 20 && f.2 <= 60)
        .collect();
    let mut pairs = icons.iter().flat_map(|l| {
        icons
            .iter()
            .filter(|r| {
                let gap = r.1 .0 - (l.1 .0 + l.1 .2);
                r.1 .1 == l.1 .1
                    && r.1 .2 == l.1 .2
                    && r.1 .3 == l.1 .3
                    && (0..=l.1 .2).contains(&gap)
            })
            .map(move |r| (l.0, r.0))
    });
    let (left, right) = pairs.next()?;
    // Three in a row are tools, not arrows.
    pairs
        .next()
        .is_none()
        .then_some(if on { right } else { left })
}

/// One line per control or text.
fn lines(list: &[&Element], area: Option<(i64, i64, i64, i64)>) -> Vec<String> {
    list.iter()
        .map(|e| {
            let twin = e.is_actionable()
                && list
                    .iter()
                    .filter(|o| o.role == e.role && o.label == e.label)
                    .count()
                    > 1;
            let near = if twin { belongs_to(e, list) } else { None };
            let mut out = format!("{} \"{}\"", e.role, cut(&e.label, 80));
            if e.label.trim().is_empty() && e.role == "Button" {
                out = "Button without a name (an icon)".to_string();
            }
            let v = e.value.trim();
            if !v.is_empty() && v != e.label.trim() {
                out.push_str(&format!(" holds \"{}\"", cut(v, 80)));
            }
            if let Some(n) = near {
                out.push_str(&format!(" of \"{n}\""));
            }
            for (on, name) in [
                (e.focused, "focused"),
                (e.selected, "selected"),
                (e.checked, "on"),
                (!e.enabled, "greyed out"),
            ] {
                if on {
                    out.push_str(&format!(", {name}"));
                }
            }
            // Where it stands, when they said where.
            if let (Some(f), Some(a)) = (e.frame, area) {
                out.push_str(&format!(", at the {}", nf_screen::spatial::place_of(f, a)));
            }
            out
        })
        .collect()
}

/// The lines with their numbers; what was not there before the last step is marked.
fn numbered(now: &[String], before: &[String]) -> String {
    let new = now.iter().filter(|l| !before.contains(l)).count();
    // Another window altogether: nothing stands out.
    let mark = new * 2 < now.len();
    now.iter()
        .enumerate()
        .map(|(i, l)| {
            let new = if mark && !before.contains(l) {
                " (new)"
            } else {
                ""
            };
            format!("{} {l}{new}\n", i + 1)
        })
        .collect()
}

/// Nothing is known to be open, and the look is not one that was sent back with a hint.
fn plain_enough(open: &Option<String>, unfound: bool, hint: &str) -> bool {
    open.is_none() && !unfound && hint.is_empty()
}

/// A line of the screen without what a step before may rightly change about it: a box gets the
/// focus, a button is no longer grey.
fn settled(line: &str) -> String {
    line.replace(", focused", "").replace(", greyed out", "")
}

/// A step named beforehand, kept by the line of its control: numbers and refs change with every
/// look at the screen, and the line tells also what is in a box and whether a switch is on.
#[derive(Debug, Clone)]
struct Ahead {
    next: String,
    line: String,
    text: String,
}

impl Ahead {
    /// `None` when another control has the same line, or an icon without a name is meant.
    fn of(a: &nf_planner::AheadStep, now: &[String], goal: &str) -> Option<Self> {
        let one = Self {
            next: a.next.clone(),
            line: settled(now.get(a.on.checked_sub(1)?)?),
            text: a.text.clone(),
        };
        // The model likes to end a row with Apply or Create, also when only boxes were to be
        // filled in: a button nobody spoke of is left to a real look.
        let unsaid = one.line.starts_with("Button ") && !wants_it_taken(goal, &one.line);
        (!unsaid && !one.line.contains("without a name") && one.place(now).is_some()).then_some(one)
    }

    /// Where its control is, when it is there once and as it was.
    fn place(&self, now: &[String]) -> Option<usize> {
        let mut at = now
            .iter()
            .enumerate()
            .filter(|(_, l)| settled(l) == self.line);
        let (i, l) = at.next()?;
        (at.next().is_none() && !l.contains(", greyed out")).then_some(i)
    }

    fn now(&self, now: &[String]) -> Option<nf_planner::NextStep> {
        Some(nf_planner::NextStep {
            have: "as named beforehand".into(),
            left: format!("{} {}", self.next, self.line),
            next: self.next.clone(),
            on: self.place(now)? + 1,
            text: self.text.clone(),
            then: Vec::new(),
        })
    }
}

/// Whether the last step, taken on `on`, changed nothing but that control (and the others of a row
/// of which one is chosen). Anything else that came, went or changed (a message, another page, a
/// box that was ticked along with it) can make a step named beforehand the wrong one.
fn only_that_changed(
    now: &[String],
    list: &[&Element],
    seen: &[String],
    on: Option<&(String, Frame)>,
) -> bool {
    let Some((role, frame)) = on else {
        return false;
    };
    let one_of = |r: &str| matches!(r, "RadioButton" | "Tab" | "Row" | "Cell");
    let was: HashSet<String> = seen.iter().map(|l| settled(l)).collect();
    let is: HashSet<String> = now.iter().map(|l| settled(l)).collect();
    let came = now
        .iter()
        .enumerate()
        .filter(|(_, l)| !was.contains(&settled(l)));
    let theirs = came.clone().all(|(i, _)| {
        list.get(i)
            .is_some_and(|e| e.frame.as_ref() == Some(frame) || one_of(role) && e.role == *role)
    });
    theirs && was.iter().filter(|l| !is.contains(*l)).count() <= came.count().max(1)
}

/// What is certainly still open, read from the screen and not judged by the model.
fn still_open(
    goal: &str,
    now: &[String],
    before: &[String],
    to_type: Option<&str>,
) -> Option<String> {
    let items = |l: &[String]| l.iter().filter(|x| x.starts_with("MenuItem")).count();
    let wants_menu = words(goal)
        .iter()
        .any(|w| matches!(w.as_str(), "menu" | "dropdown" | "list" | "options"));
    if items(now) >= 2 && items(before) == 0 && !wants_menu {
        return Some("a menu is open and nothing has been picked from it".into());
    }
    to_type.map(|t| {
        format!(
            "nothing has been typed into a box yet (it was about \"{}\")",
            cut(t, 60)
        )
    })
}

/// "Do you want me to remove Roomtalk from the Dock?" after "take Roomtalk off the dock": what was
/// asked for is asked back. The order it holds, when every name in it was said (`said` is the
/// request, with the one before it where the request leans on it) and nothing in it goes further.
pub(super) fn asked_back(reply: &str, said: &str) -> Option<String> {
    let r = reply.trim().strip_suffix('?')?;
    let order = [
        "Do you want me to ",
        "Would you like me to ",
        "Should I ",
        "Shall I ",
    ]
    .iter()
    .find_map(|p| r.strip_prefix(p))?;
    let heard = words(said);
    let names: Vec<String> = order
        .split_whitespace()
        .skip(1)
        .filter(|w| w.starts_with(char::is_uppercase))
        .flat_map(words)
        .collect();
    let known = !names.is_empty()
        && names
            .iter()
            .all(|n| heard.contains(n) || ["dock", "mac"].contains(&n.as_str()));
    // An app taken off the Dock is put back with one word.
    let light = order.starts_with("remove ") && order.contains(" Dock");
    (known && !order.contains(" or ") && (light || !unasked_commit(said, order)))
        .then(|| order.to_string())
}

/// Requests whose words are to be typed where the user already is.
const DICTATES: &[&str] = &[
    "type", "write", "dictate", "say", "paste", "add", "append", "insert",
];

impl Agent {
    /// The app and the window in front: as last reported, else from the context and the screen read.
    fn front_and_title(&self, els: &[Element]) -> (String, String) {
        let (mut app, mut title) = self.px.front();
        if app.is_empty() {
            app = self.context_snapshot().frontmost_app.unwrap_or_default();
        }
        if title.is_empty() {
            title = els
                .iter()
                .find(|e| e.role == "Window")
                .map(|e| e.label.trim().to_string())
                .unwrap_or_default();
        }
        (app, title)
    }

    /// Text goes into a box that is chosen or has the focus. A plan that presses something and
    /// then types without saying where was made before the new view was seen; one that only types
    /// with no box in focus does not know where it goes. Those calls are held back: the step after
    /// the screen is read picks the box.
    pub(super) async fn hold_blind_typing(
        &self,
        calls: &mut Vec<ToolCall>,
        request: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        if !self.finish_requests || self.platform == Platform::Android {
            return;
        }
        if super::repair::one_new_tab(calls) {
            // The tab and its address were all of the plan: nothing is typed into it again.
            rep.rules.push(
                if calls.len() == 1 {
                    "own.new_tab_at"
                } else {
                    "one_new_tab"
                }
                .into(),
            );
        }
        // "Go to Appearance and switch to dark" planned as the way there only.
        if let Some(dark) = super::sense::asks_dark_or_light(asking_part(request)).filter(|_| {
            !calls.is_empty() && !calls.iter().any(|c| c.name == "display_set_dark_mode")
        }) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if is_settings(&front) {
                rep.rules.push("dark_or_light".into());
                calls.push(ToolCall::new(
                    "display_set_dark_mode",
                    json!({ "enabled": dark }),
                ));
            }
        }
        // "Activate the Chrome tab" planned as a switch to no tab in particular: the browser is
        // brought to the front.
        for c in calls.iter_mut().filter(|c| c.name == "browser_tab_switch") {
            let aimed = ["index", "match", "relative"]
                .iter()
                .any(|k| c.arguments.get(k).is_some());
            if let (false, Some(b)) = (
                aimed,
                c.arguments
                    .get("browser")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            ) {
                rep.rules.push("browser_to_front".into());
                *c = ToolCall::new("app_open", json!({ "app": b }));
            }
        }
        // "Play it" is planned without a look at the screen, and what is selected there counts.
        if matches!(calls.as_slice(), [c] if c.name == "media_play_pause") {
            let app = self.refresh_front(cancel).await.unwrap_or_default();
            if matches!(app.as_str(), "Finder" | "File Explorer" | "Files") {
                let els = self
                    .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
                    .await
                    .unwrap_or_default();
                if let Some(r) = chosen_media(request, &app, &els) {
                    rep.rules.push("play_the_file".into());
                    *calls = vec![ToolCall::new("ui_click", json!({ "ref": r, "count": 2 }))];
                }
                return;
            }
            // The media key turns a pause into a play. The player in view says which it is.
            let els = self.fresh_screen(cancel, rep).await;
            match player_button(request, &els) {
                Player::Press(r) => {
                    rep.rules.push("player_button".into());
                    *calls = vec![ToolCall::new("ui_click", json!({ "ref": r }))];
                }
                Player::Already(say) => {
                    rep.rules.push("look_before_typing".into());
                    calls.clear();
                    rep.route = Route::Reply;
                    rep.message = say.into();
                    rep.reply = Some(say.into());
                }
                Player::Unseen => {}
            }
            return;
        }
        let known0 = self.known_elements();
        // "screen: the zoom in button" where the app has that command in a menu.
        if calls.iter().any(|c| {
            c.name == "ui_click"
                && c.arguments
                    .get("ref")
                    .and_then(Value::as_str)
                    .is_some_and(|r| r.starts_with("screen:"))
        }) {
            self.menus_for_refs(calls, cancel, rep).await;
        }
        // A tab of the window: the boxes on it were not seen when the rest was planned.
        let tab = calls.iter().position(|c| {
            c.name == "ui_click"
                && Self::guard_target(c, &known0)
                    .is_some_and(|e| matches!(e.role.as_str(), "Tab" | "TabItem" | "RadioButton"))
        });
        if let Some(i) = tab {
            let blind = |c: &ToolCall| {
                c.name == "ui_type"
                    || c.arguments
                        .get("ref")
                        .and_then(Value::as_str)
                        .is_some_and(|r| r.starts_with("screen:"))
            };
            if calls[i + 1..].iter().any(blind) {
                rep.rules.push("look_before_typing".into());
                let rest = calls.split_off(i + 1);
                *self.held.lock().unwrap_or_else(|e| e.into_inner()) =
                    rest.into_iter().filter(|c| c.name == "ui_type").collect();
                return;
            }
        }
        // A settings pane is planned from the words alone: the window in front may have it.
        let known0 = if matches!(calls.as_slice(), [c] if c.name == "settings_open") {
            self.px_elements(cancel, rep, Some(Duration::from_millis(1500)))
                .await
                .unwrap_or(known0)
        } else {
            known0
        };
        let said = self.with_before(request);
        if let Some(b) = button_for_delete_key(calls, &known0) {
            if !ends_unsaid(&said, &b.label) {
                rep.rules.push("delete_button".into());
                calls.pop();
                calls.push(ToolCall::new("ui_click", json!({ "ref": b.r#ref })));
            }
        }
        // The settings window in front has the pane: no other window is opened for it.
        if let [c] = calls.as_slice() {
            let (app, title) = self.front_and_title(&known0);
            let pane = (c.name == "settings_open")
                .then(|| pane_in_view(request, &format!("{app} {title}"), &known0))
                .flatten();
            if let Some(p) = pane {
                rep.rules.push("pane_in_view".into());
                *calls = vec![ToolCall::new("ui_click", json!({ "ref": p.r#ref }))];
                return;
            }
            let other = (c.name == "ui_click")
                .then(|| Self::guard_target(c, &known0))
                .flatten()
                .is_some_and(|e| another_version(request, &e.label));
            if other {
                rep.rules.push("look_first".into());
                calls.clear();
                let ask = "I do not see that version here.".to_string();
                rep.message.clone_from(&ask);
                rep.reply = Some(ask);
                return;
            }
            let value = (c.name == "ui_click")
                .then(|| Self::guard_target(c, &known0))
                .flatten()
                .and_then(|e| value_cell(request, e, &known0));
            if let Some(v) = value {
                rep.rules.push("value_cell".into());
                *calls = vec![ToolCall::new("ui_click", json!({ "ref": v.r#ref }))];
                return;
            }
        }
        let ask = |calls: &mut Vec<ToolCall>, rep: &mut RequestReport, rule: &str, q: String| {
            rep.rules.push(rule.into());
            calls.clear();
            rep.route = Route::Reply;
            rep.message.clone_from(&q);
            rep.reply = Some(q);
        };
        let grave = calls.iter().filter(|c| c.name == "ui_click").find_map(|c| {
            Self::guard_target(c, &known0)
                .filter(|e| ends_unsaid(&said, &e.label))
                .map(|e| cut(&e.label, 60))
        });
        if let Some(l) = grave {
            let q = format!("\"{l}\" is the nearest thing here. What exactly should go?");
            ask(calls, rep, "held.ends_unsaid", q);
            return;
        }
        // "And the other one too", after something was deleted: which one is not guessed.
        let g = words(request);
        let another = g.iter().any(|w| matches!(w.as_str(), "other" | "another"));
        let takes = words(&said)
            .iter()
            .any(|w| COMMITS[0].1.iter().any(|a| w.starts_with(a)));
        let presses = calls
            .iter()
            .filter(|c| c.name == "ui_click")
            .filter_map(|c| Self::guard_target(c, &known0))
            .any(|e| is_item(e) || e.role == "Button");
        let bare = g.iter().all(|w| {
            FILLERS.contains(&w.as_str())
                || matches!(
                    w.as_str(),
                    "the"
                        | "other"
                        | "another"
                        | "one"
                        | "too"
                        | "as"
                        | "that"
                        | "this"
                        | "do"
                        | "same"
                )
        });
        if another && bare && takes && presses {
            let q = "Which other one should go?".to_string();
            ask(calls, rep, "held.which_other", q);
            return;
        }
        // The button of the card that was named, not that of its neighbour.
        if !calls.is_empty() && calls.len() < 3 && calls.iter().all(|c| c.name == "ui_click") {
            let own = calls
                .iter()
                .rev()
                .filter_map(|c| Self::guard_target(c, &known0))
                .map(|aim| own_button(request, &said, aim, &known0))
                .find(|o| *o != Own::Unknown);
            match own {
                Some(Own::Is(b)) => {
                    let r = json!(b.r#ref);
                    if calls.len() > 1 || calls[0].arguments.get("ref") != Some(&r) {
                        rep.rules.push("own_button".into());
                        *calls = vec![ToolCall::new("ui_click", json!({ "ref": r }))];
                    }
                    return;
                }
                Some(Own::Several(name)) => {
                    let q = format!("There is more than one \"{name}\" here. Which one?");
                    ask(calls, rep, "held.several", q);
                    return;
                }
                _ => {}
            }
        }
        if let Some((kept, rule)) = tidy_presses(request, &said, calls, &known0) {
            rep.rules.push(rule.into());
            *calls = kept;
            if calls.is_empty() {
                let ask = "I could not tell which control does that.".to_string();
                rep.message.clone_from(&ask);
                rep.reply = Some(ask);
                return;
            }
        }
        // An action of the bar works on what is selected: that comes first.
        if calls.len() < 3 && calls.iter().all(|c| c.name == "ui_click") {
            let first = calls.iter().find_map(|c| {
                let b = Self::guard_target(c, &known0)?;
                Some((c.clone(), select_first(request, &said, b, &known0)?))
            });
            if let Some((c, r)) = first {
                rep.rules.push("select_first".into());
                *calls = vec![ToolCall::new("ui_click", json!({ "ref": r })), c];
                return;
            }
        }
        // A press on a box that opens a list: what follows was planned without seeing the list.
        let known = self.known_elements();
        let opener = calls.iter().position(|c| {
            c.name == "ui_click"
                && Self::guard_target(c, &known)
                    .is_some_and(|e| matches!(e.role.as_str(), "PopUpButton" | "MenuButton"))
        });
        if let Some(i) = opener.filter(|i| i + 1 < calls.len()) {
            rep.rules.push("look_after_opening".into());
            calls.truncate(i + 1);
            return;
        }
        let Some(i) = calls
            .iter()
            .position(|c| c.name == "ui_type" && c.arguments.get("ref").is_none())
        else {
            return;
        };
        // More words for the message the agent is writing go where that is.
        let names_a_box = self
            .known_elements()
            .iter()
            .any(|e| is_field(e) && !e.focused && names_the_field(request, e));
        if i == 0 && !names_a_box && self.drafts.recent(Duration::from_secs(90)).is_some() {
            return;
        }
        let blind = match calls[..i].last() {
            Some(c) if c.name == "ui_click" => {
                match Self::guard_target(c, &known) {
                    Some(e) => !is_field(e),
                    // Described for the pointing model: a box says so.
                    None => c
                        .arguments
                        .get("ref")
                        .and_then(Value::as_str)
                        .and_then(|r| r.strip_prefix("screen:"))
                        .is_some_and(|d| {
                            !words(d).iter().any(|w| {
                                matches!(
                                    w.as_str(),
                                    "box"
                                        | "field"
                                        | "bar"
                                        | "input"
                                        | "search"
                                        | "area"
                                        | "message"
                                        | "text"
                                )
                            })
                        }),
                }
            }
            Some(_) => false,
            None => {
                let first = words(request);
                let first = first.iter().find(|x| !FILLERS.contains(&x.as_str()));
                let known = self.known_elements();
                // "Type Old Drafts there" over a form with the cursor nowhere.
                let nowhere = self.parts
                    && (names_a_box
                        || is_a_form(&known) && !known.iter().any(|e| e.focused && is_field(e)));
                if first.is_some_and(|f| DICTATES.contains(&f.as_str())) && !nowhere {
                    false
                } else {
                    let els = self
                        .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
                        .await
                        .unwrap_or_default();
                    // "Now the name, it's Devika Rao" with the cursor in another box.
                    let named = |e: &Element| names_the_field(request, e);
                    let focus = els.iter().find(|e| e.focused && is_field(e));
                    focus.is_none_or(|f| !named(f) && els.iter().any(|e| is_field(e) && named(e)))
                }
            }
        };
        if blind {
            rep.rules.push("look_before_typing".into());
            *self.held.lock().unwrap_or_else(|e| e.into_inner()) = calls.split_off(i);
        }
    }

    /// Go on with a request after its first plan until the screen shows it. The binary turns it
    /// on; tests with a scripted model leave it off.
    pub fn set_finish_requests(&mut self, on: bool) {
        self.finish_requests = on;
    }

    /// Keep the part that every planner prompt begins with read on the model server.
    pub fn set_warm(&mut self, on: bool) {
        if on {
            self.planner.set_warm(nf_digest::CORE);
            self.planner.keep_warm();
        }
    }

    /// Have the model restate roundabout wording as a plain request before anything reads it.
    pub fn set_restate(&mut self, on: bool) {
        self.restate = on;
    }

    /// Show the model the last commands and how each went, as the chat it is part of.
    pub fn set_rolling_log(&mut self, on: bool) {
        self.rolling_log = on;
    }

    /// The calls of one further step, or `None` when it must not or need not run.
    fn step_calls(
        &self,
        step: &nf_planner::NextStep,
        e: Option<&Element>,
    ) -> Option<Vec<ToolCall>> {
        let click = |e: &Element, n: u32| {
            let mut a = json!({ "ref": e.r#ref });
            if n > 1 {
                a["count"] = json!(n);
            }
            ToolCall::new("ui_click", a)
        };
        match (step.next.as_str(), e) {
            ("click", Some(e)) if e.enabled => Some(vec![click(e, 1)]),
            ("double_click", Some(e)) if e.enabled => Some(vec![click(e, 2)]),
            ("type", Some(e)) if e.enabled && is_field(e) => {
                let text = step.text.trim();
                let held = e.value.trim();
                if text.is_empty() || held == text {
                    return None;
                }
                if held.is_empty() || e.role == "TextArea" {
                    return Some(vec![ToolCall::new(
                        "ui_type",
                        json!({ "ref": e.r#ref, "text": text }),
                    )]);
                }
                // What the box holds is replaced, not added to.
                let all = if self.platform == Platform::MacOs {
                    "cmd+a"
                } else {
                    "ctrl+a"
                };
                Some(vec![
                    click(e, 1),
                    ToolCall::new("ui_key", json!({ "chord": all })),
                    ToolCall::new("ui_type", json!({ "text": text })),
                ])
            }
            _ => None,
        }
    }

    /// The first plan of a request. A model that asks back what was just asked for gets the yes
    /// that the request already was.
    pub(super) async fn plan_or_take_yes(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Result<Option<Vec<ToolCall>>, String> {
        if let Some(calls) = self.letter_picks(tr, trace, cancel, rep).await {
            return Ok(Some(calls));
        }
        let planned = self.plan(tr, trace, cancel, rep, &[], false).await;
        let (Ok(None), true, Some(q)) = (&planned, self.finish_requests, rep.reply.clone()) else {
            return planned;
        };
        let said = self.with_before(&tr.text);
        let Some(text) = asked_back(&q, &said) else {
            return planned;
        };
        rep.rules.push("asked_back".into());
        let order = Transcript {
            text,
            words: Vec::new(),
            ..tr.clone()
        };
        let put = (rep.route, rep.message.clone());
        rep.reply = None;
        rep.message.clear();
        let again = self.plan(&order, trace, cancel, rep, &[], false).await;
        if matches!(again, Ok(Some(_))) {
            return again;
        }
        (rep.route, rep.message, rep.reply) = (put.0, put.1, Some(q));
        Ok(None)
    }

    /// Look at the screen after the request ran and do what is still missing.
    pub(super) async fn finish_request(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        // "The recipes one", after "which folder should I delete?": the request is both sentences.
        let answers = self
            .rolling(&tr.text)
            .last()
            .is_some_and(|(_, went)| went.contains('?'));
        let whole = if answers {
            self.with_before(&tr.text)
        } else {
            tr.text.clone()
        };
        let goal = whole.as_str();
        let held = std::mem::take(&mut *self.held.lock().unwrap_or_else(|e| e.into_inner()));
        let last_tool = rep.calls.last().map(|c| c.tool.clone()).unwrap_or_default();
        // "The second one": the pick was the whole request.
        let picked = rep.rules.iter().any(|r| r.starts_with("ref_store"))
            && (rep.transcript.split_whitespace().count() <= 6
                || opens_one_thing(goal) && !has_more_parts(asking_part(goal)));
        if !self.finish_requests {
            return;
        }
        // Nothing ran because the thing was not found: the screen is looked at once more, with
        // the request as a whole, before that question is put.
        // Who "him" is, the screen does not say: that stays a question.
        let to_someone = goal
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| matches!(w, "him" | "her" | "them"))
            && guard::asks_to_send(goal);
        // Over an open dialog the words are about its buttons, not about texts that sound alike.
        let dialog = self
            .known_elements()
            .iter()
            .any(|e| matches!(e.role.as_str(), "Sheet" | "Dialog"));
        let unfound = rep.calls.is_empty()
            && !to_someone
            // Words that were not to be written stay unwritten.
            && !rep.rules.iter().any(|r| r == "unasked_message")
            && (nf_screen::cascade::is_unsure_question(&rep.message)
                || rep.rules.iter().any(|r| {
                    // "Okay, same error again." asks for nothing: what was held back stays so.
                    (r == "unasked_submit_or_repeat" && evidence::clearly_asks(goal))
                        || r == "offer_add"
                        || r == "low_confidence_asked"
                        || r == "named_missing"
                        || r == "look_first"
                        // What was planned was not it; what they asked for is still to be done.
                        || (r == "unlicensed_action" && evidence::clearly_asks(goal))
                        || (r == "salience_ask" && dialog)
                })
                || rep.skill.is_some() && rep.message.starts_with("I could not"));
        let put = (rep.route, rep.message.clone(), rep.reply.clone());
        if unfound {
            rep.route = Route::Screen;
            rep.message.clear();
            rep.reply = None;
        }
        // "Select the Neem room" pressed the box that lists the rooms.
        let opened = rep.calls.last().is_some_and(|c| {
            let call = ToolCall::new(&c.tool, c.args.clone());
            c.tool == "ui_click"
                && Self::guard_target(&call, &self.known_elements()).is_some_and(|e| {
                    matches!(e.role.as_str(), "PopUpButton" | "MenuButton") || only_leads(goal, e)
                })
        });
        // What they said and no box holds: then nothing below ends it early.
        let start = self.known_elements();
        let owed = self.owed(goal, &start, &start, rep);
        let ran_fine = rep.calls.iter().all(|c| c.ok == Some(true))
            && (!rep.calls.is_empty() || !held.is_empty() || unfound);
        if picked
            || !ran_fine
            || rep.reply.is_some()
            || rep.task.is_some()
            || (rep.skill.is_some() && !unfound)
            || !matches!(rep.route, Route::Fast | Route::Screen | Route::Planner)
            || (held.is_empty()
                && !unfound
                && !opened
                && owed.is_empty()
                && !may_be_unfinished(goal, &last_tool))
        {
            return;
        }
        // A right click or a double click is one press and leaves its menu open.
        if self.has_how()
            && rep
                .calls
                .iter()
                .any(|c| c.tool == "ui_click" && c.ok == Some(true))
        {
            return;
        }
        // What was found by plain sense, by its description, by counting titles or by who made it
        // was the whole request.
        let sure = rep.rules.iter().any(|r| {
            r.starts_with("own.")
                || r.starts_with("described")
                || matches!(
                    r.as_str(),
                    "salience:counted from the top of the page"
                        | "salience:the title on the card of that name"
                )
        });
        let whole = rep.rules.iter().any(|r| super::sense::is_whole(r));
        if sure
            && owed.is_empty()
            && held.is_empty()
            && !unfound
            && (whole || !has_more_parts(asking_part(goal)))
        {
            return;
        }
        // The text in the box stands as it was asked for.
        if rep.rules.iter().any(|r| r == "own.edit_text") {
            return;
        }
        // "Close that popup" pressed Escape: what lay on top is gone, and a press would open it again.
        if rep.rules.iter().any(|r| r == "close_on_top") {
            return;
        }
        // "Open YouTube Music" pressed the one thing called just that, or the only one that
        // sounds like it: it is open now. The link of
        // the same name on the page behind it is not the next step.
        if held.is_empty()
            && owed.is_empty()
            && !unfound
            && !opened
            && rep.rules.iter().any(|r| {
                r.starts_with("salience:exact label") || r == "salience:close name, the only match"
            })
            && opens_one_thing(goal)
            && !rep.calls.last().is_some_and(|c| {
                let els = self.known_elements();
                Self::guard_target(&ToolCall::new(&c.tool, c.args.clone()), &els)
                    .is_some_and(|e| opens_by_double_click(e, &els, &self.front_and_title(&els).0))
            })
        {
            return;
        }
        // "Search YouTube" opened youtube.com: the page that is open is what they asked for.
        if held.is_empty() && !unfound && last_tool == "browser_open_url" {
            let url = rep
                .calls
                .last()
                .and_then(|c| c.args.get("url"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if is_the_page(asking_part(goal), url) {
                return;
            }
        }
        // "Open Chrome and search YouTube", "close this one and then open the X tab": as many steps
        // ran as the request has parts.
        let step = |t: &str| {
            t.starts_with("app_")
                || t.starts_with("browser_")
                || matches!(t, "settings_open" | "ui_click")
        };
        let asked = words(asking_part(goal));
        let parts = 1 + asked
            .iter()
            .enumerate()
            .filter(|(i, w)| {
                *w == "then" || *w == "and" && asked.get(i + 1).is_none_or(|n| n != "then")
            })
            .count();
        let clicks_only = rep.calls.iter().all(|c| c.tool == "ui_click");
        if held.is_empty()
            && owed.is_empty()
            && !unfound
            && !opened
            && !clicks_only
            && parts > 1
            && rep.calls.iter().all(|c| step(&c.tool))
            && rep.calls.len() >= parts
        {
            return;
        }
        // "Open Asha and then Neel and then Omar": each of them was pressed.
        let on: Vec<&str> = rep.calls.iter().filter_map(|c| c.on.as_deref()).collect();
        if held.is_empty()
            && owed.is_empty()
            && !unfound
            && !opened
            && clicks_only
            && on.len() == rep.calls.len()
            && each_part_pressed(goal, &on)
        {
            return;
        }
        // What the last press landed on: pressing it again would undo it.
        let mut pressed: HashSet<String> = HashSet::new();
        // A page of a form was turned in this request: its buttons stand on the next page anew.
        let mut turned_once = false;
        let mut names_pressed: HashSet<(String, String)> = HashSet::new();
        let before = self.known_elements();
        let id = |e: &Element| format!("{}|{}|{:?}", e.role, e.label, e.frame);
        if let Some(c) = rep.calls.last().filter(|c| c.tool == "ui_click") {
            let call = ToolCall::new("ui_click", c.args.clone());
            if let Some(e) = Self::guard_target(&call, &before) {
                // "Archive the pump repair" pressed Archive: the press was the request.
                let first = words(goal)
                    .into_iter()
                    .find(|w| !FILLERS.contains(&w.as_str()))
                    .unwrap_or_default();
                if held.is_empty()
                    && owed.is_empty()
                    && e.is_actionable()
                    && !is_field(e)
                    && !opened
                    && words(&e.label).first() == Some(&first)
                    && !may_be_unfinished(&format!("click {goal}"), "ui_click")
                {
                    return;
                }
                names_pressed.insert((e.role.clone(), e.label.clone()));
                let n = c.args.get("count").and_then(Value::as_u64).unwrap_or(1);
                pressed.insert(format!(
                    "{}|{}",
                    if n > 1 { "double_click" } else { "click" },
                    id(e)
                ));
            }
        }
        // Nothing can be left of it: no look, and no model to imagine a further step.
        // Nothing of the sentence may still be owed (agent/parts.rs): a value in no box, a choice
        // not taken or a button not pressed keeps the look.
        if held.is_empty()
            && !unfound
            && !opened
            && owed.is_empty()
            && !self.something_owed(goal, &before, &start, rep)
            && self.nothing_left(goal, rep, &before)
        {
            // Only the model is left out, not the wait and the read before it: the next request
            // meets the page whole. "Search for lighthouse" right after YouTube was opened found
            // no box yet and went to the planner.
            self.wait_for_the_screen(cancel, rep).await;
            return;
        }
        // Where the plan pressed.
        let mut pressed_at: Vec<(i64, i64, i64, i64)> = rep
            .calls
            .iter()
            .filter(|c| c.tool == "ui_click")
            .filter_map(|c| {
                Self::guard_target(&ToolCall::new("ui_click", c.args.clone()), &before)?.frame
            })
            .collect();
        let earlier = self.rolling(goal);
        let mut done = if rep.calls.is_empty() {
            "nothing yet".to_string()
        } else {
            plain::message(&rep.message, &rep.calls, &before)
        };
        // The screen as it was before the first plan ran, to tell whether that did anything.
        let places = nf_screen::spatial::said(goal).place.is_some();
        let area = |els: &[Element]| places.then(|| nf_screen::spatial::area_of(els)).flatten();
        let first = lines(&listed(&before, goal), area(&before));
        let mut seen = first.clone();
        let mut steps_run = 0;
        // The last press opened a menu: what was named may be in it.
        let mut in_a_menu = opened;
        let mut typed = false;
        let mut hint = String::new();
        let mut last_step: Option<usize> = None;
        // Where a double click went: the row and its cell are one item, opened once.
        let mut opened_at: Vec<(i64, i64, i64, i64)> = Vec::new();
        let mut open_now: Option<String> = None;
        // Steps the last look named beforehand, with the window they were named in.
        let mut ahead: VecDeque<Ahead> = VecDeque::new();
        let mut ahead_in = (String::new(), String::new());
        // What the last look said was missing and the step that ran for it.
        let mut last: Option<super::enough::Last> = None;
        let mut last_on: Option<(String, Frame)> = None;
        // What was still owed at an earlier look: it is asked for once, and not a second time.
        let mut asked_for: HashSet<String> = HashSet::new();
        let mut page = start.clone();
        let most = if self.parts { 2 * MAX_STEPS } else { MAX_STEPS };
        for round in 0..=most {
            if cancel.is_cancelled() {
                rep.route = Route::Cancelled;
                return;
            }
            // The last of the things they named was pressed in the step before.
            let on: Vec<&str> = rep.calls.iter().filter_map(|c| c.on.as_deref()).collect();
            if steps_run > 0
                && !unfound
                && on.len() == rep.calls.len()
                && rep.calls.iter().all(|c| c.tool == "ui_click")
                && each_part_pressed(goal, &on)
            {
                rep.rules.push("finish.all_pressed".into());
                open_now = None;
                break;
            }
            if self.px.stream {
                self.px_settle(cancel, rep, self.cfg.perception.start_wait_ms)
                    .await;
            } else {
                Self::nap(Duration::from_millis(self.cfg.perception.settle_ms), cancel).await;
            }
            let Some(els) = self.px_elements(cancel, rep, None).await else {
                break;
            };
            let list = listed(&els, goal);
            // After the controls, the commands of the app's menus: all when the thing was not found
            // on the screen, else those that fit.
            let menus = self.app_menus(cancel).await;
            let commands: Vec<&Vec<String>> = if unfound {
                menus.iter().take(40).collect()
            } else {
                menus::fitting(goal, &menus, 5)
            };
            let mut now = lines(&list, area(&els));
            now.extend(
                commands
                    .iter()
                    .map(|p| format!("Command in the app menus \"{}\"", p.join(" > "))),
            );
            let still = !rep.calls.is_empty() && now == seen;
            let screen = numbered(&now, &seen);
            let (app, title) = self.front_and_title(&els);
            let note = if still {
                "\nThe last step changed nothing on the screen."
            } else {
                ""
            };
            let to_type = held
                .first()
                .filter(|_| !typed)
                .and_then(|c| c.arguments.get("text"))
                .and_then(Value::as_str);
            let open = still_open(goal, &now, &first, to_type);
            open_now.clone_from(&open);
            let turned = self.parts && another_page(&page, &els);
            page.clone_from(&els);
            let owed: Vec<String> = self
                .owed(goal, &els, &before, rep)
                .into_iter()
                .filter(|o| !asked_for.contains(o))
                .collect();
            turned_once |= turned;
            if turned {
                // The same place on the next page is another box. "Next" is another button there
                // only while something is still to be filled in: one page on was asked for once.
                pressed.retain(|p| !p.starts_with("type|") && owed.is_empty());
                if !owed.is_empty() {
                    names_pressed.clear();
                }
            }
            let must = open
                .iter()
                .chain(&owed)
                .map(|o| format!("\nNot done yet: {o}."))
                .collect::<String>();
            // Part of a longer task: what is done of it, what is in hand and what comes later, so
            // that this look neither does the next part nor misses what the last one left behind.
            let whole = self
                .checklist
                .then(|| self.task_block())
                .flatten()
                .map(|b| {
                    format!(
                        "\nThis is one step of a task. Do only the line \"now\":\n{}",
                        b.trim_end()
                    )
                })
                .unwrap_or_default();
            let text = format!(
                "They asked: \"{goal}\"\nDone so far: {done}{note}{must}{hint}{whole}\n\nThe screen now ({app}, {title}):\n{screen}"
            );
            // Nothing is known to be open, the last step did something and one thing was asked for:
            // a letter can say that the look below will find nothing.
            let plain = open.is_none()
                && !self.something_owed(goal, &els, &before, rep)
                && !unfound
                && !still
                && hint.is_empty()
                && parts == 1
                && (steps_run > 0 || !self.only_a_start(rep, &before));
            // A step named beforehand runs when nothing went otherwise: the last step changed its
            // own control and nothing else, the window is the same and the next control is there
            // as it was. It goes through every check below like any other. The first one that does
            // not fit drops the rest, and the screen is looked at again.
            let planned = ahead
                .pop_front()
                .filter(|_| open.is_none() && !still && hint.is_empty())
                .filter(|_| ahead_in == (app.clone(), title.clone()))
                .filter(|_| only_that_changed(&now, &list, &seen, last_on.as_ref()))
                .and_then(|a| a.now(&now));
            if planned.is_none() {
                ahead.clear();
            }
            // Owed is read anew here, not from the list above: what was asked for once is not done.
            if planned.is_none()
                && plain_enough(&open, unfound && steps_run == 0, &hint)
                && !self.something_owed(goal, &els, &before, rep)
                && self.that_was_all(goal, last.take(), &list, still, rep)
            {
                break;
            }
            if planned.is_none()
                && self
                    .letter_says_done(&earlier, &text, plain, trace, rep)
                    .await
            {
                rep.rules.push("finish.letter_done".into());
                break;
            }
            // Only a look at the screen names what is missing, a step named beforehand does not.
            let looked = planned.is_none();
            let step = if planned.is_some() {
                rep.rules.push("finish.ahead".into());
                planned
            } else {
                let g = trace.stage("finish");
                let unfinished = open.is_some() || !owed.is_empty();
                asked_for.extend(owed.iter().cloned());
                let step = self
                    .planner
                    .next_step(&earlier, &text, now.len(), unfinished)
                    .await;
                g.finish();
                step
            };
            seen = now;
            let Some(mut step) = step else { break };
            if !step.then.is_empty() && matches!(step.next.as_str(), "click" | "type") {
                ahead = step
                    .then
                    .iter()
                    .map_while(|a| Ahead::of(a, &seen, goal))
                    .collect();
                ahead_in = (app.clone(), title.clone());
            }
            if let (true, Some(e)) = (
                step.next == "type",
                step.on.checked_sub(1).and_then(|i| list.get(i)),
            ) {
                step.text = without_the_time(&step.text, e, &els);
                if let Some(t) = clock_form(&step.text).filter(|_| takes_a_time(e)) {
                    step.text = t;
                }
            }
            tracing::info!(have = %step.have, left = %step.left, next = %step.next, on = step.on, "after the step");
            rep.looks.push(format!(
                "have: {} | left: {} | {} {} {}",
                step.have, step.left, step.next, step.on, step.text
            ));
            // A setting that is not in view may be in another pane of the same window.
            if step.next == "none"
                && !step.left.trim().is_empty()
                && hint.is_empty()
                && is_settings(&format!("{app} {title}"))
                && list
                    .iter()
                    .any(|e| matches!(e.role.as_str(), "Row" | "Tab"))
            {
                rep.rules.push("finish.other_pane".into());
                hint = "\nWhat they asked for is not in view. Click the pane (a Row of the list) \
                        that is most likely to have it."
                    .to_string();
                continue;
            }
            // "Set the quality to ten eighty" and nothing of the kind in view: a person looks
            // behind the gear.
            if step.next == "none" && !step.left.trim().is_empty() && steps_run == 0 && unfound {
                if let Some(i) = way_to_settings(goal, &list) {
                    rep.rules.push("finish.settings_button".into());
                    step.next = "click".into();
                    step.on = i + 1;
                }
            }
            if step.left.trim().is_empty() || step.next == "none" || round == most {
                if !step.left.trim().is_empty() {
                    rep.rules.push("finish.left_open".into());
                }
                break;
            }
            // One press was asked for and it was made. Another one is only the model's idea of what
            // could come next, unless the first only opened the menu that holds what was named.
            if steps_run + usize::from(!pressed.is_empty()) > 0 && presses_one_thing(goal) {
                let inside = in_a_menu
                    && step.next == "click"
                    && step
                        .on
                        .checked_sub(1)
                        .and_then(|i| list.get(i))
                        .is_some_and(|e| is_named(goal, e));
                if !inside {
                    rep.rules.push("finish.one_press".into());
                    break;
                }
            }
            if let Some(e) = step.on.checked_sub(1).and_then(|i| list.get(i)) {
                in_a_menu = opens_a_list(e);
            }
            let on = step.on.checked_sub(1).and_then(|i| list.get(i)).copied();
            let on = on.map(|e| {
                let own = (step.next == "click" && step.on <= list.len())
                    .then(
                        || match own_button(goal, &self.with_before(goal), e, &els) {
                            Own::Is(b) => Some(b),
                            _ => value_cell(goal, e, &els),
                        },
                    )
                    .flatten();
                own.unwrap_or(e)
            });
            if (step.next == "click" || step.next == "double_click") && step.on <= list.len() {
                let Some(e) = on else { break };
                if step.next == "click" && is_item(e) && is_chosen(e, &els) && wants_it_opened(goal)
                {
                    rep.rules.push("finish.open_selected".into());
                    step.next = "double_click".into();
                }
                if step.next == "double_click" && !opens_by_double_click(e, &els, &app) {
                    if pressed.contains(&format!("click|{}", id(e))) {
                        // One press opened it.
                        rep.rules.push("finish.open_already".into());
                        break;
                    }
                    step.next = "click".into();
                }
                if another_version(goal, &e.label) {
                    rep.rules.push("finish.another_version".into());
                    break;
                }
                if let Some(f) = e.frame.filter(|_| step.next == "double_click") {
                    if opened_at.iter().any(|o| holds(*o, f) || holds(f, *o)) {
                        rep.rules.push("finish.open_already".into());
                        break;
                    }
                    opened_at.push(f);
                }
                // The tab they named is in front: another tab is never the next step.
                if e.role == "Tab"
                    && !unfound
                    && !is_named(goal, e)
                    && rep.calls.iter().any(|c| c.tool.starts_with("browser_tab"))
                {
                    rep.rules.push("finish.other_tab".into());
                    break;
                }
                // The one thing they wanted open was pressed: only that same thing is pressed again
                // (a second click that opens it), or what it brought up and they named.
                if steps_run + usize::from(!pressed.is_empty()) > 0
                    && !unfound
                    && opens_one_thing(goal)
                    && e.role != "MenuItem"
                    && !pressed_at
                        .iter()
                        .any(|p| e.frame.is_some_and(|f| holds(*p, f) || holds(f, *p)))
                    && !is_named(goal, e)
                {
                    rep.rules.push("finish.other_thing".into());
                    break;
                }
                if let Some(f) = e.frame {
                    pressed_at.push(f);
                }
                // Another control of the same name is another item, not the next step.
                if names_pressed.contains(&(e.role.clone(), e.label.clone()))
                    && !pressed.contains(&format!("{}|{}", step.next, id(e)))
                    && !pressed.contains(&format!("click|{}", id(e)))
                {
                    rep.rules.push("finish.twin".into());
                    break;
                }
                if !e.label.trim().is_empty() {
                    names_pressed.insert((e.role.clone(), e.label.clone()));
                }
                if !pressed.insert(format!("{}|{}", step.next, id(e))) {
                    rep.rules.push("finish.repeat".into());
                    // What it just did is all it can think of: there is nothing more to do here.
                    if !hint.is_empty() || (open.is_none() && last_step == Some(step.on)) {
                        break;
                    }
                    hint = format!(
                        "\n\"{}\" was pressed already and must not be pressed again.",
                        cut(&e.label, 60)
                    );
                    continue;
                }
                // The thing was not found, and this has nothing to do with it.
                if unfound && steps_run == 0 {
                    let said = self.with_before(goal);
                    // A pane of a settings window is only a place to look in.
                    let pane = matches!(e.role.as_str(), "Row" | "Tab")
                        && is_settings(&format!("{app} {title}"));
                    let named = !e.label.trim().is_empty() && (pane || has_to_do(&said, e));
                    if (!e.label.trim().is_empty() && !dialog && !named)
                        || (!named && strays_from_commit(goal, &e.label))
                        || takes_nothing_away(goal, e)
                    {
                        rep.rules.push("finish.unrelated".into());
                        if !hint.is_empty() {
                            break;
                        }
                        hint = format!(
                            "\n\"{}\" is not what they asked for. If it is an icon without a name, use find.",
                            cut(&e.label, 60)
                        );
                        continue;
                    }
                }
                // The button of a player reads "Pause" while it plays: "play the first video" is done.
                if stops_what_plays(goal, e) {
                    rep.rules.push("finish.plays".into());
                    break;
                }
                // Ticking "Send me the newsletter" sends nothing.
                let commits = !matches!(
                    e.role.as_str(),
                    "CheckBox" | "RadioButton" | "Switch" | "Cell" | "Row" | "TextField"
                );
                let typed_now = typed || rep.calls.iter().any(|c| c.tool == "ui_type");
                let sends = sends_what_is_typed(e, &els, typed_now)
                    && !guard::asks_to_send(&self.with_before(goal));
                if step.next == "click" && self.is_unasked_taking(goal, e, &els) {
                    rep.rules.push("parts.not_asked_to".into());
                    if owed.is_empty() || !hint.is_empty() {
                        break;
                    }
                    hint = format!(
                        "\nThey did not ask for \"{}\": only fill in what they said.",
                        cut(&e.label, 60)
                    );
                    continue;
                }
                if commits
                    && (unasked_commit(goal, &e.label)
                        || ends_unsaid(&self.with_before(goal), &e.label))
                    || sends
                {
                    rep.rules.push("finish.unasked_commit".into());
                    break;
                }
            }
            // Two icons without a name look the same in the list: the pointing model tells the arrow
            // to the next one from the arrow back.
            let nameless = |e: &Element| e.role == "Button" && e.label.trim().is_empty();
            let owned = on
                .is_some_and(|e| own_button(goal, &self.with_before(goal), e, &els) == Own::Is(e));
            let arrow = (step.next == "find" || step.next == "click" && on.is_some_and(nameless))
                .then(|| arrow_of_pair(goal, &els))
                .flatten()
                .filter(|a| !pressed.contains(&format!("click|{}", id(a))));
            let on = match arrow {
                Some(a) => {
                    rep.rules.push("finish.arrow".into());
                    step.next = "click".into();
                    step.on = 0;
                    pressed.insert(format!("click|{}", id(a)));
                    Some(a)
                }
                None => on,
            };
            let owned = owned || arrow.is_some();
            // Among bins without a name a guess could take the wrong thing away.
            let takes_away = takes_it_away(&words(goal))
                || COMMITS[0]
                    .1
                    .iter()
                    .any(|a| words(goal).iter().any(|w| w.starts_with(a)));
            if step.next == "click" && !owned && takes_away && on.is_some_and(nameless) {
                rep.rules.push("finish.which_bin".into());
                break;
            }
            if step.next == "click"
                && !owned
                && on.is_some_and(nameless)
                && list.iter().filter(|e| nameless(e)).count() > 1
            {
                rep.rules.push("finish.which_icon".into());
                step.next = "find".into();
                step.text = icon_for(&step.left, goal);
            }
            // A cell is written through the one box of the sheet, once the cell is selected.
            let boxes: Vec<&Element> = els.iter().filter(|e| is_field(e) && e.enabled).collect();
            let cell = on.filter(|e| step.next == "type" && matches!(e.role.as_str(), "Cell"));
            let mut select_cell: Option<String> = None;
            let mut in_cell = false;
            let on = match (cell, boxes.as_slice()) {
                (Some(c), [only]) => {
                    rep.rules.push("finish.cell_box".into());
                    in_cell = true;
                    // "Change travel to three thousand": the number beside the name changes.
                    let c = value_cell(goal, c, &els).unwrap_or(c);
                    if pressed.insert(format!("click|{}", id(c))) {
                        select_cell = Some(c.r#ref.clone());
                    }
                    Some(*only)
                }
                _ => on,
            };
            // Text goes into a box, also when the model names the cell or the label it is for.
            if step.next == "type" && on.is_some_and(|e| !is_field(e)) && hint.is_empty() {
                rep.rules.push("finish.not_a_box".into());
                hint = "\nThat is not a box. Text goes into a TextField, TextArea, SearchField or \
                        ComboBox of the list."
                    .to_string();
                continue;
            }
            let command = step
                .on
                .checked_sub(list.len() + 1)
                .and_then(|i| commands.get(i));
            let calls = if let Some(p) = command {
                let name = p.join(" > ");
                if !pressed.insert(name.clone()) || unasked_commit(goal, &name) {
                    break;
                }
                if unasked_file_act(&self.with_before(goal), p) {
                    rep.rules.push("finish.unasked_command".into());
                    break;
                }
                vec![ToolCall::new("menu_select", json!({ "path": p }))]
            } else if step.next == "find" {
                // Something to be seen and not listed, such as an icon: the pointing model looks.
                let what = step.text.trim();
                if (unfound && strays_from_commit(goal, what))
                    || what.is_empty()
                    || !pressed.insert("find".into())
                    || unasked_commit(goal, what)
                {
                    break;
                }
                let mut found = vec![ToolCall::new(
                    "ui_click",
                    json!({ "ref": format!("screen: {what}") }),
                )];
                if self
                    .resolve_screen_refs(&mut found, goal, trace, cancel, rep)
                    .await
                    .is_err()
                {
                    rep.rules.push("finish.not_found".into());
                    break;
                }
                // Outside of the window it is the menu bar or another app.
                let inside = found.first().is_some_and(|c| {
                    c.arguments.get("ref").is_some() || Self::guard_target(c, &els).is_some()
                });
                if !inside {
                    rep.rules.push("finish.found_outside".into());
                    break;
                }
                // The pointing model always points somewhere. A control with a name of its own
                // that has nothing to do with the request is not what was looked for.
                let clicked = || {
                    let ran = rep.calls.iter();
                    ran.filter(|c| c.tool == "ui_click").map(|c| &c.args)
                };
                if found.first().is_some_and(|c| pressed_there(c, clicked())) {
                    rep.rules.push("finish.repeat".into());
                    break;
                }
                let other = found
                    .first()
                    .and_then(|c| switch_at(c, &els).or_else(|| Self::guard_target(c, &els)))
                    .and_then(|e| {
                        let mut e = e.clone();
                        if let Some(l) = row_name(&e, &els) {
                            e.label = l;
                        }
                        (e.is_actionable() && !e.label.trim().is_empty()).then_some(e)
                    })
                    .filter(|e| !has_to_do(&self.with_before(goal), e) && !has_to_do(what, e));
                if let Some(e) = &other {
                    rep.rules.push("finish.found_other".into());
                    if !hint.is_empty() {
                        break;
                    }
                    hint = format!(
                        "\nWhat they mean is not in view, and \"{}\" is something else. Open the page or pane that has it, if there is one.",
                        cut(&e.label, 60)
                    );
                    continue;
                }
                found
            } else if step.next == "return" {
                if !els.iter().any(|e| e.focused && is_field(e)) || !pressed.insert("return".into())
                {
                    break;
                }
                vec![ToolCall::new("ui_key", json!({ "chord": "enter" }))]
            } else {
                let said = self.with_before(goal);
                if step.next == "type" && !was_said(&step.text, &said) {
                    rep.rules.push("finish.not_said".into());
                    if !hint.is_empty() {
                        break;
                    }
                    hint = format!(
                        "\nThey never said \"{}\": that box stays as it is.",
                        cut(&step.text, 60)
                    );
                    continue;
                }
                // What the plan typed is in: the same words are not typed a second time.
                if step.next == "type"
                    && rep.calls.iter().any(|c| {
                        c.tool == "ui_type"
                            && c.args
                                .get("text")
                                .and_then(Value::as_str)
                                .is_some_and(|t| t.trim().eq_ignore_ascii_case(step.text.trim()))
                    })
                {
                    rep.rules.push("finish.typed_already".into());
                    break;
                }
                // A box is filled once: a second value for it is a second thought of the model.
                if step.next == "type"
                    && on.is_some_and(|e| !pressed.insert(format!("type|{}|{:?}", e.role, e.frame)))
                {
                    rep.rules.push("finish.typed_twice".into());
                    if self.parts && hint.is_empty() {
                        // The value belongs to a box that is not here yet.
                        hint = format!(
                            "\nThat box holds what belongs in it. If no box here is for \"{}\", press the button that leads on.",
                            cut(&step.text, 60)
                        );
                        continue;
                    }
                    break;
                }
                let Some(mut c) = self.step_calls(&step, on) else {
                    break;
                };
                // The box of a sheet writes into the chosen cell on return.
                if in_cell {
                    if let Some(r) = select_cell {
                        c.insert(0, ToolCall::new("ui_click", json!({ "ref": r })));
                    }
                    c.push(ToolCall::new("ui_key", json!({ "chord": "enter" })));
                    pressed.insert("return".into());
                }
                if step.next == "click" {
                    let first =
                        on.and_then(|e| select_first(goal, &self.with_before(goal), e, &els));
                    if let Some(r) = first {
                        rep.rules.push("select_first".into());
                        c.insert(0, ToolCall::new("ui_click", json!({ "ref": r })));
                    }
                }
                c
            };
            if calls.iter().any(|c| self.is_unasked_ring(goal, c)) {
                rep.rules.push("finish.unasked_ring".into());
                break;
            }
            if calls.iter().any(|c| self.is_unasked_page_turn(goal, c)) {
                rep.rules.push("finish.page_turn".into());
                break;
            }
            let (route, message) = (rep.route, rep.message.clone());
            let what = on
                .map(|e| cut(&e.label, 60))
                .or_else(|| command.map(|p| p.join(" > ")))
                .unwrap_or_default();
            let ran = self
                .authorize_and_run(calls, goal, false, trace, cancel, rep, started)
                .await;
            if rep.route == Route::Cancelled {
                return;
            }
            if ran.is_empty() || ran.iter().any(|s| !s.outcome.ok) {
                // A guard stopped it: what ran before stands, and nothing more is tried.
                rep.rules.push("finish.stopped".into());
                if ran.is_empty() {
                    (rep.route, rep.message, rep.reply) = (route, message, None);
                }
                break;
            }
            steps_run += 1;
            // "Make a new document" and File > New: the command says what they said.
            if command.is_some_and(|p| is_the_command(goal, p)) {
                rep.rules.push("finish.command_was_it".into());
                open_now = None;
                break;
            }
            last_step = Some(step.on);
            last = (looked && step.then.is_empty())
                .then(|| super::enough::Last::new(&step, on, &list));
            last_on = on.and_then(|e| Some((e.role.clone(), e.frame?)));
            typed |= step.next == "type";
            if self.parts && step.next == "type" && (turned_once || super::parts::is_a_form(&els)) {
                // A button of a form pressed before the box was filled took nothing, and "Next"
                // of the page before is another button: it may be pressed now. Not in a chat or a
                // list, where Send or Add took what stood in the box.
                pressed.retain(|p| !p.starts_with("click|Button|"));
                names_pressed.retain(|(role, _)| role != "Button");
            }
            hint.clear();
            rep.rules.push(format!("finish.{}", step.next));
            self.note_typed(&ran);
            self.remember(goal, &ran);
            done.push_str(&match step.next.as_str() {
                "type" => format!(" Typed \"{}\" into the box \"{what}\".", step.text.trim()),
                "return" => " Pressed return.".to_string(),
                "find" => format!(" Pressed {}.", step.text.trim()),
                n => format!(" Did a {} on \"{what}\".", n.replace('_', " ")),
            });
        }
        // No box on the screen at all: what was planned runs as it was.
        if steps_run == 0 && !held.is_empty() && !self.known_elements().iter().any(is_field) {
            rep.rules.push("finish.typed_as_planned".into());
            let ran = self
                .authorize_and_run(held, goal, false, trace, cancel, rep, started)
                .await;
            self.note_typed(&ran);
            self.remember(goal, &ran);
            steps_run += usize::from(!ran.is_empty());
        }
        if unfound {
            if steps_run == 0 {
                (rep.route, rep.message, rep.reply) = put;
                if let Some(said) = nf_screen::cascade::not_there(&rep.message) {
                    rep.rules.push("not_there".into());
                    rep.message.clone_from(&said);
                    rep.reply = Some(said);
                }
                return;
            }
            rep.rules.push("finish.instead_of_asking".into());
            self.drop_offer();
        }
        if rep.calls.is_empty() && rep.route != Route::Reply {
            // There are boxes and none was clearly the one: that is said, not guessed.
            let said = "I could not tell which box that goes in.".to_string();
            rep.route = Route::Reply;
            rep.message = said.clone();
            rep.reply = Some(said);
            return;
        }
        if steps_run > 0 && !matches!(rep.route, Route::Reply | Route::Refused) {
            rep.message.clear();
            self.finish_message(rep);
        }
        // Known from the screen, not judged: that is said, in place of a plain "done".
        // "Click on the three dots" asked for the menu, and it is open.
        let menu_wanted =
            |o: &String| o.contains("menu is open") && presses_one_thing(asking_part(&tr.text));
        if let Some(o) = open_now
            .filter(|_| !matches!(rep.route, Route::Reply | Route::Refused))
            .filter(|o| !menu_wanted(o))
        {
            rep.rules.push("finish.said_open".into());
            rep.message = format!("{} It is not finished: {o}.", rep.message.trim_end());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // "Play the first video" played it and then pressed "Pause (k)" (trial of 26 Dec).
    #[test]
    fn what_plays_is_not_paused_by_a_request_to_play() {
        let els = nf_screen::parse_tree(concat!(
            "e1 Button \"Pause (k)\" @10,10,40,40\n",
            "e2 Button \"Play (k)\" @10,10,40,40\n",
            "e3 Button \"Next\" @60,10,40,40\n",
        ));
        assert!(stops_what_plays("play the first video", &els[0]));
        assert!(!stops_what_plays("pause the video", &els[0]));
        assert!(!stops_what_plays("pause the video", &els[1]));
        assert!(!stops_what_plays("play the first video", &els[1]));
        assert!(!stops_what_plays("play the first video", &els[2]));
    }

    // "Get rid of this picture" pressed "Photos 247k" and then "Mountain" (trial of 26 Dec).
    #[test]
    fn a_thing_is_not_taken_away_by_going_somewhere_else() {
        let els = nf_screen::parse_tree(concat!(
            "e1 Link \"Photos 247k\" @10,10,80,20\n",
            "e2 Link \"Mountain\" @10,40,80,20\n",
            "e3 Button \"Delete\" @10,70,80,20\n",
            "e4 Button \"More options\" @10,100,80,20\n",
            "e5 Image \"Picture of a lake\" @10,130,80,80\n",
            "e6 Button \"Share\" @10,220,80,20\n",
            "e7 Button \"Clear\" @10,250,20,20\n",
            "e8 Button @40,250,20,20\n",
        ));
        let on = |r: &str| els.iter().find(|e| e.r#ref == r).unwrap();
        for goal in [
            "get rid of this picture",
            "delete this photo",
            "take this picture off here",
        ] {
            for r in ["e1", "e2", "e6", "e7", "e8"] {
                assert!(takes_nothing_away(goal, on(r)), "{goal} {r}");
            }
            for r in ["e3", "e4"] {
                assert!(!takes_nothing_away(goal, on(r)), "{goal} {r}");
            }
        }
        assert!(!takes_nothing_away("get rid of this picture", on("e5")));
        assert!(!takes_nothing_away("clear the search", on("e7")));
        assert!(!takes_nothing_away("open the photos", on("e1")));
        assert!(!takes_nothing_away("take me to the mountain", on("e2")));
    }

    #[test]
    fn only_a_request_that_may_have_more_to_it_is_looked_at_again() {
        for (goal, tool) in [
            ("Uh, set a timer for 4 minutes.", "ui_click"),
            ("Can you open the invoice, the forty two one?", "ui_click"),
            ("select the old draft and delete it", "ui_click"),
            ("Open Notes and start a new one", "app_open"),
        ] {
            assert!(may_be_unfinished(goal, tool), "{goal}");
        }
        for (goal, tool) in [
            ("Click the blue one", "ui_click"),
            ("Okay, scroll down", "ui_key"),
            ("Open Notes", "app_open"),
            ("Turn the volume down", "audio_change_volume"),
            ("Close this", "ui_key"),
            (
                "That's not uh profile. Could you please select the last profile?",
                "ui_click",
            ),
        ] {
            assert!(!may_be_unfinished(goal, tool), "{goal}");
        }
    }

    #[test]
    fn a_press_that_can_not_be_taken_back_needs_its_word() {
        assert!(unasked_commit("fill in my name", "Pay now"));
        assert!(unasked_commit("open the old draft", "Delete"));
        assert!(!unasked_commit("get rid of the old draft", "Delete"));
        assert!(!unasked_commit("set a timer for 4 minutes", "Start"));
    }

    #[test]
    fn what_was_asked_for_is_not_asked_back() {
        assert_eq!(
            asked_back(
                "Do you want me to remove Roomtalk from the Dock?",
                "Uh, take Roomtalk off the dock."
            )
            .as_deref(),
            Some("remove Roomtalk from the Dock")
        );
        assert!(asked_back("Do you want me to quit Daybook?", "And Daybook too.").is_none());
        assert!(asked_back("Do you want me to open Notes?", "What a day.").is_none());
        assert!(asked_back("Which one do you mean?", "Open the notes").is_none());
    }

    #[test]
    fn only_what_was_said_is_typed() {
        assert!(was_said("Devika Rao", "Fill my name as Devika Rao"));
        assert!(was_said("30", "Could you start a half hour timer for me?"));
        assert!(was_said(
            "7:30 AM",
            "an alarm at seven thirty in the morning"
        ));
        assert!(was_said(
            "devika@example.org",
            "And the email is devika at example dot org."
        ));
        assert!(!was_said("your name", "Book the Neem room for 5 people"));
        assert!(!was_said(
            "john@mail.com",
            "Book the Neem room for 5 people"
        ));
        assert!(!was_said("30", "Set the timer"));
    }

    #[test]
    fn the_named_item_is_selected_before_the_bar_acts_on_it() {
        let els = nf_screen::parse_tree(
            "e1 Button \"Archive\" @560,46,88,30\n\
             e2 Row \"Asha Pillai | Trip photos | 10:42\" @290,100,420,64\n\
             e3 Row \"Bank of Kadal | Your statement is ready | 09:15\" @290,170,420,64\n\
             e4 Row \"Neel Rao | Lunch on Friday?\" @290,240,420,64 [selected]",
        );
        let first = |t: &str| select_first(t, t, &els[0], &els);
        assert_eq!(
            first("Archive the one from the bank.").as_deref(),
            Some("e3")
        );
        assert_eq!(first("Archive Neel's mail"), None);
        assert_eq!(first("Archive it"), None);
        // On every card a button of its own: nothing to select.
        let cards = nf_screen::parse_tree(
            "e1 Button \"Save\" @10,10,80,30\ne2 Button \"Save\" @10,210,80,30\ne3 Row \"Wool throw\" @10,180,80,20",
        );
        let throw = "Save the wool throw";
        assert_eq!(select_first(throw, throw, &cards[1], &cards), None);
        // The request before it counts only when this one names nothing.
        let before = "Archive the one from the bank. And archive the trip photos.";
        assert_eq!(
            select_first("And archive the trip photos.", before, &els[0], &els).as_deref(),
            Some("e2")
        );
        let before = "Open the one from the bank. Archive it.";
        assert_eq!(
            select_first("Archive it.", before, &els[0], &els).as_deref(),
            Some("e3")
        );
    }

    #[test]
    fn a_button_on_every_card_belongs_to_the_card_that_was_named() {
        let els = nf_screen::parse_tree(
            "e1 WebArea \"Kettle and Loom\" @80,120,1280,750\n\
             e2 Link \"Clay mug\" @320,420,220,26\n\
             e3 Button \"Add to cart\" @320,490,130,36\n\
             e4 Button \"Save\" @460,490,80,36\n\
             e5 Link \"Copper kettle\" @582,420,220,26\n\
             e6 Button \"Add to cart\" @582,490,130,36\n\
             e7 Button \"Save\" @722,490,80,36",
        );
        let own = |t: &str, before: &str, i: usize| match own_button(t, before, &els[i], &els) {
            Own::Is(e) => Some(e.r#ref.clone()),
            _ => None,
        };
        let kettle = "Add the copper kettle to my cart.";
        assert_eq!(own(kettle, kettle, 2).as_deref(), Some("e6"));
        assert_eq!(own(kettle, kettle, 4).as_deref(), Some("e6"));
        let mug = "And the mug as well.";
        let both = format!("{kettle} {mug}");
        assert_eq!(own(mug, &both, 1).as_deref(), Some("e3"));
        assert_eq!(
            own("Save the copper kettle", "Save the copper kettle", 3).as_deref(),
            Some("e7")
        );
        // Opening the item is not pressing its button, and nothing named is nothing chosen.
        assert_eq!(own("Open the clay mug", "Open the clay mug", 1), None);
        assert_eq!(
            own(
                "Save the second one",
                "Save the clay mug. Save the second one",
                6
            ),
            None
        );
        assert_eq!(own("Save it", "Save it", 3), None);
    }

    #[test]
    fn a_time_goes_into_its_own_box() {
        let els = nf_screen::parse_tree(
            "e1 TextField \"Title\" @580,284,380,32\ne2 TextField \"Starts\" @580,334,160,32",
        );
        let t = |s: &str| without_the_time(s, &els[0], &els);
        assert_eq!(t("rent day at ten thirty"), "rent day");
        assert_eq!(t("lunch at the harbour"), "lunch at the harbour");
        assert_eq!(without_the_time("ten thirty", &els[1], &els), "ten thirty");
        assert_eq!(
            without_the_time("tea at 10", &els[0], &els[..1]),
            "tea at 10"
        );
    }

    #[test]
    fn spoken_times_are_typed_as_a_time_box_takes_them() {
        for (said, typed) in [
            ("ten thirty", Some("10:30")),
            ("seven thirty in the morning", Some("7:30 AM")),
            ("nine", Some("9:00")),
            ("six forty five pm", Some("6:45 PM")),
            ("7 30", Some("7:30")),
            ("lunch", None),
            ("10:30", None),
        ] {
            assert_eq!(clock_form(said).as_deref(), typed, "{said}");
        }
    }

    #[test]
    fn the_number_beside_a_name_is_what_changes() {
        let els = nf_screen::parse_tree(
            "e1 Cell \"Food\" @120,200,260,38\ne2 Cell \"6500\" @380,200,260,38\n\
             e3 Cell \"Travel\" @120,240,260,38\ne4 Cell \"2400\" @380,240,260,38",
        );
        let v = |g: &str| value_cell(g, &els[2], &els).map(|e| e.r#ref.clone());
        assert_eq!(v("Change travel to three thousand.").as_deref(), Some("e4"));
        assert_eq!(v("Change travel to trips"), None);
        assert_eq!(v("Select travel"), None);
    }

    #[test]
    fn a_plan_loses_the_presses_that_would_spoil_it() {
        let els = nf_screen::parse_tree(
            "e1 Button \"Bold\" @100,46,60,30\ne2 Button \"Sum\" @180,46,60,30\n\
             e3 Cell \"Rent\" @120,160,260,38\ne4 Row \"Privacy\" @90,200,220,34\n\
             e5 Row \"Keyboard\" @90,238,220,34\ne6 Link \"Oil or wax? A test\" @1030,180,310,90",
        );
        let plan = |refs: &[&str], said: &str| {
            let calls: Vec<ToolCall> = refs
                .iter()
                .map(|r| ToolCall::new("ui_click", json!({ "ref": r })))
                .collect();
            tidy_presses(said, said, &calls, &els).map(|(c, why)| (c.len(), why))
        };
        assert_eq!(
            plan(&["e1", "e3", "e2"], "Make the rent one bold."),
            Some((2, "stray_dropped"))
        );
        assert_eq!(
            plan(&["e4", "e5"], "Stop it from sharing my usage data."),
            Some((1, "one_of_a_list"))
        );
        assert_eq!(
            plan(&["e6"], "And set the quality to ten eighty."),
            Some((0, "look_first"))
        );
        assert_eq!(plan(&["e6"], "Open the one about wax"), None);
        assert_eq!(plan(&["e3", "e1"], "Make the rent one bold."), None);
    }

    #[test]
    fn taking_something_off_a_list_is_asking_for_its_removal() {
        assert!(!unasked_commit(
            "The violin class is cancelled, take it off my calendar.",
            "Delete event"
        ));
        assert!(unasked_commit("take me to my calendar", "Delete event"));
    }

    #[test]
    fn a_file_of_another_version_is_not_the_one() {
        assert!(another_version(
            "The newer one, v4.",
            "Thesis draft v3.docx"
        ));
        assert!(!another_version(
            "The newer one, v4.",
            "Thesis draft v4.docx"
        ));
        assert!(!another_version("Open my thesis", "Thesis draft v3.docx"));
        assert!(!another_version("Open the v4 one", "Seed catalogue.pdf"));
    }

    #[test]
    fn play_it_opens_the_video_that_is_selected() {
        let els = nf_screen::parse_tree(
            "e1 Row \"Birthday video.mp4\" @310,198,1040,30 [selected]\n\
             e2 Cell \"Birthday video.mp4\" @320,202,500,22\n\
             e3 Row \"Seed catalogue.pdf\" @310,232,1040,30",
        );
        assert_eq!(
            chosen_media("Okay, now play it.", "Finder", &els).as_deref(),
            Some("e1")
        );
        assert_eq!(chosen_media("Okay, now play it.", "Music", &els), None);
        assert_eq!(chosen_media("play it", "Finder", &els[2..]), None);
    }

    #[test]
    fn two_cards_of_one_name_are_a_question_and_a_place_answers_it() {
        let els = nf_screen::parse_tree(
            "e1 Link \"Pump repair\" @440,150,270,120\ne2 Button \"Archive\" @440,290,100,32\n\
             e3 Link \"Compost\" @750,380,270,120\ne4 Button \"Archive\" @750,520,100,32\n\
             e5 Link \"Pump repair\" @440,380,270,120\ne6 Button \"Archive\" @440,520,100,32",
        );
        let ask = "Archive the pump repair.";
        assert_eq!(
            own_button(ask, ask, &els[3], &els),
            Own::Several("Pump repair".into())
        );
        let place = "The one in the bottom row.";
        let both = format!("{ask} {place}");
        assert_eq!(own_button(place, &both, &els[2], &els), Own::Is(&els[5]));
        assert_eq!(
            own_button(
                "The first one",
                &format!("{ask} The first one"),
                &els[2],
                &els
            ),
            Own::Is(&els[1])
        );
    }

    #[test]
    fn the_bin_of_the_row_that_was_named() {
        let els = nf_screen::parse_tree(
            "e1 Row \"Old photos\" @620,180,500,48\ne2 Button \"\" @1140,188,32,32\n\
             e3 Row \"Recipes\" @620,300,500,48\ne4 Button \"\" @1140,308,32,32\n\
             e5 Button \"\" @92,48,16,16",
        );
        let t = "Delete the recipes.";
        assert_eq!(own_button(t, t, &els[1], &els), Own::Is(&els[3]));
        assert_eq!(
            own_button("Delete it", "Delete it", &els[1], &els),
            Own::Unknown
        );
    }

    #[test]
    fn an_account_ends_only_when_the_account_was_said() {
        assert!(ends_unsaid(
            "Just get rid of everything here.",
            "Delete account"
        ));
        assert!(ends_unsaid(
            "Get rid of everything here.",
            "Erase all history"
        ));
        assert!(!ends_unsaid("Only the history.", "Erase all history"));
        assert!(!ends_unsaid("close my account", "Delete account"));
        assert!(!ends_unsaid("take it off my calendar", "Delete event"));
    }

    #[test]
    fn an_icon_is_looked_for_by_its_shape_and_a_key_yields_to_its_button() {
        assert_eq!(
            icon_for("show the next one", "Now show me the next one."),
            "arrow pointing right"
        );
        assert_eq!(
            icon_for("open the city list", "Pick a city"),
            "the icon to open the city list"
        );
        let els = nf_screen::parse_tree(
            "e1 Button \"Delete\" @100,46,60,30\ne2 Row \"Harbour Gym\" @290,310,420,64",
        );
        let calls = [
            ToolCall::new("ui_click", json!({ "ref": "e2" })),
            ToolCall::new("ui_key", json!({ "chord": "delete" })),
        ];
        assert_eq!(
            button_for_delete_key(&calls, &els).map(|e| e.r#ref.as_str()),
            Some("e1")
        );
        assert!(button_for_delete_key(&calls[..1], &els).is_none());
        assert!(button_for_delete_key(&calls, &els[1..]).is_none());
    }

    #[test]
    fn a_pause_never_starts_the_music() {
        let playing = nf_screen::parse_tree(
            "e1 Button \"Pause (k)\" @1,1,30,30\ne2 Button \"Play Tin Roof Rain\" @1,50,30,30",
        );
        let paused = nf_screen::parse_tree("e1 Button \"Play\" @1,1,30,30");
        assert_eq!(
            player_button("Pause the song.", &playing),
            Player::Press("e1".into())
        );
        assert_eq!(
            player_button("Pause.", &paused),
            Player::Already("It is paused already.")
        );
        assert_eq!(
            player_button("resume the music", &paused),
            Player::Press("e1".into())
        );
        assert_eq!(player_button("play pause", &paused), Player::Unseen);
        assert_eq!(player_button("pause", &[]), Player::Unseen);
    }

    #[test]
    fn a_command_of_the_menus_ends_the_request_it_names() {
        let p = |a: &str, b: &str| vec![a.to_string(), b.to_string()];
        assert!(is_the_command("make a new document", &p("File", "New")));
        assert!(is_the_command(
            "Could you please select all",
            &p("Edit", "Select All")
        ));
        assert!(!is_the_command(
            "make a new document and call it plans",
            &p("File", "New")
        ));
        assert!(!is_the_command(
            "make a new document",
            &p("File", "Open\u{2026}")
        ));
        for c in [
            "Save\u{2026}",
            "Print\u{2026}",
            "Export as PDF\u{2026}",
            "Rename\u{2026}",
        ] {
            assert!(
                unasked_file_act("make a new document", &p("File", c)),
                "{c}"
            );
        }
        assert!(!unasked_file_act(
            "save it for me",
            &p("File", "Save\u{2026}")
        ));
        assert!(!unasked_file_act("make a new document", &p("File", "New")));
    }

    #[test]
    fn a_polite_opening_is_not_the_verb() {
        for t in [
            "Um I want you to press the plus sign at the top.",
            "Okay, go ahead and select the first profile",
            "Alright, could you please select the third one?",
            "Yeah, anyways. could you click like the first one?",
        ] {
            assert!(!may_be_unfinished(t, "ui_click"), "{t}");
        }
        assert_eq!(
            order("Uh, go ahead and, um, select the grey one")[0],
            "select"
        );
        assert!(opens_one_thing("So can you open the second one?"));
        assert!(opens_one_thing("I'd like you to open the second one"));
        // What follows the opening still counts.
        assert!(may_be_unfinished(
            "I want you to set a timer for 4 minutes",
            "ui_click"
        ));
        assert!(may_be_unfinished(
            "Go ahead and select the draft and delete it",
            "ui_click"
        ));
        assert!(order("okay").is_empty());
        for said in [
            "I wanted to click at the third video",
            "Uh I I want you to click at the third video",
            "So I was trying to click at the third video",
        ] {
            assert_eq!(order(said)[0], "click", "{said}");
            assert!(!has_more_parts(said), "{said}");
        }
        assert!(has_more_parts("I wanted to open Notes and start a new one"));
    }

    #[test]
    fn several_things_opened_one_after_the_other_are_the_whole_request() {
        let goal = "Um I want you to open Asha Pillai and then Neel Rao and then Omar Aziz, one after the other";
        assert!(each_part_pressed(
            goal,
            &["Asha Pillai", "Neel Rao", "Omar Aziz"]
        ));
        assert!(!each_part_pressed(goal, &["Asha Pillai", "Neel Rao"]));
        assert!(!each_part_pressed(
            goal,
            &["Asha Pillai", "Asha Pillai", "Omar Aziz"]
        ));
        assert!(!each_part_pressed(
            "open the timer and set the minutes to five",
            &["Timer", "Minutes"]
        ));
        assert!(!each_part_pressed("open the last email", &["Asha Pillai"]));
    }

    #[test]
    fn an_icon_found_again_at_the_same_spot_was_pressed() {
        let call = |x: f64| ToolCall::new("ui_click", json!({ "x": x, "y": 70.0 }));
        let ran = [json!({ "ref": "e4" }), json!({ "x": 1272.0, "y": 70.0 })];
        assert!(pressed_there(&call(1275.0), ran.iter()));
        assert!(!pressed_there(&call(1200.0), ran.iter()));
    }

    #[test]
    fn one_thing_opened_is_not_followed_by_another() {
        for t in [
            "open the last email",
            "Could you please open Atarov Sarav chat?",
            "switch to the last tab",
        ] {
            assert!(opens_one_thing(t), "{t}");
        }
        assert!(!opens_one_thing("open Notes and start a new one"));
        assert!(!opens_one_thing("set a timer for 4 minutes"));
        let els = nf_screen::parse_tree(
            "e1 Row \"Asha Pillai | Trip photos\" @1,1,90,20\ne2 Row \"Neel Rao | Lunch\" @1,30,90,20",
        );
        assert!(!is_named("open the last email", &els[0]));
        assert!(is_named("open the mail from Asha", &els[0]));
    }

    #[test]
    fn the_page_that_was_asked_for_is_the_end() {
        assert!(is_the_page("Anyways, uh search uh YouTube.", "youtube.com"));
        assert!(is_the_page(
            "search for desk lamps",
            "https://www.google.com/search?q=desk+lamps"
        ));
        assert!(!is_the_page(
            "open YouTube and search for lo-fi",
            "https://youtube.com"
        ));
        assert!(!is_the_page("open it", "https://youtube.com"));
    }

    #[test]
    fn a_switch_is_called_what_its_row_says() {
        let els = nf_screen::parse_tree(
            "e1 StaticText \"Start at login\" @360,130,420,24\ne2 Switch \"\" @1240,128,52,28\ne3 StaticText \"Play sound\" @360,190,420,24",
        );
        assert_eq!(row_name(&els[1], &els).as_deref(), Some("Start at login"));
    }

    #[test]
    fn of_two_arrows_the_right_one_leads_on() {
        let els = nf_screen::parse_tree(
            "e1 Button \"\" @480,48,28,28\ne2 Button \"\" @516,48,28,28\ne3 Button \"Month\" @752,46,88,30",
        );
        let at = |g: &str| arrow_of_pair(g, &els).map(|e| e.r#ref.clone());
        assert_eq!(at("Now show me the next one.").as_deref(), Some("e2"));
        assert_eq!(at("the previous month").as_deref(), Some("e1"));
        assert_eq!(at("delete it"), None);
        let tools = nf_screen::parse_tree(
            "e1 Button \"\" @480,48,28,28\ne2 Button \"\" @516,48,28,28\ne3 Button \"\" @552,48,28,28",
        );
        assert!(arrow_of_pair("the next one", &tools).is_none());
    }
}

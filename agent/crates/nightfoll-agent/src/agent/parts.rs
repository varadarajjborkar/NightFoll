//! One long sentence over a form ("set it for seven thirty, call it gym, and repeat it on
//! weekdays") is one request with many parts, all of them on the screen in front. It is not cut
//! into steps, a value that was said is still open until something holds it, and a button that
//! confirms is not pressed before the values are in. Read from the words and the screen, not
//! judged by the model. Off until it is measured (`NIGHTFOLL_PARTS=1`).

use super::finish::{is_field, order, words};
use super::*;
use nf_screen::Element;

/// The number of a word: 7, 20, 100.
fn number(w: &str) -> Option<u64> {
    const UNITS: &[&str] = &[
        "zero",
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
    const TENS: &[&str] = &[
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) {
        return w.parse().ok();
    }
    let at = |l: &[&str]| l.iter().position(|x| *x == w).map(|i| i as u64);
    at(UNITS)
        .or_else(|| at(TENS).map(|i| 20 + 10 * i))
        .or_else(|| (w == "half").then_some(30))
}

/// The numbers said as values. "One" is mostly a word for a thing ("this one") and "four seats"
/// is a value like any other.
fn numbers(said: &str) -> Vec<u64> {
    let w = words(said);
    let mut out: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < w.len() {
        let Some(mut n) = number(&w[i]) else {
            i += 1;
            continue;
        };
        let unit = |k: usize| {
            w.get(k).is_some_and(|x| {
                ["hour", "minute", "second", "copy", "person", "seat"]
                    .iter()
                    .any(|u| x.starts_with(u))
            })
        };
        if w[i] == "one" && !unit(i + 1) {
            i += 1;
            continue;
        }
        if (20..100).contains(&n) && n % 10 == 0 && !w[i].starts_with(|c: char| c.is_ascii_digit())
        {
            if let Some(u) = w
                .get(i + 1)
                .and_then(|x| number(x))
                .filter(|u| (1..10).contains(u))
            {
                n += u;
                i += 1;
            }
        }
        if let Some(m) = w.get(i + 1).and_then(|x| match x.as_str() {
            "hundred" => Some(100),
            "thousand" => Some(1000),
            _ => None,
        }) {
            n *= m;
            i += 1;
        }
        out.push(n);
        i += 1;
    }
    out
}

/// Whether some text holds the number: "07:30" holds 7 and 30, "555 0142" holds 5550142, and nine
/// in the evening is 21.
fn holds_number(n: u64, texts: &[String]) -> bool {
    texts.iter().any(|t| {
        let runs: Vec<&str> = t
            .split(|c: char| !c.is_ascii_digit())
            .filter(|r| !r.is_empty())
            .collect();
        runs.iter()
            .filter_map(|r| r.parse::<u64>().ok())
            .any(|r| r == n || n <= 12 && r == n + 12)
            || runs.concat().parse::<u64>() == Ok(n)
            || words(t).iter().any(|w| number(w) == Some(n))
    })
}

/// The name of a box: its own, or the text beside or above it.
pub(super) fn name_of_box(e: &Element, els: &[Element]) -> String {
    if !e.label.trim().is_empty() {
        return e.label.trim().to_string();
    }
    let Some((x, y, w, h)) = e.frame else {
        return String::new();
    };
    let in_row = |o: &Element| {
        o.frame
            .is_some_and(|(_, b, _, d)| (b + d / 2 - y - h / 2).abs() < h.max(d) / 2)
    };
    // "[ ] hr [ ] min": where nothing stands before the first box, the names come after them.
    let first = els
        .iter()
        .filter(|o| is_field(o) && in_row(o))
        .filter_map(|o| o.frame)
        .map(|f| f.0)
        .min()
        .unwrap_or(x);
    let named_before = els.iter().any(|o| {
        o.role == "StaticText"
            && !o.label.trim().is_empty()
            && in_row(o)
            && o.frame
                .is_some_and(|(a, _, c, _)| a + c <= first + 4 && first - a - c < 260)
    });
    els.iter()
        .filter(|o| o.role == "StaticText" && !o.label.trim().is_empty())
        .filter_map(|o| {
            let (a, b, c, d) = o.frame?;
            let row = in_row(o);
            let far = if row && a + c <= x + 4 && named_before {
                x - a - c
            } else if row && a >= x + w - 4 && !named_before {
                a - x - w + 8
            } else if b + d <= y + 4 && a.abs_diff(x) < 40 {
                y - b - d + 16
            } else {
                return None;
            };
            (far < 260).then(|| (far, o.label.trim().to_string()))
        })
        .min_by_key(|(far, _)| *far)
        .map(|(_, l)| l)
        .unwrap_or_default()
}

/// Whether an element is a part of the page: of a browser only what is inside its page can be a
/// form, never a menu or a box of its bars.
fn on_the_page<'a>(els: &'a [Element]) -> impl Fn(&Element) -> bool + 'a {
    let page = els
        .iter()
        .filter(|e| e.role == "WebArea")
        .filter_map(|e| e.frame)
        .max_by_key(|f| f.2 * f.3);
    move |e| {
        page.is_none_or(|(x, y, w, h)| {
            e.frame.is_some_and(|(a, b, c, d)| {
                let (cx, cy) = (a + c / 2, b + d / 2);
                cx >= x && cx <= x + w && cy >= y && cy <= y + h
            })
        })
    }
}

/// The name of a file, which can be edited where it stands: a box that only repeats what the row,
/// the cell or the icon it lies in is called.
fn is_a_name(e: &Element, els: &[Element]) -> bool {
    let own = if e.value.trim().is_empty() {
        e.label.trim()
    } else {
        e.value.trim()
    };
    let Some((x, y, w, h)) = e.frame.filter(|_| !own.is_empty()) else {
        return false;
    };
    els.iter().any(|o| {
        matches!(o.role.as_str(), "Group" | "Row" | "Cell" | "ListItem")
            && (o.label.trim() == own || o.lead() == own)
            && o.frame.is_some_and(|(a, b, c, d)| {
                x >= a && y >= b && x + w <= a + c && y + h <= b + d && d <= 3 * h
            })
    })
}

/// The boxes of a form. An address bar, a search or the page of a document is none, and neither
/// is the box a page is searched with, whatever it is called ("Query catalog"), or a file's name.
fn boxes(els: &[Element]) -> Vec<&Element> {
    let on_page = on_the_page(els);
    let search = nf_screen::page_search_box(els).map(|i| els[i].r#ref.as_str());
    els.iter()
        .filter(|e| on_page(e) && Some(e.r#ref.as_str()) != search)
        .filter(|e| is_field(e) && e.enabled && e.role != "TextArea" && e.role != "SearchField")
        .filter(|e| {
            let l = e.label.to_lowercase();
            !l.contains("search") && !l.contains("address and")
        })
        .filter(|e| !is_a_name(e, els))
        .collect()
}

/// A form is in front: a box, and something to choose or press beside it.
pub(super) fn is_a_form(els: &[Element]) -> bool {
    let on_page = on_the_page(els);
    let choices = els
        .iter()
        .filter(|e| on_page(e))
        .filter(|e| {
            matches!(
                e.role.to_lowercase().as_str(),
                "checkbox" | "radiobutton" | "popupbutton" | "switch"
            )
        })
        .count();
    let b = boxes(els).len();
    b >= 2 || b == 1 && choices >= 1
}

/// Words that say which box without being its name.
const PLAIN_WORDS: &[&str] = &["your", "the", "and", "for", "box", "field", "new", "number"];

fn key_words(name: &str) -> Vec<String> {
    words(name)
        .into_iter()
        .filter(|w| w.len() > 2 && !PLAIN_WORDS.contains(&w.as_str()))
        .collect()
}

/// Where the name of a box is said in the request: the place after it. `names` are those of all
/// boxes: "name" is enough for "Full name", but not where "First name" and "Last name" stand.
fn said_at(name: &str, names: &[String], said: &[String]) -> Option<usize> {
    let n = key_words(name);
    let key = n.last()?;
    let alone = names
        .iter()
        .filter(|o| o.as_str() != name)
        .all(|o| key_words(o).last() != Some(key));
    let hit = |i: usize| {
        let w = &said[i];
        (w == key || w.strip_suffix('s') == Some(key.as_str()))
            && (alone || n.len() == 1 || i > 0 && n.len() > 1 && said[i - 1] == n[n.len() - 2])
    };
    (0..said.len()).find(|i| hit(*i)).map(|i| i + 1)
}

/// What they said and nothing holds yet, in words for the model. `typed` is what was typed for this
/// request, `first` the screen before it.
pub(super) fn still_unsaid(
    said: &str,
    els: &[Element],
    first: &[Element],
    typed: &[String],
) -> Vec<String> {
    if !is_a_form(els) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut held: Vec<String> = typed.to_vec();
    held.extend(boxes(els).iter().map(|e| e.value.clone()));
    held.extend(els.iter().filter(|e| e.selected).map(|e| e.label.clone()));
    // A number that stands in a name on the screen ("Step 2", "tab 3") is that thing.
    held.extend(
        first
            .iter()
            .filter(|e| !is_field(e))
            .map(|e| e.label.clone()),
    );
    for n in numbers(said) {
        if !holds_number(n, &held) {
            out.push(format!("no box holds the {n} they said"));
        }
    }
    out.extend(unchosen(said, els));
    let w = words(said);
    let b = boxes(els);
    let names: Vec<String> = b.iter().map(|e| name_of_box(e, els)).collect();
    for e in &b {
        let name = name_of_box(e, els);
        let twins = b.iter().filter(|o| name_of_box(o, els) == name).count() > 1;
        // "Email, type ..." or "city Pune", and not "clear the city".
        let follows = said_at(&name, &names, &w)
            .and_then(|i| w.get(i))
            .is_some_and(|x| {
                !matches!(
                    x.as_str(),
                    "box" | "field" | "and" | "then" | "please" | "empty" | "blank" | "alone"
                )
            });
        let away = w.iter().any(|x| {
            matches!(
                x.as_str(),
                "clear" | "empty" | "blank" | "erase" | "without"
            )
        });
        if follows && !twins && !away && e.value.trim().is_empty() {
            out.push(format!("the box \"{name}\" is still empty"));
        }
    }
    out
}

/// Words that ask for a form to be taken as it stands, in place of the name of its button.
const TAKE_IT: &[&str] = &[
    "apply", "save", "create", "send", "submit", "done", "go", "start", "ok", "okay", "finish",
    "confirm", "set", "make", "timer", "alarm", "reminder", "remind", "update", "next", "continue",
    "schedule", "register",
];

/// Whether they want the button pressed that takes the form as it stands. "Put Harbor Print as
/// customer and 75 as amount" fills in two boxes and creates nothing; "I'll apply it myself" and
/// "don't join yet" say so.
pub(super) fn wants_it_taken(said: &str, label: &str) -> bool {
    let low = said.to_lowercase().replace('\u{2019}', "'");
    let not_now = [
        "myself",
        "don't",
        "do not",
        "not yet",
        " yet",
        "later",
        "wait ",
        "that's all",
        "nothing else",
    ];
    if not_now.iter().any(|n| low.contains(n)) {
        return false;
    }
    let w = words(said);
    words(label).iter().any(|l| l.len() > 1 && w.contains(l))
        || w.iter().any(|x| TAKE_IT.contains(&x.as_str()))
}

/// A choice of a row that was said by its name and is not taken yet.
fn unchosen(said: &str, els: &[Element]) -> Vec<String> {
    let w = words(said);
    let row: Vec<&Element> = els
        .iter()
        .filter(|e| e.role == "RadioButton" && e.enabled && !e.label.trim().is_empty())
        .collect();
    let named = |e: &Element| {
        let l = words(&e.label);
        l.iter().any(|x| x.len() > 3)
            && w.windows(l.len()).enumerate().any(|(i, x)| {
                x == l.as_slice()
                    && !i
                        .checked_sub(1)
                        .and_then(|p| w.get(p))
                        .is_some_and(|p| matches!(p.as_str(), "no" | "not" | "without"))
            })
    };
    let mut hits = row.iter().filter(|e| named(e));
    // Two of them said ("not today, daily"): which one is meant the model decides.
    match (hits.next(), hits.next()) {
        (Some(e), None) if !e.selected && !e.checked => {
            vec![format!("\"{}\" is not chosen", e.label.trim())]
        }
        _ => Vec::new(),
    }
}

/// "Last name Okafor, email chidi at example dot org": two boxes named with something after each are
/// filled in, not remarked on.
pub(super) fn fills_boxes(said: &str, els: &[Element]) -> bool {
    let w = words(said);
    let names: Vec<String> = boxes(els).iter().map(|e| name_of_box(e, els)).collect();
    let mut at: Vec<usize> = names
        .iter()
        .filter_map(|n| said_at(n, &names, &w))
        .collect();
    at.sort_unstable();
    at.dedup();
    at.len() >= 2
        && at.windows(2).all(|p| p[1] - p[0] >= 2)
        && at.last().is_some_and(|i| *i < w.len())
        && !said.trim_end().ends_with('?')
}

/// Two boxes of the same name under two headings: which of them the words mean. `value` is what is
/// typed into it.
pub(super) fn right_twin<'a>(
    said: &str,
    e: &Element,
    value: Option<&str>,
    els: &'a [Element],
) -> Option<&'a Element> {
    let name = name_of_box(e, els);
    if name.is_empty() {
        return None;
    }
    let twins: Vec<&Element> = els
        .iter()
        .filter(|o| o.role == e.role && o.enabled && name_of_box(o, els) == name)
        .collect();
    if twins.len() < 2 {
        return None;
    }
    let w = words(said);
    // The text above that starts at the same left edge names the group.
    let group = |o: &Element| -> Vec<String> {
        let Some((x, y, _, _)) = o.frame else {
            return Vec::new();
        };
        els.iter()
            .filter(|t| matches!(t.role.as_str(), "Heading" | "StaticText" | "Group"))
            .filter_map(|t| {
                let (a, b, _, d) = t.frame?;
                (b + d <= y && a.abs_diff(x) < 60 && name != t.label.trim())
                    .then(|| (y - b, words(&t.label)))
            })
            .min_by_key(|(far, _)| *far)
            .map(|(_, g)| g)
            .unwrap_or_default()
    };
    let groups: Vec<Vec<String>> = twins.iter().map(|o| group(o)).collect();
    // Only words that tell the groups apart ("home", "work", not "address").
    let own = |i: usize| -> Vec<usize> {
        w.iter()
            .enumerate()
            .filter(|(_, x)| {
                groups[i].contains(x)
                    && groups
                        .iter()
                        .enumerate()
                        .all(|(k, g)| k == i || !g.contains(x))
            })
            .map(|(p, _)| p)
            .collect()
    };
    let at = value
        .and_then(|v| {
            let v = words(v);
            let v = v.first()?;
            w.iter().position(|x| x == v)
        })
        .unwrap_or(w.len());
    let best = (0..twins.len())
        .filter_map(|i| {
            // The group named last before the value; one named only after it counts less.
            own(i)
                .into_iter()
                .map(|p| if p < at { at - p } else { 1000 + p - at })
                .min()
                .map(|far| (far, i))
        })
        .min()?;
    Some(twins[best.1])
}

/// Whether two looks show two pages: other boxes, under other names.
pub(super) fn another_page(before: &[Element], now: &[Element]) -> bool {
    let names = |els: &[Element]| -> std::collections::BTreeSet<String> {
        boxes(els).iter().map(|e| name_of_box(e, els)).collect()
    };
    let (a, b) = (names(before), names(now));
    !a.is_empty() && a != b && a.is_disjoint(&b)
}

/// A button that takes the form as it stands.
fn confirms(e: &Element) -> bool {
    e.role == "Button" && !e.label.trim().is_empty()
}

/// Whether the words may fill in a form at all, told without a look at the screen: a plain
/// request ("open Chrome and go to the news") costs nothing extra.
fn may_fill(text: &str) -> bool {
    const ELSEWHERE: &[&str] = &[
        "open", "launch", "close", "quit", "switch", "scroll", "play", "pause", "resume", "stop",
        "mute", "unmute", "search", "google", "minimize", "maximize", "show", "take", "bring",
        "move", "drag", "delete", "remove", "undo", "redo", "what", "what's", "who", "whose",
        "which", "how", "why", "when", "where", "is", "are", "was", "were", "do", "does", "did",
    ];
    // In a later part too these leave the form or pick from a list: "Give me a hand, open the third
    // result", "go ahead and play it".
    const LEAVES: &[&str] = &[
        "open", "launch", "search", "google", "play", "watch", "scroll", "switch",
    ];
    const NTH: &[&str] = &[
        "first", "second", "third", "fourth", "fifth", "last", "next", "top",
    ];
    const LISTED: &[&str] = &[
        "one", "result", "results", "link", "video", "song", "item", "row", "post", "email",
        "message", "tab", "article", "picture", "photo",
    ];
    let verb = |t: &str| {
        order(t)
            .into_iter()
            .find(|x| !matches!(x.as_str(), "may" | "might" | "should" | "must"))
    };
    let w = words(text);
    let later = text
        .split([',', ';', '.'])
        .flat_map(|c| {
            words(c)
                .split(|x| x == "and" || x == "then")
                .map(|p| p.join(" "))
                .collect::<Vec<_>>()
        })
        .any(|c| verb(&c).is_some_and(|v| LEAVES.contains(&v.as_str())));
    let picks = w
        .windows(2)
        .any(|p| NTH.contains(&p[0].as_str()) && LISTED.contains(&p[1].as_str()));
    w.len() >= 4
        && !text.trim_end().ends_with('?')
        && !later
        && !picks
        && verb(text).is_some_and(|f| !ELSEWHERE.contains(&f.as_str()))
}

/// "Note leave it at the door, no actually ring the bell": of a sentence over a form only the part
/// before the correction is taken back, and the name of its box stays. `None` when nothing is
/// corrected.
pub(super) fn corrected(said: &str, els: &[Element]) -> Option<String> {
    const TURNS: &[&[&str]] = &[
        &["no", "actually"],
        &["actually", "no"],
        &["no", "wait"],
        &["wait", "no"],
        &["no", "sorry"],
        &["sorry", "no"],
        &["no", "i", "mean"],
        &["sorry", "i", "mean"],
        &["or", "rather"],
    ];
    let raw: Vec<&str> = said.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|x| words(x).concat()).collect();
    let ends = |x: &str| x.ends_with([',', ';', '.', '?', '!']);
    // Between two clauses only: "say no actually" is what is to be written.
    let (at, len) = (1..low.len()).find_map(|i| {
        let t = TURNS
            .iter()
            .find(|t| low[i..].len() > t.len() && low[i..].iter().zip(**t).all(|(a, b)| a == b))?;
        ends(raw[i - 1]).then_some((i, t.len()))
    })?;
    let after = &raw[at + len..];
    let from = (0..at - 1)
        .rev()
        .find(|i| ends(raw[*i]) || matches!(low[*i].as_str(), "and" | "then"))
        .map_or(0, |i| i + 1);
    let names: Vec<String> = boxes(els).iter().map(|e| name_of_box(e, els)).collect();
    let named = |w: &[String]| names.iter().filter_map(|n| said_at(n, &names, w)).min();
    let next: Vec<String> = after
        .iter()
        .take_while(|x| !ends(x))
        .map(|x| words(x).concat())
        .collect();
    let verb = low[at + len].as_str();
    // "No wait, don't save" takes an act back and gives no other value.
    if matches!(
        verb,
        "don't"
            | "dont"
            | "do"
            | "not"
            | "never"
            | "leave"
            | "forget"
            | "cancel"
            | "stop"
            | "save"
            | "press"
            | "click"
            | "hit"
            | "send"
            | "submit"
            | "go"
            | "close"
    ) {
        return None;
    }
    // "No actually call it run" says for itself what it fills in.
    let whole = matches!(
        verb,
        "call" | "name" | "label" | "make" | "set" | "put" | "type" | "write" | "enter" | "change"
    ) || named(&next).is_some_and(|i| i <= 2);
    let keep = if whole {
        from
    } else {
        // The name of the box, and the "is" or "to" after it.
        let small = |i: usize| matches!(low[i].as_str(), "is" | "as" | "to" | "should" | "be");
        let mut k = from + named(&low[from..at])?;
        while k < at && small(k) {
            k += 1;
        }
        k
    };
    let mut out: Vec<&str> = raw[..keep].to_vec();
    out.extend(after);
    Some(out.join(" "))
}

/// "A fifteen minute timer called bread" over the timers: the thing itself, with a value nothing
/// holds, is asked for although no verb says so. `None` of it is a remark about one ("that was a
/// fifteen minute call").
pub(super) fn names_the_thing(said: &str, els: &[Element]) -> bool {
    const TELLS: &[&str] = &[
        "is", "was", "were", "are", "be", "been", "had", "has", "have", "would", "will", "took",
        "takes", "take", "sounds", "sound", "seems", "feels", "left", "ago", "ends", "ended",
        "starts", "started", "went", "goes", "should", "i", "we", "they", "he", "she", "it's",
        "that's", "ran", "rang",
    ];
    let w = words(said);
    let hums = [
        "uh", "um", "okay", "ok", "so", "and", "then", "please", "now", "just",
    ];
    let first = w.iter().find(|x| !hums.contains(&x.as_str()));
    let starts = first.is_some_and(|f| {
        matches!(f.as_str(), "a" | "an" | "another" | "new" | "one") || number(f).is_some()
    });
    let on_screen = |x: &String| {
        x.len() > 3
            && number(x).is_none()
            && els.iter().filter(|e| !is_field(e)).any(|e| {
                words(&e.label)
                    .iter()
                    .any(|l| l == x || l.strip_suffix('s') == Some(x.as_str()))
            })
    };
    starts
        && is_a_form(els)
        && !said.trim_end().ends_with('?')
        && !w.iter().any(|x| TELLS.contains(&x.as_str()))
        && !numbers(said).is_empty()
        && w.iter().any(on_screen)
}

/// A control whose whole name was said ("tick keep a copy" for "Keep a copy").
pub(super) fn said_whole(said: &str, e: &Element) -> bool {
    let (w, l) = (words(said), words(&e.label));
    l.iter().any(|x| x.len() > 3) && w.windows(l.len()).any(|x| x == l.as_slice())
}

/// A button or a box to tick that the words speak of and that is not pressed or ticked yet.
fn waits_for_a_press(said: &str, e: &Element) -> bool {
    let w = words(said);
    match e.role.as_str() {
        "Button" => {
            confirms(e)
                && wants_it_taken(said, &e.label)
                && words(&e.label).iter().any(|l| l.len() > 1 && w.contains(l))
        }
        "CheckBox" | "Checkbox" | "Switch" | "RadioButton" => {
            said_whole(said, e)
                && !e.checked
                && !e.selected
                && !matches!(e.value.trim().to_lowercase().as_str(), "1" | "on" | "true")
        }
        _ => false,
    }
}

/// Whether something of the sentence is still to be done over the form in front (`els`; `first`
/// is the screen before the request, `typed` and `pressed` what ran): a value said that no box
/// holds, a choice or a box to tick named in full and not taken, a button they asked for that was
/// not pressed. `false` when no form is in front. It says yes too often rather than too seldom:
/// a yes costs one look, a wrong no leaves part of the sentence undone.
pub(super) fn owed_now(
    said: &str,
    els: &[Element],
    first: &[Element],
    typed: &[String],
    pressed: &[&str],
) -> bool {
    if !is_a_form(els) {
        return false;
    }
    let was_pressed = |e: &Element| pressed.iter().any(|p| p.trim() == e.label.trim());
    !still_unsaid(said, els, first, typed).is_empty()
        || els
            .iter()
            .any(|e| e.enabled && waits_for_a_press(said, e) && !was_pressed(e))
}

impl Agent {
    /// Read a long sentence over a form as one request with many parts.
    pub fn set_parts(&mut self, on: bool) {
        self.parts = on;
    }

    /// The steps of the request all lie on the form in front, so it stays whole.
    pub(super) async fn is_about_one_form(&self, text: &str, steps: &[String]) -> bool {
        if !self.parts || !self.finish_requests {
            return false;
        }
        let leaves = steps.iter().any(|s| {
            let w = words(s);
            matches!(
                w.first().map(String::as_str),
                Some("open" | "launch" | "go" | "switch" | "search" | "close" | "quit" | "play")
            )
        });
        if leaves {
            return false;
        }
        let els = self.form_in_front(text).await;
        is_a_form(&els)
    }

    /// The words fill in the form in front ("Email is lena at example dot com"): then they are no
    /// remark, no app is spoken of and nothing was taken back. The form, when they do.
    pub(super) async fn fills_the_form(&self, text: &str) -> Option<Vec<Element>> {
        if !self.parts || !self.finish_requests || !may_fill(text) {
            return None;
        }
        let els = self.form_in_front(text).await;
        (is_a_form(&els) && fills_boxes(text, &els)).then_some(els)
    }

    /// The model restated "Ten minutes, and start it" as "Start it". Over a form a number that was
    /// said is a value, so the words stay as they were.
    pub(super) async fn restating_loses(&self, said: &str, plain: &str) -> bool {
        let kept = numbers(plain);
        self.parts
            && numbers(said).iter().any(|n| !kept.contains(n))
            && is_a_form(&self.form_in_front(said).await)
    }

    /// The screen in front, read once for a sentence: the questions about it follow each other
    /// before anything runs. Made before the request has its report; `adopt_form_read` makes it
    /// the request's own read, so that it costs nothing when the request reads the screen anyway.
    async fn form_in_front(&self, text: &str) -> Vec<Element> {
        if let Some(els) = self.form_held() {
            return els;
        }
        let mut rep = RequestReport::new(Trace::new().id().to_string(), text.to_string());
        // As old as the gate takes it and no older: what the request before this one saw may be
        // another page, and would be handed on as this one's.
        let els = self
            .px_elements(&CancelToken::default(), &mut rep, self.gate_reuse())
            .await
            .unwrap_or_default();
        self.hold_form(&els, &rep.trace_id);
        els
    }

    /// The form read for this sentence, while the screen has not changed since.
    fn form_held(&self) -> Option<Vec<Element>> {
        let epoch = self.px.epoch();
        let seen = self.form_seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.as_ref()
            .filter(|(at, of, _, _)| *of == epoch && at.elapsed() < Duration::from_millis(1500))
            .map(|(_, _, els, _)| els.clone())
    }

    fn hold_form(&self, els: &[Element], trace: &str) {
        *self.form_seen.lock().unwrap_or_else(|e| e.into_inner()) = Some((
            Instant::now(),
            self.px.epoch(),
            els.to_vec(),
            trace.to_string(),
        ));
    }

    /// The request got its report: the form read before it is its own read of the screen.
    pub(super) fn adopt_form_read(&self, trace: &str) {
        let seen = self.form_seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, _, from)) = seen.as_ref() {
            self.hand_on_read(from, trace);
        }
    }

    /// The press asked for now is another control than the one pressed last, although it stands
    /// under the same number: "Next" of one page and "Finish" of the page after it.
    pub(super) fn is_another_button(&self, c: &ToolCall, rep: &RequestReport) -> bool {
        let Some(was) = rep.calls.last().and_then(|l| l.on.as_deref()) else {
            return false;
        };
        self.parts
            && c.name == "ui_click"
            && Self::guard_target(c, &self.px.last_elements())
                .is_some_and(|e| !e.label.trim().is_empty() && e.label.trim() != was.trim())
    }

    /// "Make it Misc and hit rename" over a form: the button is the second act, and pressing the
    /// first name that is on the screen would leave out the first one.
    pub(super) async fn many_parts_of_a_form(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        let w = words(text);
        if !(self.parts
            && self.finish_requests
            && may_fill(text)
            && (text.contains(',') || w.iter().any(|x| x == "and" || x == "then")))
        {
            return false;
        }
        // Read under the request's own trace: the gate below reads the screen anyway.
        let els = match self.form_held() {
            Some(els) => els,
            None => {
                let els = self
                    .px_elements_req(cancel, rep, self.gate_reuse())
                    .await
                    .unwrap_or_default();
                self.hold_form(&els, &rep.trace_id);
                els
            }
        };
        is_a_form(&els)
    }

    /// The button that takes a form as it stands, pressed for words that only fill it in.
    pub(super) fn is_unasked_taking(&self, said: &str, e: &Element, els: &[Element]) -> bool {
        self.parts && confirms(e) && is_a_form(els) && !wants_it_taken(said, &e.label)
    }

    /// What they said and no box holds yet, empty while this is off.
    pub(super) fn owed(
        &self,
        said: &str,
        els: &[Element],
        first: &[Element],
        rep: &RequestReport,
    ) -> Vec<String> {
        if !self.parts {
            return Vec::new();
        }
        let typed: Vec<String> = rep
            .calls
            .iter()
            .filter(|c| c.tool == "ui_type" && c.ok == Some(true))
            .filter_map(|c| c.args.get("text")?.as_str().map(str::to_string))
            .collect();
        still_unsaid(said, els, first, &typed)
    }

    /// Whether something of the sentence is still to be done, for whoever wants to skip the look
    /// after an act (see `owed_now`). Always `false` while the switch is off.
    pub(super) fn something_owed(
        &self,
        said: &str,
        els: &[Element],
        first: &[Element],
        rep: &RequestReport,
    ) -> bool {
        if !self.parts {
            return false;
        }
        let typed: Vec<String> = rep
            .calls
            .iter()
            .filter(|c| c.tool == "ui_type" && c.ok == Some(true))
            .filter_map(|c| c.args.get("text")?.as_str().map(str::to_string))
            .collect();
        let pressed: Vec<&str> = rep
            .calls
            .iter()
            .filter(|c| c.tool == "ui_click" && c.ok == Some(true))
            .filter_map(|c| c.on.as_deref())
            .collect();
        owed_now(said, els, first, &typed, &pressed)
    }

    /// A press that confirms, planned before the values are in: it waits, and the look after the
    /// (empty) plan fills the boxes first. The twin of a box is put right on the way.
    pub(super) async fn values_first(
        &self,
        calls: &mut Vec<ToolCall>,
        said: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        let waits = |r: &String| r == "look_before_typing" || r == "look_after_opening";
        if !self.parts || !self.finish_requests || calls.is_empty() || rep.rules.iter().any(waits) {
            return;
        }
        let els = self
            .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
            .await
            .unwrap_or_default();
        if !is_a_form(&els) {
            return;
        }
        for c in calls.iter_mut() {
            let value = c
                .arguments
                .get("text")
                .and_then(Value::as_str)
                .map(str::to_string);
            let twin = Self::guard_target(c, &els)
                .filter(|e| is_field(e))
                .and_then(|e| right_twin(said, e, value.as_deref(), &els).map(|t| (e, t)))
                .filter(|(e, t)| e.r#ref != t.r#ref)
                .map(|(_, t)| t.r#ref.clone());
            if let Some(r) = twin {
                rep.rules.push("parts.twin".into());
                c.arguments["ref"] = json!(r);
            }
        }
        let typed: Vec<String> = calls
            .iter()
            .filter(|c| c.name == "ui_type")
            .filter_map(|c| c.arguments.get("text")?.as_str().map(str::to_string))
            .collect();
        // Filling in was asked for and nothing more: the button is not part of it.
        let before = calls.len();
        let boxes_too = !typed.is_empty();
        calls.retain(|c| {
            !(boxes_too
                && c.name == "ui_click"
                && Self::guard_target(c, &els)
                    .is_some_and(|e| self.is_unasked_taking(said, e, &els)))
        });
        if calls.len() < before {
            rep.rules.push("parts.not_asked_to".into());
        }
        let early = calls.iter().position(|c| {
            c.name == "ui_click" && Self::guard_target(c, &els).is_some_and(confirms)
        });
        if let Some(i) = early {
            if !still_unsaid(said, &els, &els, &typed).is_empty() {
                rep.rules.push("parts.values_first".into());
                *self.held.lock().unwrap_or_else(|e| e.into_inner()) = calls.split_off(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(r: &str, role: &str, label: &str, value: &str, f: (i64, i64, i64, i64)) -> Element {
        nf_screen::parse_tree(&format!(
            "{r} {role} \"{label}\"{} @{},{},{},{}",
            if value.is_empty() {
                String::new()
            } else {
                format!(" =\"{value}\"")
            },
            f.0,
            f.1,
            f.2,
            f.3
        ))
        .remove(0)
    }

    fn clock(m: &str) -> Vec<Element> {
        vec![
            el("e1", "TextField", "", "", (480, 200, 90, 44)),
            el("e2", "StaticText", "hr", "", (575, 212, 40, 20)),
            el("e3", "TextField", "", m, (620, 200, 90, 44)),
            el("e4", "StaticText", "min", "", (715, 212, 40, 20)),
            el("e5", "TextField", "Name", "", (480, 270, 370, 30)),
            el("e6", "Button", "Start", "", (560, 320, 100, 36)),
        ]
    }

    #[test]
    fn numbers_are_read_as_they_are_said() {
        for (t, want) in [
            ("forty five seconds please, start", vec![45]),
            ("set it for seven thirty", vec![7, 30]),
            ("one hour twenty minutes", vec![1, 20]),
            ("this one and the other one", vec![]),
            ("twelve hundred", vec![1200]),
            ("phone is 5550142", vec![5_550_142]),
            ("half an hour", vec![30]),
            ("add lunch", vec![]),
        ] {
            assert_eq!(numbers(t), want, "{t}");
        }
        for (n, t) in [
            (7, "07:30"),
            (9, "21:00"),
            (5_550_142, "555 0142"),
            (2, "two"),
        ] {
            assert!(holds_number(n, &[t.to_string()]), "{n} {t}");
        }
        assert!(!holds_number(4, &["45".into()]));
    }

    #[test]
    fn a_value_is_open_until_a_box_holds_it() {
        let open = |t: &str, m: &str, typed: &[&str]| {
            let typed: Vec<String> = typed.iter().map(|x| (*x).to_string()).collect();
            still_unsaid(t, &clock(m), &clock(""), &typed)
        };
        assert_eq!(open("ten minutes and start it", "", &[]).len(), 1);
        assert!(open("ten minutes and start it", "10", &[]).is_empty());
        assert!(open("ten minutes and start it", "", &["10"]).is_empty());
        assert_eq!(
            open("ten minutes, name it eggs", "10", &["10"]),
            ["the box \"Name\" is still empty"]
        );
        // Nothing is owed for a box that is only spoken of.
        assert!(open("clear the name", "10", &[]).is_empty());
        assert!(open("start it", "", &[]).is_empty());
        assert!(fills_boxes("name eggs, min ten", &clock("")));
        let two = |a: &str, b: &str| {
            vec![
                el("e1", "TextField", a, "", (500, 160, 380, 32)),
                el("e2", "TextField", b, "", (500, 208, 380, 32)),
            ]
        };
        // One "name" is the full name; of two, the word before it has to be said.
        assert!(fills_boxes(
            "name Omar Sheikh and city Bhopal",
            &two("Full name", "City")
        ));
        assert!(fills_boxes(
            "last name Okafor, email chidi",
            &two("Last name", "Email")
        ));
        assert!(!fills_boxes(
            "my name is Okafor, okay",
            &two("Last name", "First name")
        ));
        assert!(!fills_boxes("what a name", &clock("")));
        assert!(!fills_boxes(
            "is the name eggs and the min ten?",
            &clock("")
        ));
    }

    #[test]
    fn a_form_is_taken_only_when_they_want_it() {
        for (t, label, want) in [
            (
                "put harbor print as customer and 75 as amount",
                "Create",
                false,
            ),
            (
                "soft, two minutes, and beep when it's ready",
                "Apply",
                false,
            ),
            ("change minutes to 6, I'll apply it myself", "Apply", false),
            (
                "name Omar and city Bhopal, but don\u{2019}t join yet",
                "Join",
                false,
            ),
            ("full name Arjun, then join", "Join", true),
            ("set it for seven thirty, call it gym", "Save", true),
            ("a fifteen minute timer called bread", "Start", true),
            ("reader Mina, request the card", "Request card", true),
        ] {
            assert_eq!(wants_it_taken(t, label), want, "{t}");
        }
    }

    #[test]
    fn a_choice_said_by_its_name_is_open_until_it_is_taken() {
        let mut row = vec![
            el("e1", "TextField", "Time", "7:30", (500, 160, 380, 32)),
            el("e2", "RadioButton", "Once", "", (500, 256, 120, 28)),
            el("e3", "RadioButton", "Weekdays", "", (630, 256, 120, 28)),
        ];
        let said = "set it for 7:30 and repeat it on weekdays";
        assert_eq!(unchosen(said, &row), ["\"Weekdays\" is not chosen"]);
        assert!(unchosen("not weekdays", &row).is_empty());
        assert!(unchosen("weekdays or once", &row).is_empty());
        row[2].selected = true;
        assert!(unchosen(said, &row).is_empty());
    }

    #[test]
    fn a_box_is_named_by_the_text_beside_it() {
        let c = clock("");
        assert_eq!(name_of_box(&c[0], &c), "hr");
        assert_eq!(name_of_box(&c[2], &c), "min");
        assert_eq!(name_of_box(&c[4], &c), "Name");
    }

    #[test]
    fn of_two_boxes_the_heading_tells() {
        let t = vec![
            el("e1", "Heading", "Home address", "", (200, 120, 300, 26)),
            el("e2", "TextField", "Street", "", (200, 160, 300, 32)),
            el("e3", "Heading", "Work address", "", (760, 120, 300, 26)),
            el("e4", "TextField", "Street", "", (760, 160, 300, 32)),
        ];
        let pick =
            |s: &str, v: &str, i: usize| right_twin(s, &t[i], Some(v), &t).map(|e| e.r#ref.clone());
        let r = |s: &str| Some(s.to_string());
        assert_eq!(
            pick("for work put quay road in the street", "Quay Road", 1),
            r("e4")
        );
        assert_eq!(pick("home street is elm lane", "Elm Lane", 3), r("e2"));
        let both = "home street elm lane, work street quay road";
        assert_eq!(pick(both, "Elm Lane", 3), r("e2"));
        assert_eq!(pick(both, "Quay Road", 1), r("e4"));
        assert_eq!(pick("the street is elm lane", "Elm Lane", 1), None);
    }

    fn basket() -> Vec<Element> {
        vec![
            el("e1", "TextField", "Name", "", (500, 160, 380, 32)),
            el("e2", "TextField", "Note", "", (500, 208, 380, 32)),
            el("e3", "CheckBox", "Wrap as a gift", "0", (500, 256, 380, 28)),
            el("e4", "Button", "Order", "", (500, 300, 140, 34)),
        ]
    }

    #[test]
    fn a_correction_takes_back_only_its_own_part() {
        let b = basket();
        for (t, want) in [
            (
                "Name Ines, note leave it at the door, no actually ring the bell.",
                Some("Name Ines, note ring the bell."),
            ),
            (
                "Name is Ines, no wait, Irene, and note fragile",
                Some("Name is Irene, and note fragile"),
            ),
            (
                "name Ines, note fragile, sorry, I mean, note heavy",
                Some("name Ines, note heavy"),
            ),
            (
                "note fragile, no actually make the note heavy, and order",
                Some("make the note heavy, and order"),
            ),
            ("name Ines, note fragile, no wait, don't order", None),
            ("name Ines, note say no actually", None),
            ("name Ines, note fragile", None),
        ] {
            assert_eq!(corrected(t, &b).as_deref(), want, "{t}");
        }
    }

    #[test]
    fn a_page_with_a_search_box_is_no_form() {
        let page = nf_screen::parse_tree(concat!(
            "e1 Window \"Quarry\" @0,25,1440,875\n",
            "e2 PopUpButton \"View site information\" @186,96,24,18\n",
            "e3 TextField \"Address and search bar\" =\"quarry.tools\" @218,60,1001,24\n",
            "e4 WebArea \"Quarry\" @0,115,1440,785\n",
            "e5 TextField \"Query catalog\" =\"rain\" @440,128,520,36\n",
            "e6 Button \"Search\" @964,128,70,36\n",
            "e7 Link \"rain - part 1\" @220,200,360,240\n",
        ));
        assert!(!is_a_form(&page), "{:?}", boxes(&page));
        let mut form = page.clone();
        form.extend(nf_screen::parse_tree(concat!(
            "e8 TextField \"Name\" @220,500,360,30\n",
            "e9 CheckBox \"Keep me posted\" @220,540,360,30\n",
        )));
        assert!(is_a_form(&form), "a form on a page that can be searched");
    }

    #[test]
    fn a_window_of_files_is_no_form() {
        // Finder in columns with its tab bar, as the test Mac shows it: each name can be edited.
        let files = nf_screen::parse_tree(concat!(
            "e1 Window \"Applications\" @260,120,920,436\n",
            "e2 RadioButton \"Applications\" @400,150,700,24\n",
            "e3 PopUpButton \"Group\" @700,126,30,20\n",
            "e4 Browser \"column view\" @259,175,922,380\n",
            "e5 Group \"App Store\" @419,177,190,23\n",
            "e6 Image \"\" @419,180,16,16\n",
            "e7 TextField \"\" =\"App Store\" @439,179,67,18\n",
            "e8 Group \"Automator\" @419,221,190,23\n",
            "e9 TextField \"\" =\"Automator\" @439,223,70,18\n",
            "e10 Row \"Books\" @419,243,190,23\n",
            "e11 TextField \"Books\" @439,245,44,18\n",
        ));
        assert!(!is_a_form(&files), "{:?}", boxes(&files));
        let said = "go to the applications folder";
        assert!(still_unsaid(said, &files, &files, &[]).is_empty());
        // A box in a group with a name of its own stays a box, also when it holds a word.
        let form = nf_screen::parse_tree(concat!(
            "e1 Group \"Address\" @200,100,500,200\n",
            "e2 TextField \"Street\" =\"Elm\" @220,120,300,30\n",
            "e3 TextField \"City\" @220,170,300,30\n",
        ));
        assert!(is_a_form(&form));
    }

    #[test]
    fn what_opens_or_picks_from_a_list_fills_no_form() {
        for t in [
            "Go ahead and open the first result.",
            "You may select the first one now.",
            "I'd say search for lofi beats.",
            "Yeah, I want you to open the third result.",
            "Give me a hand, open the third result.",
            "Surprise surprise, open the first result.",
            "okay so, play the second video please",
        ] {
            assert!(!may_fill(t), "{t}");
        }
        for t in [
            "Set it for seven thirty, call it gym, and repeat it on weekdays",
            "okay, make it Misc and hit rename",
            "Name is Ines, no wait, Irene, and note fragile",
            "I want you to put Harbor Print as customer and 75 as amount",
            "Ten minutes, and start it.",
        ] {
            assert!(may_fill(t), "{t}");
        }
    }

    #[test]
    fn a_plain_request_is_not_held_against_the_form() {
        for t in [
            "open Chrome and go to the news",
            "could you please scroll down a little",
            "what is the name of this thing",
            "search for two seats on Friday",
            "next one please",
            "is the name filled in, and the city?",
        ] {
            assert!(!may_fill(t), "{t}");
        }
        for t in [
            "email is lena at example dot com",
            "uh, fill in Leela Thomas, city Pune",
            "could you put Kochi in the city",
        ] {
            assert!(may_fill(t), "{t}");
        }
    }

    #[test]
    fn a_thing_with_its_value_is_asked_for() {
        let mut c = clock("");
        c.push(el("e9", "Tab", "Timers", "", (300, 100, 80, 24)));
        for t in [
            "A fifteen minute timer called bread.",
            "okay, twenty minute timer",
            "another timer, five minutes",
        ] {
            assert!(names_the_thing(t, &c), "{t}");
        }
        for t in [
            "that was a fifteen minute timer",
            "a fifteen minute timer is too long",
            "a fifteen minute walk",
            "a timer",
            "a fifteen minute timer?",
        ] {
            assert!(!names_the_thing(t, &c), "{t}");
        }
        assert!(!names_the_thing("a fifteen minute timer", &c[6..]));
    }

    #[test]
    fn something_of_the_sentence_is_owed() {
        let said = "Name Ines, note fragile, wrap as a gift and order";
        let b = basket();
        let filled = |name: &str, note: &str, gift: &str| {
            vec![
                el("e1", "TextField", "Name", name, (500, 160, 380, 32)),
                el("e2", "TextField", "Note", note, (500, 208, 380, 32)),
                el(
                    "e3",
                    "CheckBox",
                    "Wrap as a gift",
                    gift,
                    (500, 256, 380, 28),
                ),
                el("e4", "Button", "Order", "", (500, 300, 140, 34)),
            ]
        };
        let typed = |t: &[&str]| t.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        // Nothing done yet, then step by step.
        assert!(owed_now(said, &b, &b, &[], &[]));
        let n = filled("Ines", "", "0");
        assert!(owed_now(said, &n, &b, &typed(&["Ines"]), &[]), "the note");
        let nn = filled("Ines", "fragile", "0");
        let t = typed(&["Ines", "fragile"]);
        assert!(owed_now(said, &nn, &b, &t, &[]), "the gift");
        let all = filled("Ines", "fragile", "1");
        assert!(owed_now(said, &all, &b, &t, &["Wrap as a gift"]), "order");
        assert!(!owed_now(said, &all, &b, &t, &["Wrap as a gift", "Order"]));
        // "but don't order yet": the button is not owed.
        let later = "Name Ines, note fragile, but don't order yet";
        assert!(!owed_now(later, &nn, &b, &t, &[]));
        // No form in front: nothing is ever owed here.
        let chat = vec![
            el("e1", "TextField", "Message", "", (500, 600, 380, 32)),
            el("e2", "Button", "Send", "", (900, 600, 80, 32)),
        ];
        assert!(!owed_now("hello and send it", &chat, &chat, &[], &[]));
        // A choice named in full and not taken.
        let mut days = filled("Ines", "fragile", "1");
        days.push(el("e5", "RadioButton", "Weekdays", "", (500, 340, 120, 28)));
        let said = "Name Ines, note fragile, wrap as a gift, weekdays";
        assert!(owed_now(said, &days, &b, &t, &["Wrap as a gift"]));
        days[4].selected = true;
        assert!(!owed_now(said, &days, &b, &t, &["Wrap as a gift"]));
    }

    #[test]
    fn what_was_named_and_not_pressed_waits() {
        let b = basket();
        let w = |t: &str, i: usize| waits_for_a_press(t, &b[i]);
        assert!(w("name Ines and order", 3));
        assert!(!w("name Ines, but don't order yet", 3));
        assert!(!w("name Ines", 3));
        assert!(w("name Ines, wrap as a gift", 2));
        assert!(!w("name Ines", 2));
        let done = el("e3", "CheckBox", "Wrap as a gift", "1", (500, 256, 380, 28));
        assert!(!waits_for_a_press("wrap as a gift", &done));
    }

    #[test]
    fn another_page_has_other_boxes() {
        let page = |l: &str| {
            vec![
                el("e1", "TextField", l, "", (500, 160, 380, 32)),
                el("e2", "Button", "Next", "", (650, 400, 140, 34)),
            ]
        };
        assert!(another_page(&page("Your name"), &page("Village")));
        assert!(!another_page(&page("Village"), &page("Village")));
    }
}

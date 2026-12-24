//! The ambiguity gate: two things on the screen with the same name are a question, never a pick.
//!
//! `match_target` treats a Row and its inner Button with the same label as one thing, so two
//! contacts, chats or files that carry the same name collapse into one click. This module finds
//! the other elements that bear the same lead as the chosen one and sit in a different place; the
//! agent then asks which one, by voice, with a numbered list. Single-word buttons (Like, Reply,
//! Save) repeat on every post and are not gated.

use crate::tree::Element;

/// One choice to read out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Ref to click.
    pub r#ref: String,
    /// What to say: the name and, when it differs, the first words of the preview.
    pub spoken: String,
    /// The full label.
    pub label: String,
}

fn key(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn centre(f: (i64, i64, i64, i64)) -> (i64, i64) {
    (f.0 + f.2 / 2, f.1 + f.3 / 2)
}

fn inside(f: (i64, i64, i64, i64), p: (i64, i64)) -> bool {
    p.0 >= f.0 && p.0 <= f.0 + f.2 && p.1 >= f.1 && p.1 <= f.1 + f.3
}

/// Whether two frames are one thing (one holds the other's centre) or unknown.
fn same_place(a: &Element, b: &Element) -> bool {
    match (a.frame, b.frame) {
        (Some(x), Some(y)) => inside(x, centre(y)) || inside(y, centre(x)),
        _ => true,
    }
}

const REPEATED_CONTROLS: &[&str] = &["Button", "MenuItem", "MenuButton", "PopUpButton", "Link"];

fn preview(e: &Element) -> String {
    let parts: Vec<&str> = e.label.split(" | ").map(str::trim).collect();
    match parts.get(1) {
        Some(p) if !p.is_empty() => p.split_whitespace().take(4).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
}

/// Choices that would be read out the same are told apart by where they are, by their order
/// among themselves: top to bottom, or left to right when they share a row.
fn tell_apart(choices: &mut [Choice], els: &[Element]) {
    let said: Vec<String> = choices.iter().map(|c| c.spoken.clone()).collect();
    for i in 0..said.len() {
        let same: Vec<(usize, (i64, i64, i64, i64))> = (0..said.len())
            .filter(|j| said[*j] == said[i])
            .filter_map(|j| {
                let e = els.iter().find(|e| e.r#ref == choices[j].r#ref)?;
                e.frame.map(|f| (j, f))
            })
            .collect();
        if same.len() < 2 {
            continue;
        }
        let Some(&(_, me)) = same.iter().find(|(j, _)| *j == i) else {
            continue;
        };
        let row = same
            .iter()
            .all(|(_, f)| (f.1 - me.1).abs() <= me.3.max(1) / 2);
        let key = |f: &(i64, i64, i64, i64)| if row { (f.0, f.1) } else { (f.1, f.0) };
        let n = same.iter().filter(|(_, f)| key(f) < key(&me)).count();
        let end = if row { "from the left" } else { "from the top" };
        let place = ["first", "second", "third", "fourth"][n.min(3)];
        choices[i].spoken = format!("{}, {place} {end}", said[i]);
    }
}

/// Every element that bears the same name as `chosen` (the chosen one first), in reading order,
/// when there are at least two in different places. Empty when the name is unique or generic.
pub fn same_name(els: &[Element], chosen_ref: &str) -> Vec<Choice> {
    let Some(c) = els.iter().find(|e| e.r#ref == chosen_ref) else {
        return Vec::new();
    };
    let name = key(c.lead());
    let words = name.split_whitespace().count();
    if name.chars().count() < 2 || (words < 2 && REPEATED_CONTROLS.contains(&c.role.as_str())) {
        return Vec::new();
    }
    let mut group: Vec<&Element> = vec![c];
    for e in els {
        if e.r#ref != c.r#ref
            && e.role == c.role
            && e.is_actionable()
            && key(e.lead()) == name
            && !same_place(c, e)
            && group.iter().all(|g| !same_place(g, e))
        {
            group.push(e);
        }
    }
    if group.len() < 2 {
        return Vec::new();
    }
    group.sort_by_key(|e| e.frame.map_or((i64::MAX, i64::MAX), |f| (f.1, f.0)));
    let mut out: Vec<Choice> = group
        .iter()
        .map(|e| {
            let pv = preview(e);
            Choice {
                r#ref: e.r#ref.clone(),
                spoken: if pv.is_empty() {
                    e.lead().to_string()
                } else {
                    format!("{}, {}", e.lead(), pv)
                },
                label: e.label.clone(),
            }
        })
        .collect();
    tell_apart(&mut out, els);
    out
}

/// Of several things a name fits, the ones it fits plainly: what is called exactly that before
/// "X - More actions", what can be pressed before a heading, and the entry of a menu before a lone
/// title of that name. Things that are alike in all of this stay a question.
pub fn plain_ones(name: &str, refs: &[String], els: &[Element]) -> Vec<String> {
    let name = key(name);
    let all: Vec<&Element> = refs
        .iter()
        .filter_map(|r| els.iter().find(|e| &e.r#ref == r))
        .collect();
    let keep = |v: Vec<&'_ Element>, f: &dyn Fn(&Element) -> bool| -> Vec<String> {
        let some: Vec<String> = v.iter().filter(|e| f(e)).map(|e| e.r#ref.clone()).collect();
        if some.is_empty() {
            v.iter().map(|e| e.r#ref.clone()).collect()
        } else {
            some
        }
    };
    let of = |r: Vec<String>| -> Vec<&Element> {
        r.iter()
            .filter_map(|r| els.iter().find(|e| &e.r#ref == r))
            .collect()
    };
    let exact = of(keep(all, &|e| key(e.lead()) == name));
    let pressed = of(keep(exact, &|e| {
        !matches!(
            e.role.as_str(),
            "Heading" | "StaticText" | "Group" | "Image"
        )
    }));
    let alike = |e: &Element| crate::counted::made_like(e, els).len();
    let lone = pressed.iter().any(|e| alike(e) <= 2);
    let listed = pressed.iter().filter(|e| alike(e) >= 4).count();
    if lone && listed == 1 {
        return keep(pressed, &|e| alike(e) >= 4);
    }
    pressed.iter().map(|e| e.r#ref.clone()).collect()
}

/// Choices for the elements with these refs (the ones a match found equally good), in the order
/// given.
pub fn choices_of(els: &[Element], refs: &[String]) -> Vec<Choice> {
    let out: Vec<Choice> = refs
        .iter()
        .filter_map(|r| els.iter().find(|e| &e.r#ref == r))
        .map(|e| {
            let pv = preview(e);
            Choice {
                r#ref: e.r#ref.clone(),
                spoken: if pv.is_empty() {
                    e.lead().to_string()
                } else {
                    format!("{}, {}", e.lead(), pv)
                },
                label: e.label.clone(),
            }
        })
        .collect();
    // A button inside a button of the same name is one thing.
    let frame = |r: &str| els.iter().find(|e| e.r#ref == r).and_then(|e| e.frame);
    let mut kept: Vec<Choice> = Vec::new();
    for c in out {
        let twin = kept.iter().any(|k| {
            k.label == c.label
                && frame(&k.r#ref)
                    .zip(frame(&c.r#ref))
                    .is_some_and(|(a, b)| one_place(a, b))
        });
        if !twin {
            kept.push(c);
        }
    }
    tell_apart(&mut kept, els);
    kept
}

/// Whether two frames are the same thing on the screen: one lies in the other and fills most of it.
fn one_place(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> bool {
    let w = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
    let h = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
    let small = (a.2 * a.3).min(b.2 * b.3);
    let large = (a.2 * a.3).max(b.2 * b.3);
    w > 0 && h > 0 && w * h * 10 >= small * 9 && small * 2 >= large
}

/// The rows of a table on a web page. "1." and the title are two cells of one entry, and a line of
/// small print below it is no entry of its own; what opens an entry is its longest link.
fn web_rows<'a>(els: &'a [Element], best: Vec<&'a Element>) -> Vec<&'a Element> {
    let rows: Vec<&Element> = els
        .iter()
        .filter(|e| e.role == "Row" && e.enabled && !e.label.trim().is_empty())
        .collect();
    let ranked: Vec<&Element> = rows
        .iter()
        .copied()
        .filter(|e| {
            let first = e.label.split_whitespace().next().unwrap_or_default();
            first
                .strip_suffix(['.', ')'])
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    let mut entries = if ranked.len() >= 3 {
        ranked
    } else if best[0].role == "Cell" && rows.len() >= 3 {
        rows
    } else {
        best
    };
    entries.sort_by_key(|e| e.frame.map_or((i64::MAX, i64::MAX), |f| (f.1, f.0)));
    entries
        .into_iter()
        .map(|row| {
            els.iter()
                .filter(|l| l.role == "Link" && l.label.trim().chars().count() > 3)
                .filter(|l| {
                    row.frame
                        .zip(l.frame)
                        .is_some_and(|(r, f)| inside(r, centre(f)))
                })
                // The first of two that are as long.
                .rev()
                .max_by_key(|l| l.label.chars().count())
                .unwrap_or(row)
        })
        .collect()
}

/// The list the user sees: the rows of the busiest list role, top to bottom (at least three).
pub fn listing(els: &[Element]) -> Vec<Choice> {
    let mut best: Vec<&Element> = Vec::new();
    for role in ["Row", "ListItem", "Cell"] {
        let mut v: Vec<&Element> = els
            .iter()
            .filter(|e| e.role == role && e.enabled && !e.label.trim().is_empty())
            .collect();
        if v.len() > best.len() {
            v.sort_by_key(|e| e.frame.map_or((i64::MAX, i64::MAX), |f| (f.1, f.0)));
            best = v;
        }
    }
    if best.len() < 3 {
        return Vec::new();
    }
    if els.iter().any(|e| e.role == "WebArea") {
        best = web_rows(els, best);
    }
    let refs: Vec<String> = best.iter().take(8).map(|e| e.r#ref.clone()).collect();
    choices_of(els, &refs)
}

/// Verbs that send something to another person. The one list: `is_risky` (duplicate-name asks)
/// and the chains risk table (`nf_chains::risk`) both read it.
pub const SEND_VERBS: &[&str] = &[
    "send", "message", "text", "reply", "forward", "share", "email", "dm", "post", "tweet",
    "publish",
];

/// Verbs that delete, hide or cut someone off, and cannot be taken back with one click.
pub const DELETE_VERBS: &[&str] = &[
    "delete", "remove", "erase", "trash", "unpin", "block", "report", "unfriend", "unfollow",
    "archive", "mute", "clear",
];

/// Verbs that move money or reach a person by voice.
pub const REACH_VERBS: &[&str] = &["pay", "transfer", "call"];

fn bag(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn has_run(hay: &[String], needle: &[String]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// Whether the request is a send or a destructive action.
pub fn is_risky(request: &str) -> bool {
    bag(request).iter().any(|w| {
        let w = w.as_str();
        SEND_VERBS.contains(&w) || DELETE_VERBS.contains(&w) || REACH_VERBS.contains(&w)
    })
}

/// A send or destructive request that names a person, chat or file which two or more places on
/// the screen answer to (the same full name twice, or a first name two people share): the places,
/// in reading order. Empty for any other request, so only risky actions pay for the check.
pub fn risky_duplicates(request: &str, els: &[Element]) -> Vec<Choice> {
    if !is_risky(request) {
        return Vec::new();
    }
    let req = bag(request);
    let listy: Vec<&Element> = els
        .iter()
        .filter(|e| matches!(e.role.as_str(), "Row" | "ListItem" | "Cell") && e.is_actionable())
        .collect();
    let full: Vec<&Element> = listy
        .iter()
        .copied()
        .filter(|e| {
            let k = bag(e.lead());
            k.iter().map(String::len).sum::<usize>() >= 2 && has_run(&req, &k)
        })
        .collect();
    // A full name in the request is the best match; a bare first name is the fallback.
    let hit: Vec<&Element> = if full.is_empty() {
        listy
            .iter()
            .copied()
            .filter(|e| {
                bag(e.lead())
                    .first()
                    .is_some_and(|f| f.len() >= 3 && req.contains(f))
            })
            .collect()
    } else {
        full
    };
    let mut places: Vec<&Element> = Vec::new();
    for e in hit {
        if places.iter().all(|p| !same_place(p, e)) {
            places.push(e);
        }
    }
    if places.len() < 2 {
        return Vec::new();
    }
    places.sort_by_key(|e| e.frame.map_or((i64::MAX, i64::MAX), |f| (f.1, f.0)));
    let refs: Vec<String> = places.iter().map(|e| e.r#ref.clone()).collect();
    choices_of(els, &refs)
}

/// "Which one? 1, Aryan Bains, see you. 2, Aryan Bains, ok." (spoken by the agent).
pub fn question(choices: &[Choice]) -> String {
    let list: Vec<String> = choices
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, c)| format!("{}, {}", i + 1, c.spoken))
        .collect();
    format!(
        "There are {} with that name. Which one? {}.",
        choices.len(),
        list.join(". ")
    )
}

/// Where the choices are, seen from each other: left and right when they lie side by side, else top
/// and bottom; the ones between by their number.
pub fn places(choices: &[Choice], els: &[Element]) -> Vec<Option<&'static str>> {
    let at: Vec<Option<(i64, i64)>> = choices
        .iter()
        .map(|c| {
            els.iter()
                .find(|e| e.r#ref == c.r#ref)
                .and_then(|e| e.frame)
                .map(centre)
        })
        .collect();
    let known: Vec<(i64, i64)> = at.iter().flatten().copied().collect();
    if known.len() != choices.len() || known.len() < 2 || known.len() > 3 {
        return vec![None; choices.len()];
    }
    let span = |v: Vec<i64>| v.iter().max().unwrap_or(&0) - v.iter().min().unwrap_or(&0);
    let (dx, dy) = (
        span(known.iter().map(|p| p.0).collect()),
        span(known.iter().map(|p| p.1).collect()),
    );
    // A screen is wider than it is high.
    let across = dx * 10 > dy * 16;
    let names = if across {
        ["left", "middle", "right"]
    } else {
        ["top", "middle", "bottom"]
    };
    let mut order: Vec<usize> = (0..known.len()).collect();
    order.sort_by_key(|i| if across { known[*i].0 } else { known[*i].1 });
    let mut out = vec![None; known.len()];
    for (rank, i) in order.iter().enumerate() {
        out[*i] = Some(match rank {
            0 => names[0],
            r if r + 1 == known.len() => names[2],
            _ => names[1],
        });
    }
    out
}

/// The question in as few words as answer it: "Models or Model Fallbacks?", "Models: left or
/// right?". What is asked can be answered with one of its words.
pub fn short_question(choices: &[Choice], els: &[Element]) -> String {
    let lead = |c: &Choice| -> String {
        let l = c.label.split(" | ").next().unwrap_or("").trim().to_string();
        let l = if l.is_empty() { c.spoken.clone() } else { l };
        let l: String = l
            .chars()
            .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}'))
            .collect();
        if l.chars().count() <= 34 {
            return l;
        }
        // A long title is known by its first part.
        let first = l
            .split([',', ':', '|', '?', '\u{b7}'])
            .flat_map(|p| p.split(" - "))
            .next()
            .unwrap_or("")
            .trim();
        if (6..=34).contains(&first.chars().count()) {
            return first.to_string();
        }
        let cut: String = l.chars().take(32).collect();
        let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
        format!("{}\u{2026}", cut.trim_end_matches([',', '-', ':', ' ']))
    };
    let list = |v: &[String]| match v {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    };
    let few = &choices[..choices.len().min(3)];
    let names: Vec<String> = few.iter().map(lead).collect();
    let at = places(few, els);
    let same = names.iter().all(|n| key(n) == key(&names[0]));
    if same && at.iter().all(Option::is_some) && names.len() > 1 {
        let p: Vec<String> = at.iter().flatten().map(|p| (*p).to_string()).collect();
        let mut p = p;
        let rank = |w: &str| match w {
            "left" | "top" => 0,
            "middle" => 1,
            _ => 2,
        };
        p.sort_by_key(|w| rank(w));
        return format!("{}: {}?", names[0], list(&p));
    }
    if same {
        return format!("Which {}: first or second?", names[0]);
    }
    let named: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let twin = names.iter().filter(|m| key(m) == key(n)).count() > 1;
            match at[i] {
                Some(p) if twin => format!("{n} ({p})"),
                _ => n.clone(),
            }
        })
        .collect();
    format!("{}?", list(&named))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    #[test]
    fn the_plain_one_of_a_name_needs_no_question() {
        let els = crate::parse_tree(
            "e1 WebArea \"V\" @0,100,1400,800\n\
             \x20 e2 Link \"Home\" @10,120,200,40\n\
             \x20 e3 Link \"Shorts\" @10,160,200,40\n\
             \x20 e4 Link \"Subscriptions\" @10,200,200,40\n\
             \x20 e5 Link \"You\" @10,240,200,40\n\
             \x20 e6 Button \"Shorts - More actions\" @900,400,40,40\n\
             \x20 e7 Link \"Shorts\" @300,400,90,28\n\
             \x20 e8 Heading \"Billing\" @300,500,90,28\n\
             \x20 e9 Link \"Billing\" @300,600,90,20\n\
             \x20 e10 Link \"Billing\" @900,600,90,20",
        );
        let of = |n: &str, r: &[&str]| {
            plain_ones(
                n,
                &r.iter().map(|x| (*x).to_string()).collect::<Vec<_>>(),
                &els,
            )
        };
        assert_eq!(of("shorts", &["e3", "e6", "e7"]), ["e3"]);
        // Two that are alike stay a question.
        assert_eq!(of("billing", &["e8", "e9", "e10"]), ["e9", "e10"]);
        assert_eq!(of("actions", &["e6"]), ["e6"]);
    }

    #[test]
    fn two_contacts_with_the_same_name_are_a_question() {
        let els = parse_tree(
            "e1 Row \"Aryan Bains | see you | Monday\" @0,100,300,60\n\
             e2 Row \"Mum | ok | Mon\" @0,160,300,60\n\
             e3 Row \"Aryan Bains | thanks bro | Tue\" @0,220,300,60",
        );
        let c = same_name(&els, "e1");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].r#ref, "e1");
        assert_eq!(c[1].r#ref, "e3");
        let q = question(&c);
        assert!(q.contains("1, Aryan Bains, see you"), "{q}");
        assert!(q.contains("2, Aryan Bains, thanks bro"), "{q}");
        assert!(!q.contains('\u{2014}'));
    }

    #[test]
    fn a_row_and_its_own_button_are_one_thing_and_unique_names_pass() {
        let els = parse_tree(
            "e1 Row \"Priya Sharma | ok | Yesterday\" @0,100,300,60\n\
             e2 Row \"Priya Sharma | ok | Yesterday\" @0,100,300,60\n\
             e3 Row \"Mum | hi | Mon\" @0,160,300,60",
        );
        assert!(same_name(&els, "e1").is_empty());
        assert!(same_name(&els, "e3").is_empty());
    }

    #[test]
    fn risky_requests_ask_when_a_name_is_shared() {
        let els = parse_tree(
            "e1 Row \"Aryan Bains | see you | Monday\" @0,100,300,60\n\
             e2 Row \"Aryan Sharma | ok | Tue\" @0,160,300,60\n\
             e3 Row \"Aryan Bains | thanks | Wed\" @0,220,300,60\n\
             e4 Row \"Mum | hi | Mon\" @0,280,300,60",
        );
        assert_eq!(risky_duplicates("send hello to Aryan", &els).len(), 3);
        assert_eq!(
            risky_duplicates("delete the Aryan Bains chat", &els).len(),
            2
        );
        assert!(risky_duplicates("delete the Aryan Sharma chat", &els).is_empty());
        assert!(risky_duplicates("send hello to Mum", &els).is_empty());
        assert!(risky_duplicates("open Aryan", &els).is_empty());
    }

    #[test]
    fn repeated_single_word_controls_are_not_gated() {
        let els = parse_tree(
            "e1 Button \"Like\" @10,100,40,40\n e2 Button \"Like\" @10,300,40,40\n\
             e3 Button \"Add to cart\" @100,100,80,40\n e4 Button \"Add to cart\" @100,300,80,40\n\
             e5 Row \"report.pdf\" @0,400,300,30\n e6 Row \"report.pdf\" @0,440,300,30",
        );
        assert!(same_name(&els, "e1").is_empty());
        assert_eq!(same_name(&els, "e3").len(), 2);
        assert_eq!(same_name(&els, "e5").len(), 2);
    }

    #[test]
    fn an_entry_of_a_web_table_is_its_link() {
        let mut t = String::from("e1 WebArea \"News\" @60,188,1320,612");
        for i in 0..4i64 {
            let (y, n) = (230 + i * 36, i * 10 + 10);
            t.push_str(&format!(
                "\n e{} Row \"{}. | Story number {i} |  ( | site.com\" @165,{y},739,19\n  e{} Cell \"{}.\" @165,{y},22,19\n  e{} Link \"Story number {i} in full\" @200,{y},529,17\n  e{} Link \"site.com\" @737,{y},70,13\n e{} Row \"99 points | someone\" @165,{},739,12\n  e{} Link \"279 comments\" @381,{},70,12",
                n, i + 1, n + 1, i + 1, n + 2, n + 3, n + 4, y + 19, n + 5, y + 19
            ));
        }
        let refs: Vec<String> = listing(&parse_tree(&t))
            .into_iter()
            .map(|c| c.r#ref)
            .collect();
        assert_eq!(refs, ["e12", "e22", "e32", "e42"]);
    }

    #[test]
    fn the_short_question_can_be_answered_with_one_of_its_words() {
        let els = crate::parse_tree(
            "e1 Link \"Models\" @20,270,200,24\ne2 Link \"Models\" @900,280,200,24\n\
             e3 Link \"Model Fallbacks\" @20,400,200,24\ne4 Link \"Models\" @20,700,200,24",
        );
        let q = |r: &[&str]| {
            let refs: Vec<String> = r.iter().map(|x| (*x).to_string()).collect();
            short_question(&choices_of(&els, &refs), &els)
        };
        assert_eq!(q(&["e2", "e1"]), "Models: left or right?");
        assert_eq!(q(&["e1", "e4"]), "Models: top or bottom?");
        assert_eq!(q(&["e1", "e3"]), "Models or Model Fallbacks?");
        let long = crate::parse_tree(
            "e1 Link \"Mega Heracross ex, Phantasmal Flames, 108 of 094\" @20,270,200,200\n\
             e2 Link \"Thoughts on the Upcoming Mega Heracross? : r/PTCGP\" @400,270,200,200",
        );
        let refs = ["e1".to_string(), "e2".to_string()];
        assert_eq!(
            short_question(&choices_of(&long, &refs), &long),
            "Mega Heracross ex or Thoughts on the Upcoming Mega\u{2026}?"
        );
        assert_eq!(
            q(&["e1", "e4", "e3"]),
            "Models (top), Models (bottom) or Model Fallbacks?"
        );
    }

    #[test]
    fn one_thing_listed_twice_is_one_choice() {
        let els = crate::parse_tree(
            "e1 Button \"Emoji\" @1310,850,34,34\n e2 Button \"Emoji\" @1311,851,32,32\n\
             e3 Button \"Emoji\" @930,800,60,30",
        );
        let refs = |r: &[&str]| -> Vec<String> { r.iter().map(|x| (*x).to_string()).collect() };
        assert_eq!(choices_of(&els, &refs(&["e1", "e2"])).len(), 1);
        assert_eq!(choices_of(&els, &refs(&["e1", "e2", "e3"])).len(), 2);
    }
}

use crate::tree::Element;

/// Which of several matching things the user meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantifier {
    /// Any one ("open any chat", "some random chat"): the first in reading order.
    Any,
    /// The nth one, counting from 1.
    Nth(usize),
    /// The last one.
    Last,
}

/// What a "click, select or open ..." request points at on the screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    /// Name words, lower case ("me", "varad").
    pub name: Vec<String>,
    /// The kind of thing: chat, profile, button, tab ...
    pub noun: Option<String>,
    /// Which one when the name does not say.
    pub quant: Option<Quantifier>,
}

/// What the matcher decided.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// One element clearly fits.
    Ref {
        /// Ref to click.
        r#ref: String,
        /// Its label.
        label: String,
    },
    /// Several fit about equally (ref, label).
    Ambiguous(Vec<(String, String)>),
    /// Nothing fits well enough.
    None,
}

const STRONG_VERBS: &[&str] = &["click", "press", "tap", "hit", "select", "choose", "pick"];
const SOFT_VERBS: &[&str] = &["open"];
const NOUNS: &[&str] = &[
    "chat",
    "conversation",
    "thread",
    "message",
    "contact",
    "profile",
    "account",
    "user",
    "button",
    "tab",
    "link",
    "option",
    "item",
    "row",
    "entry",
    "icon",
    "file",
    "folder",
    "result",
    "email",
    "mail",
    "checkbox",
    "menu",
    "field",
];
const DROP: &[&str] = &[
    "the", "a", "an", "my", "that", "this", "on", "up", "of", "for", "please", "one", "ones",
    "and", "then", "to", "in", "from", "here", "there", "list", "screen", "uh", "um", "quickly",
];

fn singular(w: &str) -> &str {
    match w {
        "chats" | "buttons" | "tabs" | "links" | "profiles" | "accounts" | "contacts" | "items"
        | "rows" | "files" | "folders" | "results" | "emails" | "conversations" | "threads"
        | "messages" | "options" | "icons" | "users" | "entries" => w.trim_end_matches('s'),
        _ => w,
    }
}

fn ordinal(w: &str) -> Option<Quantifier> {
    Some(match w {
        "first" | "1st" | "top" => Quantifier::Nth(1),
        "second" | "2nd" => Quantifier::Nth(2),
        "third" | "3rd" => Quantifier::Nth(3),
        "fourth" | "4th" => Quantifier::Nth(4),
        "fifth" | "5th" => Quantifier::Nth(5),
        "last" | "bottom" => Quantifier::Last,
        "any" | "some" | "random" | "whichever" => Quantifier::Any,
        _ => return None,
    })
}

fn tokens(request: &str) -> Vec<String> {
    request
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Parse the thing a request points at. With `allow_verbless` a short reply
/// such as "the first one" or "Varad" counts (used while a chooser is up).
pub fn parse_target(request: &str, allow_verbless: bool) -> Option<Target> {
    // A multi-clause sentence is read by the clause that holds the pointing verb, hedges and
    // place words removed; a negated one names nothing.
    let scoped;
    let request = match crate::scope::scope(request) {
        crate::scope::Scope::Clause(s) => {
            scoped = s.text;
            scoped.as_str()
        }
        crate::scope::Scope::Negated => return None,
        crate::scope::Scope::Whole => {
            // "the row at the top": the place is not part of the name.
            scoped = crate::scope::strip_place(&crate::scope::lead_request(request)).0;
            scoped.as_str()
        }
    };
    let toks = tokens(request);
    let verb_at = toks
        .iter()
        .position(|t| STRONG_VERBS.contains(&t.as_str()) || SOFT_VERBS.contains(&t.as_str()));
    let go_to = toks
        .windows(2)
        .position(|w| (w[0] == "go" || w[0] == "switch") && w[1] == "to");
    let rest: &[String] = match (verb_at, go_to) {
        (Some(i), _) => &toks[i + 1..],
        (None, Some(i)) => &toks[i + 2..],
        (None, None) if allow_verbless && toks.len() <= 6 => &toks[..],
        _ => return None,
    };
    let mut t = Target::default();
    let mut after_marker = false;
    for (i, w) in rest.iter().enumerate() {
        let w = w.as_str();
        if matches!(w, "named" | "called" | "labelled" | "labeled" | "titled") {
            after_marker = true;
            continue;
        }
        if DROP.contains(&w) {
            continue;
        }
        if let Some(q) = ordinal(w) {
            // "Open Chrome first" is an ordering word after a name, not "the first one" (demo
            // 2026-12-20: it was taken as a click on the screen).
            if i + 1 == rest.len() && !t.name.is_empty() && t.noun.is_none() {
                continue;
            }
            t.quant = Some(q);
            continue;
        }
        let s = singular(w);
        if NOUNS.contains(&s) && !after_marker {
            if t.noun.is_none() {
                t.noun = Some(s.to_string());
            }
            continue;
        }
        t.name.push(w.to_string());
    }
    if t.name.is_empty() && t.noun.is_none() && t.quant.is_none() {
        return None;
    }
    Some(t)
}

/// "Open updates" while a control named exactly "Updates" is on the screen: the visible control,
/// not an app of that name (demo v3: Software Update was offered, then Messages was launched while
/// the Messages link of the Instagram page was in front). Only a bare "open <name>" qualifies, and
/// only an enabled control whose whole label is the name, found once. Returns its ref.
pub fn open_on_screen(request: &str, els: &[Element]) -> Option<String> {
    const TAIL: &[&str] = &[
        "right", "now", "please", "for", "me", "there", "again", "app",
    ];
    let toks = tokens(request);
    let at = toks.iter().position(|w| w == "open")?;
    let mut name: Vec<&str> = toks[at + 1..]
        .iter()
        .map(String::as_str)
        .filter(|w| !DROP.contains(w))
        .collect();
    while name.last().is_some_and(|w| TAIL.contains(w)) {
        name.pop();
    }
    if name.is_empty() || name.len() > 4 {
        return None;
    }
    let mut hits = els.iter().filter(|e| {
        e.is_actionable()
            && !matches!(
                e.role.as_str(),
                "MenuItem" | "TextField" | "TextArea" | "SearchField"
            )
            && {
                let l: Vec<String> = tokens(e.lead())
                    .into_iter()
                    .filter(|w| !DROP.contains(&w.as_str()))
                    .collect();
                l.iter().map(String::as_str).eq(name.iter().copied())
            }
    });
    let first = hits.next()?;
    hits.next().is_none().then(|| first.r#ref.clone())
}

/// Whether the request has a pointing verb (click, press, select, open, go to ...).
pub fn has_verb(request: &str) -> bool {
    let toks = tokens(request);
    toks.iter()
        .any(|w| STRONG_VERBS.contains(&w.as_str()) || SOFT_VERBS.contains(&w.as_str()))
        || toks
            .windows(2)
            .any(|w| (w[0] == "go" || w[0] == "switch") && w[1] == "to")
}

/// Whether `request` asks to act on something on the screen rather than on an
/// app or a system setting. Bare "open X" is an app launch, so it counts only
/// with a kind of thing ("open the chat named me"), an ordinal or "any".
/// `blocking` (a chooser or dialog is up) also admits short verbless replies.
pub fn is_screen_request(request: &str, blocking: bool) -> bool {
    let toks = tokens(request);
    let Some(t) = parse_target(request, blocking) else {
        return false;
    };
    let strong = toks.iter().any(|w| STRONG_VERBS.contains(&w.as_str()));
    if !has_verb(request) {
        return blocking;
    }
    strong || t.noun.is_some() || t.quant.is_some()
}

fn words(s: &str) -> Vec<String> {
    tokens(s)
}

const CHROME: &[&str] = &[
    "close",
    "minimize",
    "minimise",
    "zoom",
    "full screen",
    "search",
    "settings",
    "menu",
    "add",
    "new chat",
    "new",
    "help",
    "back",
    "forward",
    "cancel",
    "more",
    "sidebar",
    "ok",
];

/// Kinds of thing that live in the content of a window, never in its toolbar or tab bar.
fn content_noun(n: &str) -> bool {
    matches!(
        n,
        "chat"
            | "conversation"
            | "thread"
            | "message"
            | "contact"
            | "email"
            | "mail"
            | "file"
            | "folder"
            | "item"
            | "row"
            | "entry"
            | "result"
    )
}

/// A request for the nth or any of a kind of content ("the first result", "the second chat"),
/// and a control that is not of that kind (a toolbar button, a tab): the kind it asked for.
/// `None` when the request is not that, or the control could be one.
pub fn content_mismatch(request: &str, e: &Element) -> Option<String> {
    let t = parse_target(request, false)?;
    let noun = t.noun.as_deref().filter(|n| content_noun(n))?;
    t.quant?;
    if !t.name.is_empty() || !e.is_actionable() {
        return None;
    }
    let kind = role_pool(Some(noun)).contains(&e.role.as_str())
        || (matches!(noun, "result" | "item" | "entry")
            && matches!(e.role.as_str(), "Link" | "Hyperlink"));
    (!kind).then(|| noun.to_string())
}

fn role_pool(noun: Option<&str>) -> &'static [&'static str] {
    match noun {
        Some(
            "chat" | "conversation" | "thread" | "message" | "contact" | "email" | "mail" | "file"
            | "folder" | "item" | "row" | "entry" | "result",
        ) => &["Row", "Cell", "ListItem"],
        Some("profile" | "account" | "user") => &[
            "Button",
            "Row",
            "ListItem",
            "Cell",
            "Link",
            "Hyperlink",
            "Image",
            "RadioButton",
        ],
        Some("button" | "icon" | "option") => &[
            "Button",
            "ToolbarButton",
            "SplitButton",
            "PopUpButton",
            "MenuButton",
            "Image",
        ],
        Some("tab") => &["Tab", "TabItem", "RadioButton", "Button"],
        Some("link") => &["Link", "Hyperlink"],
        Some("menu") => &["MenuItem", "MenuButton", "PopUpButton"],
        Some("checkbox") => &["CheckBox", "Switch"],
        Some("field") => &["TextField", "TextArea", "SearchField", "ComboBox", "Edit"],
        _ => &[],
    }
}

fn name_score(name: &[String], e: &Element) -> u32 {
    let lead = words(e.lead());
    let all = words(&e.label);
    if name.is_empty() || lead.is_empty() {
        return 0;
    }
    let hit = |hay: &[String], n: &str| {
        hay.iter()
            .any(|h| h == n || (n.len() >= 3 && h.len() > n.len() && h.starts_with(n)))
    };
    if lead == name {
        return 100;
    }
    if name.iter().all(|n| hit(&lead, n)) {
        let extra = lead.len().saturating_sub(name.len()).min(10) as u32;
        return 85 - 3 * extra;
    }
    if name.iter().all(|n| hit(&all, n)) {
        return 55;
    }
    // A name the speech recogniser spelled its own way ("Vaibhav Nadial" for the row
    // "Vaibhav Naudiyal"). Scored just at the pick bar, so any exact or prefix match wins
    // and two sound-alike rows are a question, not a guess.
    // The shared matcher scores sound, spacing, initials and counters; only the row's leading
    // line is compared, so a long preview does not dilute or inflate the match.
    let s = crate::namematch::score(&name.join(" "), e.lead());
    if s >= crate::namematch::CLOSE {
        return s.min(75);
    }
    let part = name.iter().filter(|n| hit(&lead, n)).count();
    if part * 2 >= name.len() {
        40
    } else {
        0
    }
}

/// The top-2 margin: when the runner-up scores within this many points of the best match, the
/// choice is a question, not a pick (a lone match, or one that leads by this much, is acted on).
pub const TOP2_MARGIN: u32 = 15;

/// Words that tell apart things bearing one name and are not part of the name ("Varad, the
/// yellow one", "the main account"). The tree does not say colours or rank, so they never rule
/// an element in; they only must not rule the name out.
const QUALIFIERS: &[&str] = &[
    "bar", "box", "logo", "red", "orange", "yellow", "green", "blue", "purple", "violet", "pink",
    "brown", "black", "white", "grey", "gray", "colour", "color", "coloured", "colored", "main",
    "primary", "default", "which", "is", "shown", "visible",
];

/// Kinds with no role of their own: only the label can say that an element is one.
fn label_only_kind(n: &str) -> bool {
    matches!(n, "profile" | "account" | "user")
}

/// A card is large both ways; a row of a list or a toolbar button is not.
fn is_card(e: &Element) -> bool {
    matches!(e.frame, Some((_, _, w, h)) if w >= 60 && h >= 60)
}

/// Two entries of one set: the same role and about the same size.
fn alike(a: &Element, b: &Element) -> bool {
    let near = |x: i64, y: i64| (x - y).abs() * 100 <= x.max(y) * 15;
    a.role == b.role
        && matches!((a.frame, b.frame), (Some((_, _, w, h)), Some((_, _, x, y))) if near(w, x) && near(h, y))
}

/// Match a target against the elements of the focused window. A name followed by words that
/// only qualify it is matched by the name alone when the whole phrase matches nothing.
pub fn match_target(t: &Target, elements: &[Element]) -> Pick {
    let pick = match_words(t, elements);
    if pick != Pick::None {
        return pick;
    }
    let bare: Vec<String> = t
        .name
        .iter()
        .filter(|w| !QUALIFIERS.contains(&w.as_str()))
        .cloned()
        .collect();
    if bare.is_empty() || bare.len() == t.name.len() {
        return Pick::None;
    }
    let bare = Target {
        name: bare,
        ..t.clone()
    };
    match_words(&bare, elements)
}

fn match_words(t: &Target, elements: &[Element]) -> Pick {
    let pool = role_pool(t.noun.as_deref());
    let mut cands: Vec<&Element> = elements.iter().filter(|e| e.is_actionable()).collect();
    if !pool.is_empty() {
        let in_pool: Vec<&Element> = cands
            .iter()
            .copied()
            .filter(|e| pool.contains(&e.role.as_str()))
            .collect();
        if !in_pool.is_empty() {
            cands = in_pool;
        } else if let Some(n) = t.noun.as_deref().filter(|n| content_noun(n)) {
            // A kind of content that is not in the tree is not a toolbar button: the first
            // result of a page whose web content the tree does not show is not the "+" of the
            // tab bar. Search results are links; with none of either, pick nothing (the
            // grounder looks at the page, or the agent says it cannot see it).
            let links: Vec<&Element> = cands
                .iter()
                .copied()
                .filter(|e| {
                    matches!(n, "result" | "item" | "entry")
                        && matches!(e.role.as_str(), "Link" | "Hyperlink")
                })
                .collect();
            if links.is_empty() {
                return Pick::None;
            }
            cands = links;
        }
    } else if t.noun.is_none() && !t.name.iter().any(|n| n == "search") {
        let non_text: Vec<&Element> = cands
            .iter()
            .copied()
            .filter(|e| !e.is_text_input())
            .collect();
        if !non_text.is_empty() {
            cands = non_text;
        }
    }
    // a search box is not the address bar, unless the address is what was asked for
    let says = |w: &str| t.name.iter().any(|n| n == w);
    if says("search") && !says("address") && !says("url") {
        cands.retain(|e| !crate::page::is_address_field(e));
    }
    if !t.name.is_empty() {
        let mut scored: Vec<(u32, &Element)> = cands
            .iter()
            .map(|e| (name_score(&t.name, e), *e))
            .filter(|(s, _)| *s >= 70)
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.index.cmp(&b.1.index)));
        // The same label twice (a Row and its inner Button) is one thing.
        scored.dedup_by(|a, b| a.1.label == b.1.label && a.0 == b.0);
        if scored.is_empty() {
            return Pick::None;
        }
        if let Some(q) = t.quant {
            let mut list: Vec<&Element> = scored.iter().map(|(_, e)| *e).collect();
            sort_reading(&mut list);
            return pick_quant(q, &list);
        }
        let best = scored[0].0;
        let close: Vec<&(u32, &Element)> = scored
            .iter()
            .filter(|(s, _)| best - s < TOP2_MARGIN)
            .collect();
        if close.len() > 1 {
            return Pick::Ambiguous(
                close
                    .iter()
                    .take(4)
                    .map(|(_, e)| (e.r#ref.clone(), e.label.clone()))
                    .collect(),
            );
        }
        let e = scored[0].1;
        return Pick::Ref {
            r#ref: e.r#ref.clone(),
            label: e.label.clone(),
        };
    }
    let Some(q) = t.quant else {
        return Pick::None;
    };
    // "the last profile": a button is not a profile because it is a button. Either its label
    // says so, or it is one card among alike ones (a chooser).
    if let Some(n) = t.noun.as_deref().filter(|n| label_only_kind(n)) {
        let says_so = |e: &Element| words(&e.label).iter().any(|w| singular(w) == n);
        if cands.iter().any(|e| says_so(e)) {
            cands.retain(|e| says_so(e));
        } else {
            let all = cands.clone();
            cands.retain(|e| is_card(e) && all.iter().filter(|o| alike(e, o)).count() > 1);
        }
    }
    let mut list: Vec<&Element> = cands
        .into_iter()
        .filter(|e| {
            let l = e.lead().to_lowercase();
            !CHROME.contains(&l.as_str())
        })
        .collect();
    sort_reading(&mut list);
    pick_quant(q, &list)
}

/// Whether the window is a list of people or conversations you can search: several rows or list
/// items and a search field, found by role and structure, not by app name (WhatsApp, Messages,
/// Slack, Mail and Contacts all look like this).
pub fn looks_like_list(elements: &[Element]) -> bool {
    let rows = elements
        .iter()
        .filter(|e| {
            matches!(e.role.as_str(), "Row" | "ListItem" | "Cell") && !e.label.trim().is_empty()
        })
        .count();
    let search = elements.iter().any(|e| {
        e.is_text_input() && (e.role == "SearchField" || e.label.to_lowercase().contains("search"))
    });
    rows >= 3 && search
}

/// "The chat at the top": a kind of thing and a place, no name. The element of that kind
/// furthest toward the place, when it is clearly the furthest.
pub fn match_placed(t: &Target, elements: &[Element], place: crate::scope::Place) -> Pick {
    let pool = role_pool(t.noun.as_deref());
    if pool.is_empty() || !t.name.is_empty() {
        return Pick::None;
    }
    let cands: Vec<&Element> = elements
        .iter()
        .filter(|e| e.is_actionable() && pool.contains(&e.role.as_str()))
        .filter(|e| !CHROME.contains(&e.lead().to_lowercase().as_str()))
        .collect();
    let refs: Vec<String> = cands.iter().map(|e| e.r#ref.clone()).collect();
    match crate::scope::by_place_among(&cands, place) {
        Some(r) if refs.contains(&r) => {
            let label = cands
                .iter()
                .find(|e| e.r#ref == r)
                .map(|e| e.label.clone())
                .unwrap_or_default();
            Pick::Ref { r#ref: r, label }
        }
        _ => Pick::None,
    }
}

fn sort_reading(list: &mut Vec<&Element>) {
    list.sort_by_key(|e| match e.frame {
        Some((x, y, _, _)) => (y, x, e.index),
        None => (i64::MAX, i64::MAX, e.index),
    });
}

fn pick_quant(q: Quantifier, list: &[&Element]) -> Pick {
    let e = match q {
        Quantifier::Any => list.first(),
        Quantifier::Nth(n) => list.get(n.saturating_sub(1)),
        Quantifier::Last => list.last(),
    };
    match e {
        Some(e) => Pick::Ref {
            r#ref: e.r#ref.clone(),
            label: e.label.clone(),
        },
        None => Pick::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    fn whatsapp() -> Vec<Element> {
        parse_tree(
            "e1 Button \"New chat\" @10,10,30,30\n\
             e2 SearchField \"Search\" @50,10,200,30\n\
             e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n\
             e4 Row \"Me | Photos | 09:10\" @0,160,300,60\n\
             e5 Row \"Priya Sharma | ok | Yesterday\" @0,220,300,60\n\
             e6 Row \"Work group | lunch? | Yesterday\" @0,280,300,60\n\
             e7 TextArea \"Type a message\" @310,500,400,40",
        )
    }

    #[test]
    fn a_visible_control_named_exactly_is_opened_instead_of_an_app() {
        let els = parse_tree(
            "e1 Link \"Messages\" @10,10,60,30\n\
             e2 Button \"Updates\" @10,50,60,30\n\
             e3 Button \"Updates available\" @10,90,60,30\n\
             e4 Link \"Home\" @10,130,60,30\n\
             e5 Link \"Home\" @10,170,60,30\n\
             e6 MenuItem \"Safari\" @0,0,60,20",
        );
        for (t, want) in [
            ("Could you open updates?", Some("e2")),
            ("could you please open the Messages", Some("e1")),
            ("open Messages right now", Some("e1")),
            // not exact, two of them, a menu item, a kind of thing, no open
            ("open update", None),
            ("open home", None),
            ("open Safari", None),
            ("open the Messages link", None),
            ("what is Messages", None),
        ] {
            assert_eq!(open_on_screen(t, &els).as_deref(), want, "{t}");
        }
    }

    #[test]
    fn an_ordinal_result_is_never_the_toolbar_or_the_tab_bar() {
        // Safari after a search: the tree shows the window chrome and none of the web content.
        let chrome = parse_tree(
            "e1 Window \"penguin\" @0,30,960,632\n\
             e2 Button \"Back\" @10,35,30,24\n\
             e3 TextField \"Search or enter website name\" @200,35,400,24\n\
             e4 Button \"Share\" @850,35,30,24\n\
             e5 Button \"New Tab\" @894,35,30,24\n\
             e6 Tab \"penguin\" @100,70,200,24",
        );
        for t in [
            "open the first result",
            "click the second result",
            "open the top result",
        ] {
            let target = parse_target(t, false).unwrap();
            assert_eq!(match_target(&target, &chrome), Pick::None, "{t}");
        }
        // With result links in the tree, the first in reading order is the one.
        let page = parse_tree(
            "e1 Window \"penguin\" @0,30,960,632\n\
             e2 Button \"New Tab\" @894,35,30,24\n\
             e3 Link \"Penguin - Wikipedia\" @100,200,400,24\n\
             e4 Link \"Penguins | National Geographic\" @100,300,400,24",
        );
        let target = parse_target("open the first result", false).unwrap();
        assert_eq!(pick_ref(match_target(&target, &page)), "e3");
        let target = parse_target("open the second result", false).unwrap();
        assert_eq!(pick_ref(match_target(&target, &page)), "e4");
        // Rows still win where they exist (a mail or file list).
        let list = parse_tree(
            "e1 Window \"Search\" @0,0,600,600\n\
             e2 Button \"Close\" @5,5,20,20\n\
             e3 Row \"Report.pdf\" @0,100,600,40\n\
             e4 Row \"Notes.txt\" @0,140,600,40",
        );
        let target = parse_target("open the first result", false).unwrap();
        assert_eq!(pick_ref(match_target(&target, &list)), "e3");
    }

    #[test]
    fn a_toolbar_control_is_not_the_nth_result() {
        let els = parse_tree(
            "e1 Button \"New Tab\" @894,35,30,24\n e2 Link \"Penguin\" @100,200,400,24\n e3 Row \"Mail\" @0,100,300,40",
        );
        let by = |r: &str| els.iter().find(|e| e.r#ref == r).unwrap();
        assert_eq!(
            content_mismatch("open the first result", by("e1")).as_deref(),
            Some("result")
        );
        assert_eq!(content_mismatch("open the first result", by("e2")), None);
        assert_eq!(content_mismatch("open the first result", by("e3")), None);
        // Named things and non-content kinds are not this check.
        assert_eq!(content_mismatch("click the new tab button", by("e1")), None);
        assert_eq!(content_mismatch("open the first button", by("e1")), None);
        assert_eq!(content_mismatch("turn on wifi", by("e1")), None);
    }

    fn pick_ref(p: Pick) -> String {
        match p {
            Pick::Ref { r#ref, .. } => r#ref,
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn open_the_chat_named_me_picks_the_row_led_by_me_not_one_that_mentions_me() {
        let t = parse_target("open the chat named me", false).unwrap();
        assert_eq!(t.noun.as_deref(), Some("chat"));
        assert_eq!(t.name, ["me"]);
        assert_eq!(pick_ref(match_target(&t, &whatsapp())), "e4");
    }

    #[test]
    fn open_any_chat_takes_the_first_row_and_skips_chrome_buttons() {
        for r in [
            "open any chat",
            "open some random chat",
            "open a random chat",
        ] {
            let t = parse_target(r, false).unwrap();
            assert_eq!(t.quant, Some(Quantifier::Any), "{r}");
            assert_eq!(pick_ref(match_target(&t, &whatsapp())), "e3", "{r}");
        }
        let t = parse_target("open the last chat", false).unwrap();
        assert_eq!(pick_ref(match_target(&t, &whatsapp())), "e6");
        let t = parse_target("open the second chat", false).unwrap();
        assert_eq!(pick_ref(match_target(&t, &whatsapp())), "e4");
    }

    #[test]
    fn a_misheard_indian_name_finds_its_row() {
        // Live demo 2026-12-20: Parakeet heard "Vibhav Naughty Al", then "Vaibhav Nadial".
        let els = parse_tree(
            "e1 Row \"Vaibhav Naudiyal | see you at 5 | 10:02\" @0,0,10,10\ne2 Row \"Varad | ok | 9:40\" @0,20,10,10\ne3 Row \"Rahul Sharma | hi | 9:00\" @0,40,10,10",
        );
        for said in [
            "could you select Vaibhav Nadial from that",
            "select Vibhav Naughty Al from that",
            "open the chat named vaibhav naudiyal",
        ] {
            let t = parse_target(said, false).unwrap();
            assert_eq!(pick_ref(match_target(&t, &els)), "e1", "{said}");
        }
        // A different person is not a sound-alike.
        let t = parse_target("open the chat named rohit verma", false).unwrap();
        assert_eq!(match_target(&t, &els), Pick::None);
        // Short names stay exact: "Rahil" is not "Rahul".
        let t = parse_target("open the chat named rahil", false).unwrap();
        assert_eq!(match_target(&t, &els), Pick::None);
    }

    #[test]
    fn rows_and_buttons_match_by_sound_and_initials_for_names_no_test_lists() {
        let els = parse_tree(
            "e1 Row \"Sridhar Venkataraman | call me | 10:02\" @0,0,10,10\n\
             e2 Row \"(3) Design Review Team | agenda | 9:40\" @0,20,10,10\n\
             e3 Button \"Quarterly Planning\" @0,40,10,10\n\
             e4 Row \"Mum | hi | 9:00\" @0,60,10,10",
        );
        for (said, want) in [
            ("open the chat named Shridhar Venkataraman", "e1"),
            ("open the chat named design review team", "e2"),
            ("open the chat named drt", "e2"),
        ] {
            let t = parse_target(said, false).unwrap();
            assert_eq!(pick_ref(match_target(&t, &els)), want, "{said}");
        }
        let t = parse_target("open the chat named qxz", false).unwrap();
        assert_eq!(match_target(&t, &els), Pick::None);
    }

    #[test]
    fn two_sound_alike_rows_are_a_question() {
        let els = parse_tree(
            "e1 Row \"Vaibhav Naudiyal | a | 1\" @0,0,10,10\ne2 Row \"Vaibhav Naudiyaal | b | 2\" @0,20,10,10",
        );
        let t = parse_target("select vaibhav nadial", false).unwrap();
        assert!(matches!(match_target(&t, &els), Pick::Ambiguous(_)));
    }

    #[test]
    fn a_name_that_is_not_there_matches_nothing() {
        let t = parse_target("open the chat named zed", false).unwrap();
        assert_eq!(match_target(&t, &whatsapp()), Pick::None);
    }

    #[test]
    fn two_rows_with_the_same_lead_are_ambiguous() {
        let els = parse_tree(
            "e1 Row \"Priya | a | 1\" @0,0,10,10\ne2 Row \"Priya | b | 2\" @0,20,10,10\ne3 Row \"Sam | c | 3\" @0,40,10,10",
        );
        let t = parse_target("open the priya chat", false).unwrap();
        match match_target(&t, &els) {
            Pick::Ambiguous(v) => assert_eq!(v.len(), 2),
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn chrome_profiles() {
        let els = parse_tree(
            "e2 Button \"Close\" @0,0,20,20\ne14 Button \"Varad\" @100,200,150,150\ne15 Button \"Guest\" @300,200,150,150\ne16 Button \"Add\" @500,200,150,150",
        );
        let t = parse_target("pick the varad profile", false).unwrap();
        assert_eq!(pick_ref(match_target(&t, &els)), "e14");
        let t = parse_target("choose the first profile", false).unwrap();
        assert_eq!(pick_ref(match_target(&t, &els)), "e14");
        let t = parse_target("guest", true).unwrap();
        assert_eq!(pick_ref(match_target(&t, &els)), "e15");
        let t = parse_target("the second one", true).unwrap();
        assert_eq!(pick_ref(match_target(&t, &els)), "e15");
    }

    #[test]
    fn clicking_a_named_button_by_prefix_or_word() {
        let els =
            parse_tree("e1 Button \"Save as PDF...\" @0,0,10,10\ne2 Button \"Cancel\" @20,0,10,10");
        let t = parse_target("click save", false).unwrap();
        assert_eq!(pick_ref(match_target(&t, &els)), "e1");
        let t = parse_target("press the cancel button", false).unwrap();
        assert_eq!(pick_ref(match_target(&t, &els)), "e2");
    }

    #[test]
    fn which_requests_are_about_the_screen() {
        for r in [
            "open the chat named me",
            "open any chat",
            "click the save button",
            "select the varad profile",
            "click save",
            "choose the second one",
            "switch to the last tab",
        ] {
            assert!(is_screen_request(r, false), "{r}");
        }
        for r in [
            "open chrome",
            "Okay, open Chrome first.",
            "I asked you to open Chrome first.",
            "open safari",
            "go to whatsapp",
            "turn the volume down",
            "switch to slack",
            "close the tab",
            "what is the time",
        ] {
            assert!(!is_screen_request(r, false), "{r}");
        }
        assert!(!is_screen_request("varad", false));
        assert!(is_screen_request("varad", true));
        assert!(is_screen_request("the first one", true));
    }
}

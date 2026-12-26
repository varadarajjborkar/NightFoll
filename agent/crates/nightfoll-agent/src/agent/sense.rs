//! Plain sense: what a person takes for granted and a small model does not know.
//!
//! The three dots of a window (red closes, yellow minimises, green fills the screen), key chords
//! said as words, how many tabs were meant and from which end, an app named with a stray "uh" or
//! "tab" around it, and "undo what you did": the agent looks up its own last act and takes that
//! back, instead of pressing the undo key of whatever is in front. All of it is read from the
//! words and from the record of what ran, before any model is asked.

use super::*;

/// Acts of the last turns that can be taken back.
const KEPT: usize = 12;
/// An act older than this is not what "undo that" means.
const TTL: Duration = Duration::from_secs(600);

/// What ran in one turn.
pub(super) struct Did {
    calls: Vec<ToolCall>,
    at: Instant,
}

/// The agent's own acts, oldest first.
#[derive(Default)]
pub(super) struct OwnActs(Mutex<Vec<Did>>);

/// What the words mean by themselves.
pub(super) enum Sense {
    /// Run these.
    Calls(Vec<ToolCall>),
    /// Say this.
    Say(String),
    /// A sound, nothing more.
    Noise,
}

const FILL: &[&str] = &[
    "uh", "um", "uhm", "er", "ah", "okay", "ok", "so", "please", "could", "can", "would", "will",
    "you", "just", "yeah", "yes", "and", "now", "hey", "or", "i", "kindly", "then", "well",
    "actually", "anyway", "anyways", "no", "asked", "said", "want", "wanted", "to", "tell",
    "guess", "am", "asking", "the", "a", "my", "that", "this", "those", "these", "for", "me",
];

/// Lowercase words with the letters of a spelled name joined: "V S Code" is "vs code".
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut letters = false;
    for w in text
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
    {
        let one = w.chars().count() == 1 && w.chars().all(char::is_alphabetic);
        let word = one && matches!(w, "a" | "i");
        match out.last_mut() {
            Some(l) if one && letters && !word => l.push_str(w),
            _ => out.push(w.to_string()),
        }
        letters = one && !word;
    }
    out
}

/// The words without hesitation and politeness.
fn core(text: &str) -> Vec<String> {
    words(text)
        .into_iter()
        .filter(|w| !FILL.contains(&w.as_str()))
        .collect()
}

fn number(w: &str) -> Option<usize> {
    const N: &[&str] = &[
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    N.iter()
        .position(|n| *n == w)
        .map(|i| i + 1)
        .or_else(|| w.parse().ok().filter(|n| (1..=20).contains(n)))
}

/// "Switch to dark", "go to Appearance and switch it back to light": the look of the computer that
/// the last part of a request asks for (true is dark). The words say which only in the settings
/// app, elsewhere a page or an app can have a dark look of its own.
pub(super) fn asks_dark_or_light(text: &str) -> Option<bool> {
    let all = words(text);
    let from = all
        .iter()
        .rposition(|x| x == "and" || x == "then")
        .map_or(0, |i| i + 1);
    let part: Vec<&String> = all[from..]
        .iter()
        .filter(|w| !FILL.contains(&w.as_str()))
        .collect();
    let acts = part.first().is_some_and(|x| {
        matches!(
            x.as_str(),
            "switch" | "change" | "turn" | "set" | "put" | "make" | "go" | "pick" | "choose"
        )
    });
    let mut look = None;
    for x in part.iter().skip(1) {
        match x.as_str() {
            "dark" | "light" if look.is_none() => look = Some(x.as_str() == "dark"),
            "it" | "that" | "everything" | "screen" | "mac" | "computer" | "back" | "to"
            | "over" | "into" | "mode" | "theme" | "appearance" | "one" | "again" | "the"
            | "now" => {}
            _ => return None,
        }
    }
    look.filter(|_| acts)
}

/// What a request wants closed when it is no tab, window or app by its words: "I asked you to
/// close the assistant which you opened right now" is the assistant.
fn closes_a_panel(text: &str) -> Option<Vec<String>> {
    let w = words(text);
    let at = w
        .iter()
        .position(|x| matches!(x.as_str(), "close" | "dismiss"))?;
    let name: Vec<String> = w[at + 1..]
        .iter()
        .skip_while(|x| matches!(x.as_str(), "the" | "this" | "that" | "my"))
        .take_while(|x| {
            !matches!(
                x.as_str(),
                "which"
                    | "that"
                    | "at"
                    | "on"
                    | "in"
                    | "please"
                    | "now"
                    | "you"
                    | "and"
                    | "then"
                    | "with"
                    | "for"
            )
        })
        .cloned()
        .collect();
    let other = name.iter().any(|x| {
        matches!(
            x.as_str(),
            "tab" | "tabs" | "window" | "windows" | "app" | "it" | "all" | "everything" | "one"
        )
    });
    ((1..=3).contains(&name.len()) && !other).then_some(name)
}

/// The button that closes a panel: "Close assistant", "Close the side panel".
fn close_button(name: &[String], els: &[nf_screen::Element]) -> Option<String> {
    let mut hits = els.iter().filter(|e| {
        let l = words(&e.label);
        e.enabled
            && e.role == "Button"
            && l.first().is_some_and(|x| x == "close" || x == "dismiss")
            && l[1..]
                .iter()
                .filter(|x| !matches!(x.as_str(), "the" | "this"))
                .eq(name.iter())
    });
    let one = hits.next()?;
    hits.next().is_none().then(|| one.r#ref.clone())
}

/// The look a text is given with a key: "make it bold", "select all of it and underline it".
struct Style {
    /// All of the text is marked first.
    all: bool,
    /// The keys: b, i, u.
    keys: Vec<&'static str>,
}

/// A request that is wholly about the look of a text. `None` when it says anything else.
fn style(text: &str) -> Option<Style> {
    const AROUND: &[&str] = &[
        "make",
        "turn",
        "set",
        "format",
        "put",
        "it",
        "this",
        "that",
        "them",
        "all",
        "of",
        "the",
        "text",
        "words",
        "selection",
        "selected",
        "whole",
        "thing",
        "in",
        "and",
        "then",
        "also",
        "too",
        "now",
        "please",
        "everything",
        "as",
        "to",
        "both",
    ];
    let w: Vec<String> = core(text)
        .into_iter()
        .map(|w| w.trim_end_matches("'s").to_string())
        .collect();
    let mut keys: Vec<&'static str> = Vec::new();
    let mut acts = false;
    let mut all = false;
    for (i, x) in w.iter().enumerate() {
        let key = match x.as_str() {
            "bold" | "bolden" => "b",
            "italic" | "italics" | "italicize" | "italicise" => "i",
            "underline" | "underlined" => "u",
            "select" | "highlight" | "mark" => {
                // "Select it and make it bold" marks what is there: all of it.
                if i != 0 || w.len() < 3 {
                    return None;
                }
                all = true;
                continue;
            }
            x if AROUND.contains(&x) => {
                acts |= matches!(x, "make" | "turn" | "set" | "format" | "put");
                continue;
            }
            _ => return None,
        };
        acts |= i == 0
            || matches!(
                x.as_str(),
                "italicize" | "italicise" | "bolden" | "underline"
            );
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    // "Make all of it bold", "underline everything", "the whole thing".
    all |= w
        .iter()
        .any(|x| matches!(x.as_str(), "all" | "whole" | "everything"));
    (acts && !keys.is_empty() && w.len() > 1).then_some(Style { all, keys })
}

/// Whether the text in front can be given a look: the app has a Format menu, or its bar a button
/// for it.
fn takes_a_style(menus: &[Vec<String>], els: &[nf_screen::Element]) -> bool {
    menus
        .iter()
        .any(|p| p.first().is_some_and(|t| t.eq_ignore_ascii_case("format")))
        || style_button("b", els).is_some()
}

/// The button of a look in the bar of an editor: "bold", "Bold (\u{2318}B)".
fn style_button<'a>(key: &str, els: &'a [nf_screen::Element]) -> Option<&'a nf_screen::Element> {
    let name = match key {
        "b" => "bold",
        "i" => "italic",
        _ => "underline",
    };
    els.iter().find(|e| {
        matches!(
            e.role.as_str(),
            "Button" | "CheckBox" | "RadioButton" | "MenuButton"
        ) && words(&e.label).first().is_some_and(|w| w == name)
            && words(&e.label).len() <= 3
    })
}

/// The dot of the window in front that was meant: "click on minimize", "the yellow dot at the
/// top left", "press the green button of the window".
fn window_dot(text: &str) -> Option<ToolCall> {
    let w = words(text);
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    if w.len() > 22
        || has(&[
            "tab", "tabs", "profile", "card", "link", "page", "picture", "video",
        ])
    {
        return None;
    }
    let presses = has(&["click", "press", "hit", "tap", "use"]);
    let dot = has(&["dot", "dots", "light", "lights", "circle"]) && !has(&["mode"]);
    let corner = has(&["window"]) || (has(&["left"]) && has(&["top", "corner"]));
    let button = has(&["button"]) && corner;
    let call = |t: &str| Some(ToolCall::new(t, json!({})));
    // "Click on minimize" with nothing named after it: the dot, not something called that.
    let small = has(&["minimize", "minimise", "minimized"]);
    if presses && small {
        let rest: Vec<String> = core(text)
            .into_iter()
            .filter(|x| {
                !matches!(
                    x.as_str(),
                    "click"
                        | "press"
                        | "hit"
                        | "tap"
                        | "use"
                        | "on"
                        | "minimize"
                        | "minimise"
                        | "minimized"
                        | "button"
                        | "dot"
                        | "yellow"
                        | "left"
                        | "side"
                        | "top"
                        | "corner"
                        | "window"
                        | "at"
                        | "in"
                        | "of"
                        | "it"
                        | "light"
                        | "circle"
                )
            })
            .collect();
        return rest.is_empty().then(|| call("window_minimize")).flatten();
    }
    if !(dot || button) || !(presses || has(&["close", "minimize", "make"])) {
        return None;
    }
    if has(&["yellow", "orange", "amber"]) {
        return call("window_minimize");
    }
    if has(&["green"]) {
        return call("window_maximize");
    }
    if has(&["red"]) {
        return call("window_close");
    }
    None
}

/// "Press command plus shift plus T twice".
fn chord(text: &str, mac: bool) -> Option<Vec<ToolCall>> {
    let w = words(text);
    let modifier = |x: &str| match x {
        "command" | "cmd" => Some(if mac { "cmd" } else { "ctrl" }),
        "control" | "ctrl" => Some("ctrl"),
        "option" | "alt" => Some("alt"),
        "shift" => Some("shift"),
        _ => None,
    };
    let start = w.iter().position(|x| modifier(x).is_some())?;
    let pressed = w[..start]
        .iter()
        .any(|x| matches!(x.as_str(), "press" | "hit" | "push" | "do" | "use" | "type"))
        // "Place control plus C": "press", misheard.
        || start.checked_sub(1).is_some_and(|i| w[i] == "place")
        // "Close this program by hitting control plus C."
        || w[..start]
            .windows(2)
            .any(|p| p[0] == "by" && matches!(p[1].as_str(), "hitting" | "pressing" | "using"))
            && w.len() <= 20;
    if !pressed && start > 3 {
        return None;
    }
    let mut keys: Vec<String> = Vec::new();
    let mut end = start;
    for (i, x) in w.iter().enumerate().skip(start) {
        if let Some(m) = modifier(x) {
            if !keys.iter().any(|k| k == m) {
                keys.push(m.to_string());
            }
        } else if matches!(
            x.as_str(),
            "plus"
                | "and"
                | "then"
                | "the"
                | "button"
                | "buttons"
                | "key"
                | "keys"
                | "letter"
                | "uh"
                | "um"
        ) {
            continue;
        } else {
            let key = match x.as_str() {
                "enter" | "return" => "enter".to_string(),
                "escape" | "esc" => "escape".to_string(),
                "delete" | "backspace" | "tab" | "space" | "left" | "right" | "up" | "down" => {
                    x.clone()
                }
                k if k.chars().count() == 1 => k.to_string(),
                // "a" and "tea" for letters are left to the planner.
                _ => return None,
            };
            keys.push(key);
            end = i + 1;
            break;
        }
    }
    if end == start {
        return None;
    }
    let times = match w[end..].iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["twice", ..] => 2,
        ["thrice", ..] => 3,
        [n, "times", ..] => number(n).filter(|n| *n <= 10)?,
        _ => 1,
    };
    let c = ToolCall::new("ui_key", json!({ "chord": keys.join("+") }));
    Some(vec![c; times])
}

/// How many tabs, and the index of the end they are closed from: "the rightmost two tabs".
fn tabs_to_close(text: &str) -> Option<(usize, i64)> {
    let w = words(text);
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    let pair = |a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    if !has(&["close", "shut"]) || !has(&["tabs", "tab"]) || has(&["except", "but", "other", "all"])
    {
        return None;
    }
    let n = w
        .iter()
        .find_map(|x| number(x).filter(|n| (2..=10).contains(n)))?;
    if has(&["leftmost", "first"]) || pair("left", "most") {
        return Some((n, 1));
    }
    (has(&["rightmost", "last", "latest", "newest", "recent"]) || pair("right", "most"))
        .then_some((n, -1))
}

/// The tabs named to be closed: "close the open router tab and the new tab besides it". Each name
/// without "tab" and what stands around it.
fn tabs_named(text: &str) -> Option<Vec<String>> {
    let w = words(text);
    let at = w.iter().position(|x| x == "close" || x == "shut")?;
    let rest = &w[at + 1..];
    if !rest.iter().any(|x| x == "tab" || x == "tabs") || rest.len() > 16 {
        return None;
    }
    // A second sentence with an act of its own is not a name.
    let end = rest
        .windows(2)
        .position(|p| {
            p[0] == "and"
                && matches!(
                    p[1].as_str(),
                    "go" | "switch" | "click" | "search" | "type" | "scroll"
                )
        })
        .unwrap_or(rest.len());
    let mut names: Vec<String> = Vec::new();
    for part in rest[..end].split(|x| x == "and") {
        let Some(t) = part.iter().rposition(|x| x == "tab" || x == "tabs") else {
            continue;
        };
        let name: Vec<&str> = part[..t]
            .iter()
            .map(String::as_str)
            .filter(|x| {
                !matches!(
                    *x,
                    "the" | "a" | "uh" | "um" | "this" | "that" | "my" | "please" | "your" | "one"
                )
            })
            .collect();
        let vague = name.iter().any(|x| {
            number(x).is_some()
                || matches!(
                    *x,
                    "current"
                        | "last"
                        | "first"
                        | "next"
                        | "previous"
                        | "other"
                        | "all"
                        | "both"
                        | "second"
                        | "third"
                        | "left"
                        | "right"
                        | "leftmost"
                        | "rightmost"
                        | "same"
                )
        });
        if vague {
            return None;
        }
        if !name.is_empty() {
            names.push(name.concat());
        }
    }
    (!names.is_empty() && names.iter().all(|n| n.len() > 2)).then_some(names)
}

/// "Close the GitHub one", also as it is heard ("close the get up once"): a tab by its name.
fn the_one_named(text: &str) -> Option<String> {
    let w = core(text);
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    let ["close" | "shut", name @ .., "one" | "once" | "ones"] = w.as_slice() else {
        return None;
    };
    let vague = name.iter().any(|x| {
        number(x).is_some()
            || matches!(
                *x,
                "first"
                    | "last"
                    | "second"
                    | "third"
                    | "next"
                    | "other"
                    | "previous"
                    | "left"
                    | "right"
                    | "top"
                    | "bottom"
                    | "new"
                    | "current"
                    | "same"
            )
    });
    (!name.is_empty() && name.len() <= 3 && !vague).then(|| name.concat())
}

/// The sound of a name with voiced and unvoiced letters as one: "get up" and "github".
fn rough_sound(s: &str) -> String {
    nf_fuzzy::sound_key(s)
        .chars()
        .map(|c| match c {
            'e' => 'i',
            'o' => 'u',
            'p' => 'b',
            'd' => 't',
            'g' => 'k',
            'v' => 'f',
            'j' => 's',
            c => c,
        })
        .collect()
}

/// The one tab whose site or a word of its title sounds like `heard`.
fn tab_by_sound(heard: &str, tabs: &[nf_context::TabEntry]) -> Option<u32> {
    let h = rough_sound(heard);
    if h.chars().count() < 4 {
        return None;
    }
    let fits: Vec<&nf_context::TabEntry> = tabs
        .iter()
        .filter(|t| {
            let host = t
                .url
                .split("://")
                .nth(1)
                .and_then(|u| u.split('/').next())
                .map(|h| h.trim_start_matches("www.").split('.').next().unwrap_or(""))
                .unwrap_or("")
                .to_string();
            words(&t.title)
                .into_iter()
                .chain([host])
                .any(|x| x.chars().count() > 3 && alike(&h, &rough_sound(&x)) >= 0.8)
        })
        .collect();
    match fits.as_slice() {
        [one] => Some(one.index),
        many => many.iter().find(|t| t.active).map(|t| t.index),
    }
}

/// What of the menu bar was meant, when nothing on the screen is called so: the Apple menu, a
/// status icon, the notifications.
enum TopBar {
    Apple,
    Icon(&'static str),
}

fn top_bar(text: &str) -> Option<TopBar> {
    let w = core(text);
    if w.len() > 12 {
        return None;
    }
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    let press = has(&["click", "press", "tap", "hit"]);
    let opens = press || has(&["open", "show"]);
    let top = has(&["top", "corner"]) || has(&["bar"]) && has(&["menu"]);
    // "Apple logo" is also heard as "apple lower".
    let mark = has(&[
        "logo", "icon", "symbol", "button", "lower", "local", "logan", "sign",
    ]);
    if opens && has(&["apple"]) && (mark || top) && !has(&["music", "tv", "id", "store", "pay"]) {
        return Some(TopBar::Apple);
    }
    if press || opens && top {
        let joined = format!(" {} ", w.join(" "));
        for (id, names) in [
            ("wifi", &[" wifi ", " wi fi ", " wi-fi "][..]),
            ("bluetooth", &[" bluetooth "][..]),
            ("battery", &[" battery "][..]),
        ] {
            if names.iter().any(|n| joined.contains(n)) && !has(&["settings", "setting"]) {
                return Some(TopBar::Icon(id));
            }
        }
    }
    let mine = has(&["mine"]) || words(text).iter().any(|x| x == "my");
    (opens && has(&["notifications"]) && (mine || top) && !has(&["settings", "turn"]))
        .then_some(TopBar::Icon("clock"))
}

/// "Type hello world in the address bar", "... in the top search bar": the words for the bar of the
/// browser itself, which a shortcut finds and a guess among the boxes does not.
fn typed_at_the_top(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches(['.', '!', '?']);
    let low = t.to_lowercase();
    let at = low.find("type ")?;
    let lead = &low[..at];
    if !lead.split_whitespace().all(|w| {
        matches!(
            w.trim_matches(','),
            "please" | "can" | "could" | "you" | "okay" | "uh" | "um" | "now" | "so" | "and"
        )
    }) {
        return None;
    }
    // "Type emperor penguin at the top": where, not what.
    if let Some(cut) = [" up at the top", " at the top"]
        .iter()
        .find_map(|e| low.strip_suffix(e))
        .filter(|rest| ![" bar", " field", " box"].iter().any(|b| rest.ends_with(b)))
        .map(str::len)
    {
        let what = t.get(at + 5..cut)?.trim();
        return (!what.is_empty()).then(|| what.to_string());
    }
    let (cut, bar) = [" in the ", " into the ", " in ", " on the "]
        .iter()
        .filter_map(|p| low.rfind(p).map(|i| (i, &low[i + p.len()..])))
        .max_by_key(|(i, _)| *i)?;
    let bar = bar.trim().trim_start_matches("the ");
    let named = matches!(
        bar,
        "address bar"
            | "url bar"
            | "top search bar"
            | "top bar"
            | "address field"
            | "smart search field"
            | "search bar at the top"
            | "bar at the top"
            | "address bar at the top"
    );
    // Lengths stay the same for the words that matter, so the cut fits the text as it was said.
    let what = t.get(at + 5..cut)?.trim();
    (named && !what.is_empty()).then(|| what.to_string())
}

/// "Open a new term", "open a new tap": a new tab, as it is often heard.
fn opens_a_misheard_tab(text: &str) -> bool {
    let w = core(text);
    let w: Vec<&str> = w.iter().map(String::as_str).filter(|x| *x != "a").collect();
    matches!(
        w.as_slice(),
        [
            "open" | "make" | "create" | "start",
            "new",
            "term" | "tap" | "tabs" | "tub" | "dab" | "tam" | "tag" | "tan"
        ]
    )
}

/// "Yeah, please close them", "close both of them": tabs that were named just before.
fn names_no_tab(text: &str) -> bool {
    let w = core(text);
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    w.first().is_some_and(|x| *x == "close" || *x == "shut")
        && w.len() > 1
        && w[1..].iter().all(|x| {
            matches!(
                *x,
                "them" | "both" | "all" | "of" | "those" | "two" | "tabs"
            )
        })
        && w[1..]
            .iter()
            .any(|x| matches!(*x, "them" | "both" | "those"))
}

/// The positions of the named tabs, last first, so that closing one does not move the others.
/// `None` when a name fits no tab or several.
fn tab_places(names: &[String], tabs: &[nf_context::TabEntry]) -> Option<Vec<u32>> {
    let squash = |s: &str| -> String {
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    let mut out: Vec<u32> = Vec::new();
    for n in names {
        let fits: Vec<&nf_context::TabEntry> = tabs
            .iter()
            .filter(|t| !out.contains(&t.index))
            .filter(|t| {
                let title = squash(&t.title);
                if n == "new" {
                    return title.starts_with("newtab") || title == "startpage" || title.is_empty();
                }
                title.contains(n.as_str()) || squash(&t.url).contains(n.as_str())
            })
            .collect();
        // The one in front, when several carry the name.
        let one = match fits.as_slice() {
            [one] => one,
            many => many.iter().find(|t| t.active)?,
        };
        out.push(one.index);
    }
    out.sort_unstable_by(|a, b| b.cmp(a));
    Some(out)
}

/// "Open Comet browser and a new tab": the app, then a tab in it.
fn app_and_new_tab(text: &str) -> Option<String> {
    let w = core(text);
    let at = w.iter().position(|x| x == "open" || x == "launch")?;
    let rest: Vec<&str> = w[at + 1..].iter().map(String::as_str).collect();
    let name = rest.strip_suffix(["new", "tab"].as_slice())?;
    let name: Vec<&str> = name.iter().copied().filter(|x| *x != "browser").collect();
    (at <= 1 && !name.is_empty() && name.len() <= 3 && !name.contains(&"new"))
        .then(|| name.join(" "))
}

/// Rules that did all of a request: what was counted, answered or named was done, and nothing is
/// left for a look at the screen to add.
pub(super) fn is_whole(rule: &str) -> bool {
    matches!(
        rule,
        "own.style"
            | "own.tab_and_search"
            | "own.account"
            | "own.nth_in_dock"
            | "own.bookmark"
            | "own.answered"
            | "own.dark_or_light"
            | "own.close_button"
            | "own.counted"
            | "own.up_a_level"
            | "own.new_tab_at"
            | "own.beside"
            | "own.page_turn"
            | "own.buttons"
            | "own.more_of_it"
            | "own.named_here"
            | "own.reopen"
            | "own.close_too"
            | "own.same_key"
            | "own.computer_search"
            | "own.pointer"
            | "own.tab_named"
            | "own.player_sound"
            | "own.minimize"
    )
}

/// "Open another tab and search for lighthouses": what is searched for in the new tab.
fn tab_and_search(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches(['.', '!', '?']);
    let low = t.to_lowercase();
    let w = core(&low);
    let opens = w
        .first()
        .is_some_and(|x| matches!(x.as_str(), "open" | "make" | "create" | "start"))
        && w.iter().take(5).any(|x| x == "tab")
        && w.iter()
            .take(4)
            .any(|x| matches!(x.as_str(), "new" | "another" | "tab"));
    if !opens {
        return None;
    }
    let after = low.find(" tab")? + 4;
    let rest = low.get(after..)?;
    let cut = [
        " search for ",
        " search up ",
        " look up ",
        " google for ",
        " google ",
        " search ",
    ]
    .iter()
    .filter_map(|p| rest.find(p).map(|i| (i, i + p.len())))
    .min_by_key(|(i, end)| (*i, std::cmp::Reverse(*end)))?;
    // Only "and then" stands between the tab and the search.
    let between = words(&rest[..cut.0]);
    if !between.iter().all(|x| {
        matches!(
            x.as_str(),
            "and" | "then" | "uh" | "um" | "also" | "just" | "please"
        )
    }) {
        return None;
    }
    let what = t.get(after + cut.1..).unwrap_or("").trim();
    let what = what
        .strip_prefix("uh ")
        .or_else(|| what.strip_prefix("um "))
        .unwrap_or(what);
    let more = words(what).windows(2).any(|p| {
        p[0] == "and" && matches!(p[1].as_str(), "open" | "click" | "select" | "play" | "then")
    });
    (!what.is_empty() && !more).then(|| what.to_string())
}

/// "My profile", "my account": the button for the user's own account at the top right of a page,
/// never the profile of somebody else.
fn own_account(text: &str, els: &[nf_screen::Element]) -> Option<String> {
    let w = words(text);
    let mine = w.windows(2).any(|p| {
        p[0] == "my" && matches!(p[1].as_str(), "profile" | "profiles" | "account" | "avatar")
    });
    let acts = w.iter().any(|x| {
        matches!(
            x.as_str(),
            "click" | "open" | "select" | "press" | "tap" | "hit" | "show" | "go"
        )
    });
    if !mine || !acts {
        return None;
    }
    let area = els
        .iter()
        .find(|e| e.role == "WebArea")
        .or_else(|| els.iter().find(|e| e.role == "Window"))?
        .frame?;
    let mut hits: Vec<&nf_screen::Element> = els
        .iter()
        .filter(|e| {
            matches!(
                e.role.as_str(),
                "Button" | "PopUpButton" | "MenuButton" | "Link" | "Image"
            ) && e.enabled
        })
        .filter(|e| {
            e.frame.is_some_and(|f| {
                f.1 >= area.1 - 2
                    && f.1 < area.1 + 130
                    && f.0 + f.2 / 2 > area.0 + area.2 * 3 / 5
                    && f.2 < 260
            })
        })
        .filter(|e| {
            let l = words(&e.label);
            l.len() <= 6
                && !e.label.contains('@')
                && l.iter()
                    .any(|x| matches!(x.as_str(), "account" | "profile" | "avatar" | "user" | "me"))
        })
        .collect();
    hits.sort_by_key(|e| {
        (
            !matches!(e.role.as_str(), "PopUpButton" | "MenuButton"),
            e.frame.map_or(0, |f| -f.0),
        )
    });
    hits.first().map(|e| e.r#ref.clone())
}

/// "I had said two tabs", when fewer were closed.
fn count_put_right(text: &str, last: &[ToolCall]) -> Option<Vec<ToolCall>> {
    let w = words(text);
    let says = w
        .iter()
        .any(|x| matches!(x.as_str(), "said" | "asked" | "told" | "meant" | "only"));
    let n = w.iter().find_map(|x| number(x).filter(|n| *n >= 2))?;
    let closed: Vec<&ToolCall> = last
        .iter()
        .filter(|c| c.name == "browser_tab_close")
        .collect();
    let again = *closed.last()?;
    let tabs = w.iter().any(|x| x == "tabs" || x == "tab");
    (says && tabs && closed.len() == last.len() && closed.len() < n)
        .then(|| vec![again.clone(); n - closed.len()])
}

/// Whether the words ask for the agent's own last act to be taken back. A bare "undo" or "undo
/// that" is only that after an act the undo key does not reach.
fn asks_back(text: &str) -> bool {
    let w = core(text);
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    if w.len() > 14 {
        return false;
    }
    let undo = has(&["undo", "revert"]);
    let back = has(&["recover", "reopen", "restore", "recovered"])
        || w.windows(2).any(|p| {
            (p[0] == "bring" || p[0] == "get" || p[0] == "want" || p[0] == "open")
                && (p[1] == "back" || p[1] == "them" || p[1] == "tabs" || p[1] == "it")
        }) && has(&["back", "again"]);
    let what = has(&[
        "it", "action", "actions", "last", "did", "your", "what", "closed", "tab", "tabs", "them",
        "both", "thing", "step",
    ]);
    // Text and drawing have an undo of their own.
    let own = has(&[
        "typing", "text", "word", "words", "sentence", "drawing", "stroke",
    ]);
    (undo && !own && (what || w.len() <= 2)) || (back && what)
}

/// Whether the act closed or put away something that can come back.
fn puts_away(c: &ToolCall) -> bool {
    matches!(
        c.name.as_str(),
        "browser_tab_close"
            | "window_minimize"
            | "window_close"
            | "app_hide"
            | "app_quit"
            | "dock_remove"
            | "menu_select"
    )
}

/// The calls that take back `c`. `None` when nothing does.
fn inverse(c: &ToolCall, mac: bool) -> Option<Vec<ToolCall>> {
    let one = |n: &str, a: Value| Some(vec![ToolCall::new(n, a)]);
    let m = if mac { "cmd" } else { "ctrl" };
    let key = |k: String| one("ui_key", json!({ "chord": k }));
    let s = |k: &str| c.arguments.get(k).and_then(Value::as_str);
    match c.name.as_str() {
        "browser_tab_close" => key(format!("{m}+shift+t")),
        "browser_tab_new" => one("browser_tab_close", json!({})),
        "browser_open_url" => key(if mac {
            "cmd+[".into()
        } else {
            "alt+left".into()
        }),
        "browser_tab_switch" => None,
        "window_minimize" | "app_hide" => {
            s("app").and_then(|a| one("app_open", json!({ "app": a })))
        }
        "app_quit" => one("app_open", json!({ "app": s("app")? })),
        "app_open" | "app_focus" => one("app_hide", json!({ "app": s("app")? })),
        "display_set_dark_mode" => {
            let on = c.arguments.get("enabled").and_then(Value::as_bool)?;
            one("display_set_dark_mode", json!({ "enabled": !on }))
        }
        "audio_change_volume" => {
            let d = c.arguments.get("delta").and_then(Value::as_i64)?;
            one("audio_change_volume", json!({ "delta": -d }))
        }
        "ui_scroll" => {
            let dy = c.arguments.get("dy").and_then(Value::as_i64)?;
            one("ui_scroll", json!({ "dy": -dy }))
        }
        "media_play_pause" => one("media_play_pause", json!({})),
        "media_next" => one("media_previous", json!({})),
        "menu_select"
            if c.arguments
                .get("path")
                .and_then(Value::as_array)
                .and_then(|p| p.last()?.as_str())
                .is_some_and(|l| {
                    let l = l.to_lowercase();
                    l.contains("close tab") || l.contains("close window")
                }) =>
        {
            key(format!("{m}+shift+t"))
        }
        "ui_type" | "menu_select" => key(format!("{m}+z")),
        "ui_key"
            if s("chord").is_some_and(|c| {
                c.split_once('+')
                    .is_some_and(|(k, x)| k == m && matches!(x, "b" | "i" | "u"))
            }) =>
        {
            key(format!("{m}+z"))
        }
        "dock_remove" => one("dock_add", json!({ "app": s("app")? })),
        "dock_add" => one("dock_remove", json!({ "app": s("app")? })),
        _ => None,
    }
}

/// What taking back a turn runs: each act the other way round, the last one first. The acts that
/// have no way back are counted.
fn take_back(calls: &[ToolCall], mac: bool) -> (Vec<ToolCall>, usize) {
    // A new tab that was sent somewhere is closed, not led back.
    let new_tab = calls.iter().any(|c| c.name == "browser_tab_new");
    let mut out = Vec::new();
    let mut lost = 0;
    for c in calls.iter().rev() {
        if new_tab && c.name == "browser_open_url" {
            continue;
        }
        match inverse(c, mac) {
            Some(v) => out.extend(v),
            None => lost += 1,
        }
    }
    (out, lost)
}

/// The app a request brings to the front, without what stood around its name: "open uh VS Code
/// again", "switch to V S code", "active the chrome tab". The name, and whether "tab" was said.
fn app_words(text: &str) -> Option<(String, bool)> {
    let w = core(text);
    let at = w.iter().position(|x| {
        matches!(
            x.as_str(),
            "open"
                | "launch"
                | "switch"
                | "go"
                | "activate"
                | "active"
                | "focus"
                | "bring"
                | "show"
        )
    })?;
    // Talk before the verb means the name may be about something else.
    if at > 1 {
        return None;
    }
    let mut rest: Vec<&str> = w[at + 1..].iter().map(String::as_str).collect();
    while rest
        .first()
        .is_some_and(|x| matches!(*x, "up" | "back" | "over" | "on" | "forward"))
    {
        rest.remove(0);
    }
    let mut tab = false;
    while let Some(l) = rest.last() {
        match *l {
            "tab" => tab = true,
            "window" | "app" | "application" | "again" | "back" | "first" | "browser" | "up" => {}
            _ => break,
        }
        rest.pop();
    }
    (!rest.is_empty() && rest.len() <= 3).then(|| (rest.join(" "), tab))
}

/// Edits between two words over the longer one's length, as likeness from 0 to 1.
fn alike(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = prev + usize::from(x != y);
            prev = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(prev + 1);
        }
    }
    1.0 - row[b.len()] as f64 / a.len().max(b.len()).max(1) as f64
}

/// "Minimize the germinal": the running app that sounds like the one word that was heard.
fn misheard_app(text: &str, running: &[String]) -> Option<ToolCall> {
    let w = core(text);
    let [verb, name] = w.as_slice() else {
        return None;
    };
    let tool = match verb.as_str() {
        "minimize" | "minimise" => "window_minimize",
        "open" => "app_open",
        _ => return None,
    };
    let mut near: Vec<(f64, &String)> = running
        .iter()
        .map(|r| (alike(name, &r.to_lowercase()), r))
        .filter(|(v, _)| *v >= 0.8 && *v < 1.0 && name.len() >= 6)
        .collect();
    near.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (_, app) = near.first()?;
    Some(ToolCall::new(tool, json!({ "app": app })))
}

/// "Even more", "a little lower", "again" right after the sound, the light or the size was changed:
/// the same change once more, the way that is said.
fn more_of_it(text: &str, last: &ToolCall) -> Option<ToolCall> {
    let w: Vec<String> = words(text)
        .into_iter()
        .filter(|x| {
            !matches!(
                x.as_str(),
                "uh" | "um"
                    | "please"
                    | "yeah"
                    | "yes"
                    | "okay"
                    | "ok"
                    | "could"
                    | "can"
                    | "you"
                    | "and"
                    | "no"
                    | "a"
                    | "make"
                    | "it"
                    | "turn"
                    | "still"
                    | "some"
                    | "just"
                    | "then"
                    | "now"
                    | "much"
                    | "that"
                    | "go"
                    | "the"
                    | "lot"
                    | "bring"
                    | "put"
            )
        })
        .collect();
    let light = last.name == "display_change_brightness";
    let mut way = 0;
    let mut little = false;
    let mut said = false;
    for x in &w {
        match x.as_str() {
            "more" | "again" | "further" | "another" => said = true,
            "even" | "once" | "keep" | "going" | "time" | "one" => {}
            "little" | "bit" | "slightly" | "tad" => little = true,
            "lower" | "down" | "less" => way = -1,
            "higher" | "up" => way = 1,
            "louder" if !light => way = 1,
            "quieter" | "softer" if !light => way = -1,
            "brighter" if light => way = 1,
            "dimmer" | "darker" if light => way = -1,
            _ => return None,
        }
    }
    if !said && way == 0 {
        return None;
    }
    match last.name.as_str() {
        "audio_change_volume" | "display_change_brightness" => {
            let by = last.arguments.get("delta")?.as_i64()?;
            let by = if way == 0 { by } else { by.abs() * way };
            let by = if little && by.abs() > 5 { by / 2 } else { by };
            let mut c = last.clone();
            c.arguments["delta"] = json!(by);
            Some(c)
        }
        // Larger and smaller on the page.
        "ui_key" if way == 0 => {
            let k = last.arguments.get("chord")?.as_str()?;
            matches!(
                k,
                "cmd+=" | "cmd+-" | "cmd++" | "ctrl+=" | "ctrl+-" | "ctrl++"
            )
            .then(|| last.clone())
        }
        _ => None,
    }
}

/// One or two sounds that ask for nothing.
fn is_noise(text: &str) -> bool {
    let w = words(text);
    w.len() <= 2
        && !w.is_empty()
        && w.iter().all(|x| {
            matches!(
                x.as_str(),
                "oh" | "ooh"
                    | "wow"
                    | "yo"
                    | "a"
                    | "ay"
                    | "think"
                    | "huh"
                    | "hm"
                    | "hmm"
                    | "oops"
                    | "ouch"
                    | "whoa"
                    | "damn"
                    | "ah"
                    | "aha"
            )
        })
}

/// "Hold on.", "wait a second", "just a moment": nothing is to be done yet.
fn asks_for_a_moment(text: &str) -> bool {
    let w = words(text);
    let mut rest: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .filter(|x| {
            !matches!(
                *x,
                "uh" | "um" | "okay" | "ok" | "oh" | "no" | "please" | "just" | "for"
            )
        })
        .collect();
    let mut held = false;
    // "Hang on, hang on."
    while let ["hold" | "hang", "on", after @ ..]
    | ["wait", after @ ..]
    | ["give", "me", after @ ..] = rest.as_slice()
    {
        held |= rest[0] != "give";
        rest = after.to_vec();
    }
    match rest.as_slice() {
        [] => held,
        ["a" | "one", "second" | "sec" | "moment" | "minute"] => true,
        _ => false,
    }
}

/// "Scroll down until I say stop", "keep scrolling": the direction, down unless up was said.
pub(super) fn scrolls_on(text: &str) -> Option<i64> {
    let w = words(text);
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    if !has(&["scroll", "scrolling"]) || has(&["didn't", "didnt", "not", "don't", "why"]) {
        return None;
    }
    let on = has(&["until", "till", "continuously", "continuous", "nonstop"])
        || (has(&["keep"]) && has(&["scrolling"]));
    let end = has(&["bottom", "end", "see", "find", "reach"]);
    (on && !end).then(|| if has(&["up"]) { -1 } else { 1 })
}

impl Agent {
    /// Keep what ran, so that it can be taken back.
    pub(super) fn note_own_acts(&self, rep: &RequestReport) {
        let calls: Vec<ToolCall> = rep
            .calls
            .iter()
            .filter(|c| c.ok == Some(true) && !perception::is_read_tool(&c.tool))
            .map(|c| ToolCall::new(&c.tool, c.args.clone()))
            .collect();
        if calls.is_empty() || rep.rules.iter().any(|r| r == "own.undo") {
            return;
        }
        let mut g = self.own.0.lock().unwrap_or_else(|e| e.into_inner());
        g.push(Did {
            calls,
            at: Instant::now(),
        });
        let extra = g.len().saturating_sub(KEPT);
        g.drain(..extra);
    }

    /// What was done this short a while ago, oldest first.
    pub(super) fn own_acts_within(&self, within: Duration) -> Vec<ToolCall> {
        let g = self.own.0.lock().unwrap_or_else(|e| e.into_inner());
        g.iter()
            .filter(|d| d.at.elapsed() < within)
            .flat_map(|d| d.calls.iter().cloned())
            .collect()
    }

    /// Whether numbers are said: a row of buttons may be spelled.
    fn names_digits(text: &str) -> bool {
        let n = text
            .split(|c: char| c.is_whitespace() || c == '-')
            .filter(|w| {
                let w = w
                    .trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase();
                number(&w).is_some()
                    || w.starts_with(|c: char| c.is_ascii_digit())
                    || w.ends_with("teen")
                    || w.ends_with("ty")
            })
            .count();
        n >= 1 && words(text).len() <= 20
    }

    /// Whether something was done this short a while ago.
    pub(super) fn did_lately(&self, within: Duration) -> bool {
        let g = self.own.0.lock().unwrap_or_else(|e| e.into_inner());
        g.last().is_some_and(|d| d.at.elapsed() < within)
    }

    /// The last thing that was done, when it was done lately.
    pub(super) fn last_own_act(&self) -> Option<ToolCall> {
        let g = self.own.0.lock().unwrap_or_else(|e| e.into_inner());
        g.last()
            .filter(|d| d.at.elapsed() < TTL)
            .and_then(|d| d.calls.last().cloned())
    }

    /// What the words mean without a model, or `None` to go on as before.
    pub(super) async fn plain_sense(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        if !self.finish_requests || self.platform == Platform::Android {
            return None;
        }
        let mac = self.platform == Platform::MacOs;
        if is_noise(text) && !self.sal_pending() || asks_for_a_moment(text) {
            rep.rules.push("noise".into());
            return Some(Sense::Noise);
        }
        if let Some(q) = self.it_is_unsaid(text) {
            rep.rules.push("own.which_again".into());
            return Some(Sense::Say(q));
        }
        if let Some(c) = self.answers_which(text, cancel, rep).await {
            return Some(Sense::Calls(c));
        }
        if let Some(s) = self.plain_words(text, cancel, rep).await {
            return Some(s);
        }
        if let Some(c) = window_dot(text) {
            rep.rules.push("own.window_dot".into());
            return Some(Sense::Calls(vec![c]));
        }
        if let Some(c) = chord(text, mac) {
            rep.rules.push("own.chord".into());
            return Some(Sense::Calls(c));
        }
        let last = {
            let g = self.own.0.lock().unwrap_or_else(|e| e.into_inner());
            g.last()
                .filter(|d| d.at.elapsed() < TTL)
                .map(|d| d.calls.clone())
        };
        if let Some(c) = last.as_deref().and_then(|l| count_put_right(text, l)) {
            rep.rules.push("own.count".into());
            return Some(Sense::Calls(c));
        }
        if let Some(c) = last
            .as_deref()
            .and_then(|l| l.last())
            .filter(|_| self.did_lately(Duration::from_secs(90)))
            .and_then(|l| more_of_it(text, l))
        {
            rep.rules.push("own.more_of_it".into());
            return Some(Sense::Calls(vec![c]));
        }
        // "Seven plus eight equals" with a calculator in front. Read only when digits are named.
        // What is in front is asked now: a program that jumped forward a moment ago is not it.
        if Self::names_digits(text)
            && !nf_chains::observe::is_browser(
                &self.refresh_front(cancel).await.unwrap_or_default(),
            )
        {
            let said = finish::asking_part(text);
            let mut row = nf_screen::keypad::spelled(said, &self.fresh_screen(cancel, rep).await);
            // A calculator that was opened a moment ago has not all its keys yet, and "Equals"
            // alone is not what was asked for.
            for _ in 0..5 {
                if row.is_some()
                    || !self.just_opened()
                    || !nf_screen::keypad::is_a_row_of_keys(said)
                    || cancel.is_cancelled()
                {
                    break;
                }
                Self::nap(Duration::from_millis(400), cancel).await;
                self.px.bump();
                row = nf_screen::keypad::spelled(said, &self.fresh_screen(cancel, rep).await);
            }
            if let Some(v) = row {
                rep.rules.push("own.buttons".into());
                return Some(Sense::Calls(
                    v.into_iter()
                        .map(|r| ToolCall::new("ui_click", json!({ "ref": r })))
                        .collect(),
                ));
            }
        }
        if let Some((n, end)) = tabs_to_close(text) {
            rep.rules.push("own.tabs".into());
            let c = ToolCall::new("browser_tab_close", json!({ "index": end }));
            return Some(Sense::Calls(vec![c; n]));
        }
        // "Restore it" means what was closed or put away. After a scroll there is no such thing.
        let undoes = core(text)
            .iter()
            .any(|x| matches!(x.as_str(), "undo" | "revert"));
        let last = last.filter(|l| undoes || l.last().is_some_and(puts_away));
        if let Some(l) = last.filter(|_| asks_back(text)) {
            // The undo key is right for what was typed last.
            let (calls, lost) = take_back(&l, mac);
            rep.rules.push("own.undo".into());
            self.own.0.lock().unwrap_or_else(|e| e.into_inner()).pop();
            if calls.is_empty() {
                // A press in an editor or a file window has the undo of that app; a page has none.
                let front = self.refresh_front(cancel).await.unwrap_or_default();
                if !front.is_empty() && !nf_chains::observe::is_browser(&front) {
                    let k = if mac { "cmd+z" } else { "ctrl+z" };
                    return Some(Sense::Calls(vec![ToolCall::new(
                        "ui_key",
                        json!({ "chord": k }),
                    )]));
                }
                return Some(Sense::Say(
                    "I can not take back the last thing I did by myself.".into(),
                ));
            }
            if lost > 0 {
                rep.rules.push("own.undo_partly".into());
            }
            return Some(Sense::Calls(calls));
        }
        if let Some(what) = tab_and_search(finish::asking_part(text)) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            let url = nf_screen::site_search_url("google", &what);
            if let (true, Some(url)) = (nf_chains::observe::is_browser(&front), url) {
                rep.rules.push("own.tab_and_search".into());
                return Some(Sense::Calls(vec![ToolCall::new(
                    "browser_tab_new",
                    json!({ "browser": front, "url": url }),
                )]));
            }
        }
        if words(text).iter().any(|w| w == "my") {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if nf_chains::observe::is_browser(&front) {
                let els = self.fresh_screen(cancel, rep).await;
                if let Some(r) = own_account(finish::asking_part(text), &els) {
                    rep.rules.push("own.account".into());
                    self.note_page(&els, &r);
                    return Some(Sense::Calls(vec![ToolCall::new(
                        "ui_click",
                        json!({ "ref": r }),
                    )]));
                }
            }
        }
        if let Some(name) = app_and_new_tab(text) {
            let apps = self.fast.resolver().apps().clone();
            if let Some(h) = apps
                .resolve(&name, false)
                .filter(|h| nf_chains::observe::is_browser(&h.name))
            {
                rep.rules.push("own.app_and_tab".into());
                return Some(Sense::Calls(vec![
                    ToolCall::new("app_open", json!({ "app": h.name })),
                    ToolCall::new("browser_tab_new", json!({ "browser": h.name })),
                ]));
            }
        }
        // "Yeah, please close them", after the tabs were named.
        let before = names_no_tab(text).then(|| self.previous_text()).flatten();
        if let Some(names) = tabs_named(before.as_deref().unwrap_or(text)) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if nf_chains::observe::is_browser(&front) {
                let tabs = self.tabs_of(&front, cancel).await.unwrap_or_default();
                if let Some(at) = tab_places(&names, &tabs) {
                    rep.rules.push("own.tabs_named".into());
                    return Some(Sense::Calls(
                        at.into_iter()
                            .map(|i| ToolCall::new("browser_tab_close", json!({ "index": i })))
                            .collect(),
                    ));
                }
            }
        }
        if let Some(name) = the_one_named(finish::asking_part(text)) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if nf_chains::observe::is_browser(&front) {
                let tabs = self.tabs_of(&front, cancel).await.unwrap_or_default();
                let at = tab_places(std::slice::from_ref(&name), &tabs)
                    .and_then(|v| v.first().copied())
                    .or_else(|| tab_by_sound(&name, &tabs));
                if let Some(i) = at {
                    rep.rules.push("own.tab_one".into());
                    return Some(Sense::Calls(vec![ToolCall::new(
                        "browser_tab_close",
                        json!({ "index": i }),
                    )]));
                }
            }
        }
        if let Some(what) = typed_at_the_top(text) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if nf_chains::observe::is_browser(&front) {
                rep.rules.push("own.address_bar".into());
                let key = if mac { "cmd+l" } else { "ctrl+l" };
                return Some(Sense::Calls(vec![
                    ToolCall::new("ui_key", json!({ "chord": key })),
                    ToolCall::new("ui_type", json!({ "text": what })),
                ]));
            }
        }
        if let Some(s) = self
            .returns_from_a_press(finish::asking_part(text), cancel, rep)
            .await
        {
            return Some(s);
        }
        if let Some(s) = self
            .turns_the_page(finish::asking_part(text), cancel, rep)
            .await
        {
            return Some(s);
        }
        if let Some(s) = self
            .nth_in_place(finish::asking_part(text), cancel, rep)
            .await
        {
            return Some(s);
        }
        if let Some(s) = self
            .counted_in_place(finish::asking_part(text), cancel, rep)
            .await
        {
            return Some(s);
        }
        if let Some(name) = closes_a_panel(finish::asking_part(text)) {
            let els = self.fresh_screen(cancel, rep).await;
            if let Some(r) = close_button(&name, &els) {
                rep.rules.push("own.close_button".into());
                return Some(Sense::Calls(vec![ToolCall::new(
                    "ui_click",
                    json!({ "ref": r }),
                )]));
            }
        }
        if let Some(dark) = asks_dark_or_light(finish::asking_part(text))
            .filter(|_| !words(text).iter().any(|w| w == "and" || w == "then"))
        {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if finish::is_settings(&front) {
                rep.rules.push("own.dark_or_light".into());
                return Some(Sense::Calls(vec![ToolCall::new(
                    "display_set_dark_mode",
                    json!({ "enabled": dark }),
                )]));
            }
        }
        if let Some(st) = style(finish::asking_part(text)) {
            let menus = self.app_menus(cancel).await;
            let els = if menus.is_empty() || !st.all {
                self.fresh_screen(cancel, rep).await
            } else {
                Vec::new()
            };
            if takes_a_style(&menus, &els) {
                rep.rules.push("own.style".into());
                let m = if mac { "cmd" } else { "ctrl" };
                let on = |k: &str| {
                    !st.all
                        && style_button(k, &els)
                            .is_some_and(|e| e.selected || e.checked || e.value == "1")
                };
                // The key takes a look away that is there already.
                let keys: Vec<&str> = st.keys.iter().copied().filter(|k| !on(k)).collect();
                if keys.is_empty() {
                    return Some(Sense::Say("It looks like that already.".into()));
                }
                return Some(Sense::Calls(
                    st.all
                        .then_some("a")
                        .into_iter()
                        .chain(keys)
                        .map(|k| ToolCall::new("ui_key", json!({ "chord": format!("{m}+{k}") })))
                        .collect(),
                ));
            }
        }
        if opens_a_misheard_tab(text) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if nf_chains::observe::is_browser(&front) {
                rep.rules.push("own.new_tab".into());
                return Some(Sense::Calls(vec![ToolCall::new(
                    "browser_tab_new",
                    json!({}),
                )]));
            }
        }
        if let Some(b) = top_bar(text).filter(|_| mac) {
            // Something of the page or window with that name comes first.
            let word = match b {
                TopBar::Apple => None,
                TopBar::Icon("wifi") => Some("wi-fi"),
                TopBar::Icon("clock") => Some("notifications"),
                TopBar::Icon(n) => Some(n),
            };
            let top = core(text).iter().any(|x| x == "top" || x == "corner");
            let shown = match word.filter(|_| !top) {
                Some(n) => self
                    .fresh_screen(cancel, rep)
                    .await
                    .iter()
                    .any(|e| e.is_actionable() && e.label.to_lowercase().contains(n)),
                None => false,
            };
            if !shown {
                rep.rules.push("own.top_bar".into());
                return Some(Sense::Calls(vec![match b {
                    TopBar::Apple => ToolCall::new("menu_select", json!({ "path": ["Apple"] })),
                    TopBar::Icon(i) => ToolCall::new("menubar_click", json!({ "item": i })),
                }]));
            }
        }
        let named = app_words(text);
        if named.is_none() && core(text).len() != 2 {
            return None;
        }
        self.refresh_front(cancel).await;
        let running = self
            .running_sig
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some((name, tab)) = named {
            let apps = self.fast.resolver().apps().clone();
            if let Some(h) = apps.resolve(&name, false) {
                // Some names start with a mark that is not seen.
                let seen = |r: &str| {
                    r.trim_matches(|c: char| !c.is_alphanumeric())
                        .to_lowercase()
                };
                let runs = running.iter().any(|r| seen(r) == seen(&h.name));
                // "Open my Preview", "open WhatsApp again": an app, running or not.
                let own = words(text)
                    .iter()
                    .any(|x| matches!(x.as_str(), "my" | "again" | "app"))
                    && words(text).iter().any(|x| x == "open" || x == "launch")
                    && !tab;
                // As it was said it is for the rules that know more; here only what they miss.
                let plain = self.fast.bare_app_open(text).is_some()
                    || self.fast.bare_app_switch(text).is_some();
                let shown = tab
                    && self.fresh_screen(cancel, rep).await.iter().any(|e| {
                        matches!(e.role.as_str(), "Tab" | "RadioButton" | "TabItem")
                            && e.label.trim().eq_ignore_ascii_case(&name)
                    });
                if (runs || own) && !plain && !shown {
                    rep.rules.push("own.app_named".into());
                    return Some(Sense::Calls(vec![ToolCall::new(
                        "app_open",
                        json!({ "app": h.name }),
                    )]));
                }
            }
        }
        if let Some(c) = misheard_app(text, &running) {
            let said = core(text);
            let els = self.fresh_screen(cancel, rep).await;
            let on_screen = said
                .last()
                .is_some_and(|w| els.iter().any(|e| words(&e.label).iter().any(|x| x == w)));
            if !on_screen {
                rep.rules.push("own.app_misheard".into());
                return Some(Sense::Calls(vec![c]));
            }
        }
        None
    }

    /// Scroll a little at a time until "stop" is heard, the end is reached or a minute is over.
    pub(super) async fn scroll_on(&self, dir: i64, cancel: &CancelToken, rep: &mut RequestReport) {
        let mut moved = 0;
        for _ in 0..80 {
            if cancel.is_cancelled() {
                break;
            }
            let args = json!({ "dy": dir * 160 });
            let out = self
                .mcp
                .call_tool("ui_scroll", args, Self::call_opts(cancel, 2500))
                .await;
            let Ok(o) = out else { break };
            let flag = |k: &str| o.data.get(k).and_then(Value::as_bool);
            if !o.ok || flag("scroll_moved") == Some(false) {
                break;
            }
            moved += 1;
            self.px.bump();
            Self::nap(Duration::from_millis(500), cancel).await;
        }
        rep.rules.push("own.scroll_on".into());
        rep.route = Route::Reply;
        rep.message = if cancel.is_cancelled() {
            "Stopped.".into()
        } else if moved == 0 {
            "It does not scroll here.".into()
        } else {
            "That is the end, or a minute is over.".into()
        };
        rep.reply = Some(rep.message.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(c: &[ToolCall]) -> Vec<String> {
        c.iter()
            .map(|c| format!("{} {}", c.name, c.arguments))
            .collect()
    }

    #[test]
    fn the_bar_at_the_top_is_the_browsers_own() {
        assert_eq!(
            typed_at_the_top("please type emperor penguin at the top").as_deref(),
            Some("emperor penguin")
        );
        assert_eq!(
            typed_at_the_top("please type Hello world in the top search bar.").as_deref(),
            Some("Hello world")
        );
        assert_eq!(
            typed_at_the_top("Type emperor penguin in the address bar.").as_deref(),
            Some("emperor penguin")
        );
        assert_eq!(typed_at_the_top("type cats in the search bar"), None);
        assert_eq!(
            typed_at_the_top("type I live in the address bar district"),
            None
        );
    }

    #[test]
    fn more_is_more_of_the_last_change() {
        let vol = |d: i64| ToolCall::new("audio_change_volume", json!({ "delta": d }));
        for (t, was, now) in [
            ("Uh even more", -20, -20),
            ("more", 10, 10),
            ("a little more please", -20, -10),
            ("even lower", 20, -20),
            ("louder", -10, 10),
            ("once again", 15, 15),
            ("turn it down a bit more", 20, -10),
        ] {
            let c = more_of_it(t, &vol(was)).expect(t);
            assert_eq!(c.arguments, json!({ "delta": now }), "{t}");
        }
        for t in [
            "click on more",
            "show more",
            "brighter",
            "even",
            "more videos",
            "okay",
        ] {
            assert!(more_of_it(t, &vol(-20)).is_none(), "{t}");
        }
        let press = ToolCall::new("ui_click", json!({ "ref": "e1" }));
        assert!(more_of_it("more", &press).is_none());
        let zoom = ToolCall::new("ui_key", json!({ "chord": "cmd+=" }));
        assert!(more_of_it("even more", &zoom).is_some());
    }

    #[test]
    fn a_moment_is_not_a_command() {
        for t in [
            "Hold on.",
            "Uh, wait a second.",
            "just a moment please",
            "Hang on, hang on",
            "Give me one sec",
        ] {
            assert!(asks_for_a_moment(t), "{t}");
        }
        for t in [
            "Hold on to that tab and open Mail",
            "wait for the page and scroll",
            "give me the time",
            "okay",
        ] {
            assert!(!asks_for_a_moment(t), "{t}");
        }
    }

    #[test]
    fn dark_and_light_are_the_look_of_the_computer() {
        for (t, dark) in [
            ("go to Appearance and switch to dark", true),
            ("switch it back to light", false),
            ("Uh okay, switch it back to light mode please.", false),
            ("change it to the dark one", true),
            ("make it dark", true),
        ] {
            assert_eq!(asks_dark_or_light(t), Some(dark), "{t}");
        }
        for t in [
            "turn on the light",
            "turn the light off",
            "switch to the dark blue one",
            "is it dark now",
            "make the text dark",
            "go to Appearance",
            "switch from dark to light and close it",
        ] {
            assert_eq!(asks_dark_or_light(t), None, "{t}");
        }
    }

    #[test]
    fn a_panel_is_closed_by_its_own_button() {
        let bar = nf_screen::parse_tree(
            "e1 Button \"Assistant\" @1330,70,90,30\ne2 Button \"Close assistant\" @1395,120,28,28\n\
             e3 Button \"Close\" @300,30,20,20",
        );
        for t in [
            "I asked you to close the assistant which you opened right now.",
            "just close the assistant at the top right",
            "Close the assistant.",
        ] {
            let name = closes_a_panel(t).expect(t);
            assert_eq!(close_button(&name, &bar), Some("e2".into()), "{t}");
        }
        assert_eq!(closes_a_panel("close this tab"), None);
        assert_eq!(closes_a_panel("close it"), None);
        let name = closes_a_panel("close Safari").expect("a name");
        assert_eq!(close_button(&name, &bar), None);
    }

    #[test]
    fn a_new_tab_and_a_search_in_it() {
        for (t, want) in [
            ("Uh open another tab and search for chat GPT.", "chat GPT"),
            (
                "open a new tab and search noise cancelling headphones",
                "noise cancelling headphones",
            ),
            (
                "Could you please open a new tab and then look up Coorg",
                "Coorg",
            ),
        ] {
            assert_eq!(tab_and_search(t).as_deref(), Some(want), "{t}");
        }
        for t in [
            "open a new tab",
            "open the tab with the search results",
            "open a new tab and search for lamps and open the second result",
            "search for tabs",
        ] {
            assert_eq!(tab_and_search(t), None, "{t}");
        }
    }

    #[test]
    fn my_profile_is_the_users_own() {
        let els = nf_screen::parse_tree(
            "e1 WebArea \"GitHub\" @0,130,1440,770\n e53 PopUpButton \"Open user navigation menu\" @1390,170,32,32\n\
             e60 Button \"Search or jump to\" @900,170,300,32\n e131 Link \"@karanb192 profile\" @400,420,24,24",
        );
        for t in [
            "could you click my profiles?",
            "click on my profile at the top right",
        ] {
            assert_eq!(own_account(t, &els), Some("e53".into()), "{t}");
        }
        assert_eq!(own_account("click on karanb's profile", &els), None);
    }

    #[test]
    fn the_look_of_a_text_is_a_key() {
        let is = |t: &str| style(t).map(|s| (s.all, s.keys.concat()));
        for (t, all, k) in [
            ("select all of it and make it bold", true, "b"),
            (
                "Uh, select everything and make it bold and italic.",
                true,
                "bi",
            ),
            ("make it bold", false, "b"),
            ("Could you please underline it?", false, "u"),
            ("make the whole thing italic", true, "i"),
            ("Bold it.", false, "b"),
            ("make all of the text underlined please", true, "u"),
        ] {
            assert_eq!(is(t), Some((all, k.to_string())), "{t}");
        }
        for t in [
            "that was a bold move",
            "bold",
            "make the title bold",
            "select all of it",
            "select the bold button",
            "make it bigger",
            "write it in bold and send it",
            "it is bold",
        ] {
            assert_eq!(is(t), None, "{t}");
        }
        let bar = nf_screen::parse_tree(
            "e1 CheckBox \"bold\" =\"0\" @1,1,20,20\ne2 Button \"Bold statement made by Ana Roy\" @1,50,20,20",
        );
        assert!(takes_a_style(&[], &bar[..1]));
        assert!(!takes_a_style(&[], &bar[1..]));
        assert!(!takes_a_style(
            &[vec!["View".into(), "Zoom In".into()]],
            &[]
        ));
        assert!(takes_a_style(&[vec!["Format".into(), "Font".into()]], &[]));
    }

    #[test]
    fn the_dots_of_a_window_are_known() {
        let dot = |t: &str| window_dot(t).map(|c| c.name);
        for t in [
            "Could you please click on minimize?",
            "I guess I I wanted to tell you, could you click on minimize on the left side?",
            "press the yellow dot at the top left",
        ] {
            assert_eq!(dot(t).as_deref(), Some("window_minimize"), "{t}");
        }
        assert_eq!(dot("click the red circle").as_deref(), Some("window_close"));
        assert_eq!(
            dot("click on the green button of the window").as_deref(),
            Some("window_maximize")
        );
        for t in [
            "click on the yellow profile",
            "click the green button",
            "click on minimize costs",
            "turn on the light",
        ] {
            assert_eq!(dot(t), None, "{t}");
        }
    }

    #[test]
    fn chords_are_read_from_words() {
        let c = |t: &str| chord(t, true).map(|c| names(&c));
        assert_eq!(
            c("No, I I am asking you to press uh command plus shift plus T."),
            Some(vec![r#"ui_key {"chord":"cmd+shift+t"}"#.to_string()])
        );
        assert_eq!(
            c("Could you play uh could you press the buttons command shift and t uh twice?")
                .map(|v| v.len()),
            Some(1)
        );
        assert_eq!(c("press command shift t twice").map(|v| v.len()), Some(2));
        assert_eq!(c("give the command to the team"), None);
        assert_eq!(
            c("place control plus C"),
            Some(vec![r#"ui_key {"chord":"ctrl+c"}"#.to_string()])
        );
        assert_eq!(
            c("Could you please uh Could you close this program running by hitting control plus C?"),
            Some(vec![r#"ui_key {"chord":"ctrl+c"}"#.to_string()])
        );
    }

    #[test]
    fn them_are_the_tabs_that_were_named() {
        assert!(names_no_tab("Yeah, please close them."));
        assert!(names_no_tab("close both of them"));
        assert!(!names_no_tab("close them and open Mail"));
        assert!(!names_no_tab("close all tabs"));
        assert!(!names_no_tab("close"));
    }

    #[test]
    fn tabs_are_counted_from_the_end_that_was_said() {
        assert_eq!(
            tabs_to_close("Uh please move on uh could you please close the rightmost two tabs?"),
            Some((2, -1))
        );
        assert_eq!(
            tabs_to_close(
                "could you please close the uh two tabs which are the leftmost two tabs."
            ),
            Some((2, 1))
        );
        assert_eq!(
            tabs_to_close(
                "please close the two tabs, uh which are the latest ones which we opened."
            ),
            Some((2, -1))
        );
        assert_eq!(tabs_to_close("close this tab"), None);
        let one = [ToolCall::new("browser_tab_close", json!({ "index": -1 }))];
        assert_eq!(
            count_put_right("Uh I asked I had said two tabs.", &one).map(|v| v.len()),
            Some(1)
        );
        assert!(
            count_put_right("I had said two tabs", &[one[0].clone(), one[0].clone()]).is_none()
        );
    }

    #[test]
    fn undo_takes_back_what_was_done() {
        for t in [
            "Could you please undo uh your actions?",
            "undo what you did",
            "undo that",
            "Basically it's to recover uh the last two tabs which it closed accidentally",
            "bring them back again",
        ] {
            assert!(asks_back(t), "{t}");
        }
        assert!(!asks_back("undo the last sentence of text"));
        assert!(!asks_back("go back"));
        let two = vec![ToolCall::new("browser_tab_close", json!({ "index": 1 })); 2];
        assert_eq!(
            names(&take_back(&two, true).0),
            vec![r#"ui_key {"chord":"cmd+shift+t"}"#.to_string(); 2]
        );
        let new = [
            ToolCall::new("browser_tab_new", json!({})),
            ToolCall::new("browser_open_url", json!({ "url": "https://x.com" })),
        ];
        assert_eq!(names(&take_back(&new, true).0), ["browser_tab_close {}"]);
        let typed = [ToolCall::new("ui_type", json!({ "text": "hi" }))];
        assert_eq!(
            names(&take_back(&typed, true).0),
            [r#"ui_key {"chord":"cmd+z"}"#]
        );
    }

    #[test]
    fn an_app_is_named_with_words_around_it() {
        let a = |t: &str| app_words(t);
        assert_eq!(
            a("Could you please open uh VS Code again?"),
            Some(("vs code".into(), false))
        );
        assert_eq!(
            a("Could you please switch to uh V S code?"),
            Some(("vs code".into(), false))
        );
        assert_eq!(
            a("Could you please open VS Code tab?"),
            Some(("vs code".into(), true))
        );
        assert_eq!(
            a("Could you please uh active the uh chrome tab?"),
            Some(("chrome".into(), true))
        );
        assert_eq!(a("open the third result on the page now"), None);
        let run = ["Terminal".to_string(), "Safari".to_string()];
        let m = misheard_app("Or could you minimize the germinal?", &run).expect("an app");
        assert_eq!(
            (m.name.as_str(), &m.arguments),
            ("window_minimize", &json!({"app":"Terminal"}))
        );
        assert!(misheard_app("open the journal", &run).is_none());
    }

    #[test]
    fn sounds_and_endless_scrolls() {
        assert!(is_noise("Oh.") && is_noise("A yo.") && is_noise("Think"));
        assert!(!is_noise("Stop") && !is_noise("Yes"));
        assert_eq!(
            scrolls_on("Could you scroll down until I say stop?"),
            Some(1)
        );
        assert_eq!(
            scrolls_on("Could you continuously scroll down until I say stops?"),
            Some(1)
        );
        assert_eq!(scrolls_on("Please scroll down."), None);
        assert_eq!(scrolls_on("scroll down until you see the footer"), None);
    }

    #[test]
    fn tabs_are_closed_by_their_names() {
        let n = |t: &str| tabs_named(t).map(|v| v.join(","));
        assert_eq!(
            n("Uh uh could you please close the open router tab and the new tab?").as_deref(),
            Some("openrouter,new")
        );
        assert_eq!(
            n("Uh I mean uh p could you please close open router tab and the new tab besides it.")
                .as_deref(),
            Some("openrouter,new")
        );
        for t in [
            "close this tab",
            "close the current tab as well",
            "close tab four",
            "close the last tab",
        ] {
            assert_eq!(n(t), None, "{t}");
        }
        let tab = |index, title: &str, active| nf_context::TabEntry {
            index,
            title: title.into(),
            url: String::new(),
            active,
        };
        let tabs = [
            tab(1, "Tune Cellar", false),
            tab(2, "OpenRouter", true),
            tab(3, "New Tab", false),
            tab(4, "Feed | Workfolk", false),
        ];
        let p = |v: &[&str]| {
            tab_places(
                &v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(),
                &tabs,
            )
        };
        assert_eq!(p(&["openrouter", "new"]), Some(vec![3, 2]));
        assert_eq!(p(&["pinterest"]), None);
    }

    #[test]
    fn an_app_and_a_new_tab_in_it() {
        assert_eq!(
            app_and_new_tab("Uh oh a open Comet browser and a new tab.").as_deref(),
            Some("comet")
        );
        assert_eq!(app_and_new_tab("open a new tab"), None);
    }

    #[test]
    fn the_tab_that_sounds_like_the_name() {
        let tab = |index, title: &str, url: &str| nf_context::TabEntry {
            index,
            title: title.into(),
            url: url.into(),
            active: false,
        };
        let tabs = [
            tab(1, "Home / X", "https://x.com/home"),
            tab(2, "GitHub", "https://github.com/"),
            tab(3, "Perplexity", "https://www.perplexity.ai/"),
        ];
        for heard in [
            "Close the get up once.",
            "Could you please close the GitUp one?",
        ] {
            let n = the_one_named(heard).unwrap();
            assert_eq!(tab_by_sound(&n, &tabs), Some(2), "{heard}");
        }
        assert_eq!(the_one_named("close the last one"), None);
        assert_eq!(tab_by_sound("mumbai", &tabs), None);
    }

    #[test]
    fn the_menu_bar_is_meant() {
        let t = |s: &str| {
            top_bar(s).map(|b| match b {
                TopBar::Apple => "apple",
                TopBar::Icon(i) => i,
            })
        };
        assert_eq!(
            t("Click on the apple lower at the top left."),
            Some("apple")
        );
        assert_eq!(
            t("Uh, could you please open the top uh top left apple uh icon?"),
            Some("apple")
        );
        assert_eq!(t("Uh could you please click on Wi Fi?"), Some("wifi"));
        assert_eq!(
            t("Could you please open notifications of mine?"),
            Some("clock")
        );
        assert_eq!(t("open Apple Music"), None);
        assert_eq!(t("open wifi settings"), None);
        assert_eq!(t("open notifications"), None);
        assert_eq!(t("click on the battery settings"), None);
    }
}

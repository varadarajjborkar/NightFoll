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
        .any(|x| matches!(x.as_str(), "press" | "hit" | "push" | "do" | "use" | "type"));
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
        "ui_type" | "menu_select" => key(format!("{m}+z")),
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
        if is_noise(text) && !self.sal_pending() {
            rep.rules.push("noise".into());
            return Some(Sense::Noise);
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
        if let Some((n, end)) = tabs_to_close(text) {
            rep.rules.push("own.tabs".into());
            let c = ToolCall::new("browser_tab_close", json!({ "index": end }));
            return Some(Sense::Calls(vec![c; n]));
        }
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
        if let Some(names) = tabs_named(text) {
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
                let runs = running.iter().any(|r| r.eq_ignore_ascii_case(&h.name));
                // As it was said it is for the rules that know more; here only what they miss.
                let plain = self.fast.bare_app_open(text).is_some()
                    || self.fast.bare_app_switch(text).is_some();
                let shown = tab
                    && self.known_elements().iter().any(|e| {
                        matches!(e.role.as_str(), "Tab" | "RadioButton" | "TabItem")
                            && e.label.trim().eq_ignore_ascii_case(&name)
                    });
                if runs && !plain && !shown {
                    rep.rules.push("own.app_named".into());
                    return Some(Sense::Calls(vec![ToolCall::new(
                        "app_open",
                        json!({ "app": h.name }),
                    )]));
                }
            }
        }
        let said = core(text);
        let on_screen = said.last().is_some_and(|w| {
            self.known_elements()
                .iter()
                .any(|e| words(&e.label).iter().any(|x| x == w))
        });
        if let Some(c) = misheard_app(text, &running).filter(|_| !on_screen) {
            rep.rules.push("own.app_misheard".into());
            return Some(Sense::Calls(vec![c]));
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
}

//! Short requests about what was just done or what is plainly there: the closed tab back, the tab with
//! that name, the sound of the video, the same key once more, the pointer to one side. And talk that asks
//! for nothing because it is done already. Read from the words, the last acts and the screen; no model.

use super::sense::Sense;
use super::*;
use nf_screen::Element;

/// Sounds and small words that say nothing of what is wanted.
const FILL: &[&str] = &[
    "uh", "um", "mm", "hmm", "please", "could", "can", "would", "will", "you", "just", "okay",
    "ok", "yeah", "yes", "so", "now", "and", "well", "hey", "then", "oh", "the", "a", "an",
    "actually", "alright", "we", "i'm", "asking", "to", "i", "asked",
];

fn all_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn core(text: &str) -> Vec<String> {
    all_words(text)
        .into_iter()
        .filter(|w| !FILL.contains(&w.as_str()))
        .collect()
}

fn has(w: &[String], l: &[&str]) -> bool {
    w.iter().any(|x| l.contains(&x.as_str()))
}

/// The text without hums ("Mm again"), when something is left of it.
pub(super) fn without_hums(text: &str) -> Option<String> {
    let hum = |w: &str| {
        matches!(
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
                .as_str(),
            "mm" | "mmm" | "mhm" | "hm" | "hmm"
        )
    };
    let all: Vec<&str> = text.split_whitespace().collect();
    let kept: Vec<&str> = all.iter().copied().filter(|w| !hum(w)).collect();
    (kept.len() < all.len() && kept.iter().any(|w| w.chars().any(char::is_alphanumeric)))
        .then(|| kept.join(" "))
}

/// "Reopen, reopen. Yeah, yeah, that's it. Now it has": it was done while the words were said.
fn is_done_already(text: &str) -> bool {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let Some(at) = ["that's it", "it did it", "there we go", "there you go"]
        .iter()
        .filter_map(|p| low.rfind(p).map(|i| i + p.len()))
        .max()
    else {
        return false;
    };
    let glad = has(
        &all_words(&low),
        &["yeah", "yes", "yep", "yo", "okay", "nice"],
    ) || low.matches("that's it").count() > 1;
    glad && !evidence::clearly_asks(&low[at..])
}

/// "Somebody has to rewrite that", "they should fix it": what others are to do is not asked of the
/// computer.
fn is_for_others(text: &str) -> bool {
    let w = core(text);
    let w: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .skip_while(|x| {
            matches!(
                *x,
                "see" | "look" | "honestly" | "but" | "maybe" | "guess" | "think"
            )
        })
        .collect();
    let others = matches!(
        w.as_slice(),
        [
            "someone"
                | "somebody"
                | "they"
                | "he"
                | "she"
                | "people"
                | "everyone"
                | "everybody"
                | "nobody",
            "has" | "have" | "needs" | "need" | "should" | "must" | "ought",
            ..
        ]
    );
    // "Someone has to close this. Can you do it?"
    others
        && w.len() <= 16
        && !text
            .split(['.', '?', '!'])
            .skip(1)
            .any(evidence::clearly_asks)
}

/// "I'd say scroll up": the request without the way it is put. Only before what can be done here.
pub(super) fn without_id_say(text: &str) -> Option<String> {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let at = ["i'd say ", "i would say ", "i say "]
        .iter()
        .find_map(|p| low.find(p).map(|i| (i, i + p.len())))?;
    let before = core(&low[..at.0]);
    let rest = low[at.1..].trim_start_matches(|c: char| !c.is_alphanumeric());
    let does = matches!(
        rest.split(|c: char| !c.is_alphanumeric()).next(),
        Some(
            "scroll"
                | "open"
                | "close"
                | "click"
                | "press"
                | "switch"
                | "go"
                | "pause"
                | "play"
                | "minimize"
                | "mute"
                | "select"
        )
    );
    // "I'd say open source is better" gives an opinion.
    let opinion = rest.split(|c: char| !c.is_alphanumeric()).any(|x| {
        matches!(
            x,
            "is" | "are" | "was" | "were" | "would" | "sounds" | "looks" | "better"
        )
    });
    (before.is_empty() && does && !opinion).then(|| {
        let n = rest.chars().count();
        let all: Vec<char> = text.trim_end().chars().collect();
        all[all.len().saturating_sub(n)..].iter().collect()
    })
}

/// "And it was a little bit more": something told, nothing asked.
fn is_told(text: &str) -> bool {
    let w = core(text);
    matches!(
        w.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
        [
            "it" | "that" | "this" | "they" | "there",
            "was" | "were" | "had" | "got" | "felt" | "looked",
            ..
        ]
    ) && !evidence::clearly_asks(text)
}

/// "Reopen the closed tab", "open the tab you closed"; "open that again" after a tab was closed.
fn reopens(text: &str, closed_lately: bool) -> bool {
    let w = core(text);
    if w.len() > 16
        || has(
            &w,
            &["both", "two", "three", "2", "3", "don't", "not", "tabs"],
        )
    {
        return false;
    }
    let again = has(&w, &["reopen", "restore", "recover", "unclose"])
        || w.windows(2).any(|p| p[0] == "re" && p[1] == "open");
    let tab = has(&w, &["tab", "window", "page"]);
    let brings = has(&w, &["open", "bring", "get"]);
    let it = has(&w, &["it", "that", "this", "last"]);
    (again && (tab || closed_lately && (it || w.len() <= 3)))
        || (brings && tab && has(&w, &["closed"]))
        || (closed_lately
            && brings
            && (it || tab)
            && has(&w, &["again", "back"])
            && !has(&w, &["go"]))
}

/// "Close this one as well", also when "tab" was heard as "time".
fn closes_one_more(text: &str) -> bool {
    let w: Vec<String> = all_words(text)
        .into_iter()
        .filter(|w| w == "well" || !FILL.contains(&w.as_str()))
        .collect();
    let v: Vec<&str> = w.iter().map(String::as_str).collect();
    matches!(
        v.as_slice(),
        [
            "close",
            "this" | "that",
            "tab" | "time" | "type" | "tap" | "tub" | "top" | "tag" | "one" | "page",
            "too" | "also"
        ] | [
            "close",
            "this" | "that",
            "tab" | "time" | "type" | "tap" | "tub" | "top" | "tag" | "one" | "page",
            "as",
            "well"
        ]
    )
}

/// "No you didn't. Please press it again": the last key once more.
fn same_key_again(text: &str) -> bool {
    let w = core(text);
    let known = w.iter().all(|x| {
        matches!(
            x.as_str(),
            "press"
                | "do"
                | "hit"
                | "try"
                | "it"
                | "that"
                | "this"
                | "again"
                | "once"
                | "more"
                | "no"
                | "didn't"
                | "did"
                | "not"
                | "same"
                | "key"
                | "keys"
                | "shortcut"
                | "time"
                | "one"
                | "thing"
        )
    });
    known
        && has(&w, &["press", "do", "hit", "try"])
        && (has(&w, &["again"]) || w.windows(2).any(|p| p[0] == "once" && p[1] == "more"))
}

/// The name in "go to the X tab", "open the pricing tab in Chrome".
fn tab_named(text: &str) -> Option<Vec<String>> {
    const NOT: &[&str] = &[
        "new",
        "this",
        "that",
        "last",
        "next",
        "previous",
        "first",
        "second",
        "third",
        "fourth",
        "fifth",
        "sixth",
        "right",
        "left",
        "rightmost",
        "leftmost",
        "current",
        "other",
        "another",
        "closed",
        "same",
        "empty",
        "blank",
        "open",
        "browser",
        "one",
        "two",
        "three",
        "of",
        "in",
        "on",
        "active",
        "whole",
        "every",
        "all",
        "private",
        "incognito",
    ];
    let w = all_words(text);
    if w.len() > 24
        || has(
            &w,
            &[
                "close",
                "closed",
                "reopen",
                "pin",
                "duplicate",
                "reload",
                "refresh",
                "move",
                "search",
                "mute",
                "don't",
            ],
        )
        || !has(
            &w,
            &[
                "click", "open", "go", "switch", "show", "select", "take", "press", "focus",
                "bring", "change",
            ],
        )
    {
        return None;
    }
    let at = w.iter().rposition(|x| x == "tab")?;
    let from = w[..at]
        .iter()
        .rposition(|x| matches!(x.as_str(), "the" | "my"))?;
    let name: Vec<String> = w[from + 1..at]
        .iter()
        .filter(|x| !matches!(x.as_str(), "uh" | "um"))
        .cloned()
        .collect();
    ((1..=4).contains(&name.len()) && !name.iter().any(|x| NOT.contains(&x.as_str())))
        .then_some(name)
}

/// The tab that is meant: by its site ("X" is x.com), else by the words of its title.
fn tab_for(name: &[String], tabs: &[nf_context::TabEntry]) -> Option<u32> {
    let joined = name.concat();
    let host = |t: &nf_context::TabEntry| {
        let u = t.url.split("://").last().unwrap_or("").to_lowercase();
        nf_screen::site_name(u.split('/').next().unwrap_or("")).to_string()
    };
    let titled = |t: &nf_context::TabEntry| {
        let w = all_words(&t.title);
        name.iter().all(|n| w.contains(n))
    };
    // Of several with that name the one opened last stands furthest to the right; the one in view is
    // not gone to.
    let one = |v: Vec<u32>| {
        v.iter()
            .rev()
            .find(|i| !tabs.iter().any(|t| t.index == **i && t.active))
            .or(v.first())
            .copied()
    };
    let by_site: Vec<u32> = tabs
        .iter()
        .filter(|t| host(t) == joined)
        .map(|t| t.index)
        .collect();
    one(by_site).or_else(|| one(tabs.iter().filter(|t| titled(t)).map(|t| t.index).collect()))
}

/// "Turn the sound on", "unmute the video".
fn wants_sound(text: &str) -> bool {
    let w = core(text);
    if w.len() > 24 || has(&w, &["off", "down", "lower", "reduce", "don't", "percent"]) {
        return false;
    }
    has(&w, &["unmute"])
        || has(&w, &["sound", "audio", "volume"])
            && has(&w, &["on"])
            && has(&w, &["turn", "put", "switch", "make", "get"])
}

/// The button that gives the video in view its sound. `None` when it is on already or there is none.
fn sound_button(els: &[Element]) -> Option<&Element> {
    const OFF: &[&str] = &[
        "unmute",
        "toggle volume",
        "toggle sound",
        "toggle mute",
        "toggle audio",
        "turn on sound",
        "turn sound on",
        "turn on audio",
        "sound is off",
        "sound off",
        "volume off",
        "audio off",
        "muted",
        "play sound",
    ];
    let from = els.iter().position(|e| e.role == "WebArea")?;
    els[from..]
        .iter()
        .filter(|e| {
            matches!(
                e.role.as_str(),
                "Button" | "CheckBox" | "ToggleButton" | "Switch"
            ) && e.enabled
                && e.frame.is_some_and(|f| f.2 > 8 && f.3 > 8)
        })
        .find(|e| {
            let l = e.label.to_lowercase();
            OFF.iter().any(|p| l.contains(p))
        })
}

/// "Open the search for this laptop", "open search apps": the search of the computer itself.
fn searches_the_computer(text: &str) -> bool {
    let w = core(text);
    let v: Vec<&str> = w.iter().map(String::as_str).collect();
    let Some(at) = v.iter().position(|x| *x == "search") else {
        return false;
    };
    let opens = v[..at]
        .iter()
        .any(|x| matches!(*x, "open" | "show" | "use" | "bring" | "start" | "launch"));
    let rest = &v[at + 1..];
    let machine = |x: &&str| {
        matches!(
            *x,
            "laptop" | "computer" | "mac" | "macbook" | "machine" | "pc" | "apps"
        )
    };
    opens
        && rest.len() <= 6
        && rest.iter().any(machine)
        && rest.iter().all(|x| {
            machine(x)
                || matches!(
                    *x,
                    "for" | "of" | "on" | "in" | "this" | "my" | "whole" | "bar" | "box" | "itself"
                )
        })
}

/// "Move your cursor to the right": where in the window, as shares of its width and height.
fn pointer_to(text: &str, moved_last: bool) -> Option<(f64, f64)> {
    let w = core(text);
    let (mut x, mut y, mut said) = (0.5, 0.5, false);
    let pointer = has(&w, &["cursor", "mouse", "pointer"]);
    if !has(&w, &["move", "take", "bring", "put", "shift", "drag"])
        || !(pointer || moved_last && has(&w, &["it"]))
    {
        return None;
    }
    for s in &w {
        match s.as_str() {
            "right" => (x, said) = (0.85, true),
            "left" => (x, said) = (0.15, true),
            "up" | "top" => (y, said) = (0.15, true),
            "down" | "bottom" => (y, said) = (0.85, true),
            "middle" | "center" | "centre" => said = true,
            "move" | "take" | "bring" | "put" | "shift" | "drag" | "cursor" | "mouse"
            | "pointer" | "it" | "your" | "my" | "side" | "corner" | "of" | "screen" | "window"
            | "page" | "anywhere" | "somewhere" | "little" | "bit" | "more" | "over" | "there"
            | "here" | "in" | "on" | "at" | "towards" | "hand" => {}
            _ => return None,
        }
    }
    said.then_some((x, y))
}

/// "Open a new tab and go to en.wikipedia.org/wiki/Tea": the address, as it is written.
fn new_tab_at(text: &str) -> Option<String> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let at = raw
        .last()?
        .trim_matches(|c: char| matches!(c, '.' | ',' | '?' | '!'));
    let host = at.split("://").last()?.split('/').next()?;
    let written = host.contains('.')
        && host.split('.').all(|p| !p.is_empty())
        && host
            .rsplit('.')
            .next()
            .is_some_and(|e| e.len() >= 2 && e.chars().all(char::is_alphabetic));
    let w = core(&raw[..raw.len() - 1].join(" "));
    let known = w.iter().all(|x| {
        matches!(
            x.as_str(),
            "open"
                | "new"
                | "another"
                | "tab"
                | "go"
                | "with"
                | "in"
                | "it"
                | "visit"
                | "at"
                | "make"
                | "create"
                | "load"
        )
    });
    (written && known && has(&w, &["tab"]) && has(&w, &["new", "another"])).then(|| at.to_string())
}

/// "Scroll down more": the way. How far is read from the same words later.
fn scrolls_more(text: &str) -> Option<i64> {
    let w = core(text);
    let v: Vec<&str> = w.iter().map(String::as_str).collect();
    let ["scroll", d @ ("up" | "down"), rest @ ..] = v.as_slice() else {
        return None;
    };
    let more = rest.iter().any(|x| matches!(*x, "more" | "further"))
        && rest.iter().all(|x| {
            matches!(
                *x,
                "more" | "further" | "even" | "some" | "bit" | "little" | "lot" | "much" | "again"
            )
        });
    more.then_some(if *d == "up" { -1 } else { 1 })
}

/// Whether the call closed a tab or a window of a browser.
fn closed_a_tab(c: &ToolCall) -> bool {
    match c.name.as_str() {
        "browser_tab_close" => true,
        "menu_select" => c
            .arguments
            .get("path")
            .and_then(Value::as_array)
            .and_then(|p| p.last()?.as_str())
            .is_some_and(|l| {
                let l = l.to_lowercase();
                l.contains("close tab") || l.contains("close window")
            }),
        "ui_key" => c
            .arguments
            .get("chord")
            .and_then(Value::as_str)
            .is_some_and(|k| matches!(k, "cmd+w" | "ctrl+w")),
        _ => false,
    }
}

/// The button of the page in front that goes to the next or the previous video.
fn step_button(next: bool, els: &[nf_screen::Element]) -> Option<String> {
    let way = if next { "next" } else { "previous" };
    els.iter()
        .filter(|e| e.role == "Button" && e.enabled && e.frame.is_some_and(|f| f.2 > 5 && f.3 > 5))
        .find(|e| {
            let l = e.label.to_lowercase();
            let w: Vec<&str> = l
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect();
            w.len() <= 4
                && w.first() == Some(&way)
                && w.iter()
                    .any(|x| matches!(*x, "video" | "short" | "reel" | "clip" | "shift"))
        })
        .map(|e| e.r#ref.clone())
}

impl Agent {
    /// Ask the computer which of its apps are browsers: at the start, and again when an app comes to
    /// the front that was not there before, so one that was installed a minute ago is known too. An
    /// executor that can not say leaves it at the names that are known.
    pub(super) async fn learn_browsers(&self, cancel: &CancelToken) {
        static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        if self.platform != Platform::MacOs {
            return;
        }
        let front = self.context_snapshot().frontmost_app.unwrap_or_default();
        {
            let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
            if g.contains(&front) {
                return;
            }
            g.push(front);
        }
        let Ok(o) = self
            .mcp
            .call_tool("browsers_here", json!({}), Self::call_opts(cancel, 1500))
            .await
        else {
            return;
        };
        let names = o.data.get("browsers").and_then(Value::as_array).cloned();
        nf_core_types::learn_browsers(
            names
                .unwrap_or_default()
                .iter()
                .filter_map(|n| n.as_str().map(str::to_string)),
        );
    }

    /// The rules of this file, or `None` to go on as before.
    pub(super) async fn plain_words(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        let mac = self.platform == Platform::MacOs;
        let one = |n: &str, a: Value| Some(Sense::Calls(vec![ToolCall::new(n, a)]));
        if (is_done_already(text) || is_told(text) || is_for_others(text))
            && self.standing_question().is_none()
        {
            rep.rules.push("own.told".into());
            return Some(Sense::Noise);
        }
        // "Next video" where the page has a button for it: the music key is for music.
        if let Some(step) = nf_attention::parse_step(text) {
            let els = self.fresh_screen(cancel, rep).await;
            if let Some(e) = step_button(step == nf_attention::Step::Next, &els) {
                rep.rules.push("own.step_button".into());
                return one("ui_click", json!({ "ref": e }));
            }
        }
        if let Some(c) = self.scroll_a_part(text, cancel, rep).await {
            return Some(Sense::Calls(vec![c]));
        }
        if let Some(c) = self.edit_text(text, cancel, rep).await {
            return Some(Sense::Calls(c));
        }
        let recent = self.own_acts_within(Duration::from_secs(150));
        let closed = recent.iter().rev().take(5).any(closed_a_tab);
        if closed && closes_one_more(text) {
            rep.rules.push("own.close_too".into());
            return one("browser_tab_close", json!({}));
        }
        if reopens(text, closed) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if closed || nf_chains::observe::is_browser(&front) {
                rep.rules.push("own.reopen".into());
                let k = if mac { "cmd+shift+t" } else { "ctrl+shift+t" };
                return one("ui_key", json!({ "chord": k }));
            }
        }
        if let Some(c) = recent
            .last()
            .filter(|c| c.name == "ui_key" && same_key_again(text))
        {
            let k = c.arguments.get("chord").and_then(Value::as_str);
            // What sends or deletes is not repeated on a word.
            let grave = k.is_none_or(|k| {
                ["enter", "return", "delete", "backspace"]
                    .iter()
                    .any(|x| k.contains(x))
            });
            if !grave {
                rep.rules.push("own.same_key".into());
                return Some(Sense::Calls(vec![ToolCall::new(
                    "ui_key",
                    c.arguments.clone(),
                )]));
            }
        }
        if let Some(url) = new_tab_at(text) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if nf_chains::observe::is_browser(&front) {
                rep.rules.push("own.new_tab_at".into());
                return one("browser_tab_new", json!({ "browser": front, "url": url }));
            }
        }
        if let Some(way) = scrolls_more(text) {
            rep.rules.push("own.scroll_more".into());
            return one("ui_scroll", json!({ "dy": 600 * way }));
        }
        if searches_the_computer(text) {
            if let Decision::Match(m) = self.fast.decide("open spotlight", &self.context_snapshot())
            {
                rep.rules.push("own.computer_search".into());
                return Some(Sense::Calls(m.calls));
            }
        }
        let moved_last = recent.last().is_some_and(|c| c.name == "ui_move");
        if let Some((x, y)) = pointer_to(text, moved_last) {
            let els = self.fresh_screen(cancel, rep).await;
            let f = els
                .iter()
                .filter(|e| e.role == "Window")
                .find_map(|e| e.frame)?;
            rep.rules.push("own.pointer".into());
            return one(
                "ui_move",
                json!({ "x": f.0 as f64 + f.2 as f64 * x, "y": f.1 as f64 + f.3 as f64 * y }),
            );
        }
        if let Some(name) = tab_named(text) {
            if let Some(c) = self.tab_that_is_open(text, &name, cancel, rep).await {
                rep.rules.push("own.tab_named".into());
                return Some(Sense::Calls(c));
            }
        }
        if wants_sound(text) {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            if nf_chains::observe::is_browser(&front) {
                let els = self.fresh_screen(cancel, rep).await;
                if let Some(e) = sound_button(&els) {
                    rep.rules.push("own.player_sound".into());
                    self.note_page(&els, &e.r#ref);
                    return Some(Sense::Calls(vec![
                        ToolCall::new("audio_mute", json!({ "muted": false })),
                        ToolCall::new("ui_click", json!({ "ref": e.r#ref })),
                    ]));
                }
            }
        }
        // "Minimize the terminal": the window of an app that runs.
        let w = core(text);
        if let Some((first, name)) = w.split_first().filter(|(f, n)| {
            matches!(f.as_str(), "minimize" | "minimise") && (1..=3).contains(&n.len())
        }) {
            let _ = first;
            let apps = self.fast.resolver().apps().clone();
            if let Some(h) = apps.resolve(&name.join(" "), false) {
                rep.rules.push("own.minimize".into());
                return one("window_minimize", json!({ "app": h.name }));
            }
        }
        None
    }

    /// The switch to the open tab of that name. Not when the page itself has a tab called so.
    async fn tab_that_is_open(
        &self,
        text: &str,
        name: &[String],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        let front = self.refresh_front(cancel).await.unwrap_or_default();
        let in_front = nf_chains::observe::is_browser(&front);
        let said = self
            .fast
            .resolver()
            .apps()
            .named_apps(text)
            .into_iter()
            .filter_map(|a| self.fast.resolver().apps().resolve(&a, false))
            .map(|h| h.name)
            .find(|a| nf_chains::observe::is_browser(a));
        let browser = said.or_else(|| in_front.then(|| front.clone()))?;
        let here = browser.eq_ignore_ascii_case(&front);
        if here {
            let els = self.fresh_screen(cancel, rep).await;
            let from = els.iter().position(|e| e.role == "WebArea");
            let of_the_page = from.is_some_and(|i| {
                els[i..].iter().any(|e| {
                    matches!(e.role.as_str(), "Tab" | "TabItem" | "RadioButton")
                        && all_words(&e.label) == name
                })
            });
            if of_the_page {
                return None;
            }
        }
        let tabs = self.tabs_of(&browser, cancel).await?;
        let i = tab_for(name, &tabs)?;
        let mut calls = Vec::new();
        if !here {
            calls.push(ToolCall::new("app_focus", json!({ "app": browser })));
        }
        calls.push(ToolCall::new(
            "browser_tab_switch",
            json!({ "browser": browser, "index": i }),
        ));
        Some(calls)
    }

    /// A press that has nothing to do with closing, when closing is all that was asked: "close this
    /// time" is no press on "Any time".
    pub(super) fn strays_from_closing(&self, request: &str, c: &ToolCall) -> bool {
        const ENDS: &[&str] = &[
            "close", "dismiss", "cancel", "done", "x", "hide", "exit", "quit", "no", "not",
            "later", "skip", "ok", "okay", "got", "save", "don't", "discard", "leave", "remove",
            "clear", "collapse", "back", "stop", "end", "\u{d7}", "\u{2715}",
        ];
        if !self.finish_requests || c.name != "ui_click" {
            return false;
        }
        let w = core(request);
        let closing = has(&w, &["close", "shut"])
            && !has(
                &w,
                &[
                    "click", "press", "tap", "open", "select", "hit", "then", "choose", "pick",
                    "go",
                ],
            );
        if !closing {
            return false;
        }
        let at = c.arguments.get("ref").and_then(Value::as_str);
        self.known_elements()
            .iter()
            .find(|e| Some(e.r#ref.as_str()) == at)
            .is_some_and(|e| {
                let l = all_words(&e.label);
                let named = l.iter().any(|x| {
                    x.len() > 3 && w.contains(x) && !matches!(x.as_str(), "time" | "this" | "that")
                });
                !l.is_empty() && !named && !has(&l, ENDS)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // "Next one pls" on a short pressed the music key (trial of 26 December).
    #[test]
    fn the_next_video_is_the_button_of_the_page() {
        let els = nf_screen::parse_tree(concat!(
            "e1 Button \"Next image\" @10,10,40,40\n",
            "e2 Button \"Previous video\" @10,60,40,40\n",
            "e3 Button \"Next video\" @10,110,40,40\n",
        ));
        assert_eq!(step_button(true, &els).as_deref(), Some("e3"));
        assert_eq!(step_button(false, &els).as_deref(), Some("e2"));
        assert_eq!(step_button(true, &els[..2]), None);
    }

    #[test]
    fn a_new_tab_at_an_address() {
        assert_eq!(
            new_tab_at("open a new tab and go to en.wikipedia.org/wiki/Tea").as_deref(),
            Some("en.wikipedia.org/wiki/Tea")
        );
        assert_eq!(
            new_tab_at("Open another tab with github.com.").as_deref(),
            Some("github.com")
        );
        for t in [
            "open a new tab and search for tea",
            "go to github.com",
            "open a new tab.",
            "open a new tab and go to wikipedia and search for v1.2",
        ] {
            assert_eq!(new_tab_at(t), None, "{t}");
        }
    }

    #[test]
    fn hums_say_nothing() {
        assert_eq!(without_hums("Mm again.").as_deref(), Some("again."));
        assert_eq!(
            without_hums("Mm uh open a new tab").as_deref(),
            Some("uh open a new tab")
        );
        assert_eq!(without_hums("Mm."), None);
        assert_eq!(without_hums("open M and M"), None);
    }

    #[test]
    fn what_others_should_do_and_what_one_would_say() {
        for t in [
            "See, someone has to rewrite the planner.",
            "Honestly they should fix the lights in the hall",
            "somebody needs to close that shop",
        ] {
            assert!(is_for_others(t), "{t}");
        }
        for t in [
            "Someone has to close this tab. Can you close it?",
            "open the page about people",
            "they said scroll down",
        ] {
            assert!(!is_for_others(t), "{t}");
        }
        assert_eq!(
            without_id_say("I'd say scroll up over here.").as_deref(),
            Some("scroll up over here.")
        );
        assert_eq!(
            without_id_say("Okay, I'd say open Notes").as_deref(),
            Some("open Notes")
        );
        for t in [
            "I'd say open source is better",
            "I'd say it is fine",
            "they'd say close it",
            "scroll up",
        ] {
            assert_eq!(without_id_say(t), None, "{t}");
        }
    }

    #[test]
    fn talk_about_what_is_done_asks_for_nothing() {
        for t in [
            "I'm asking you to reopen reopen. Yeah, yeah, yeah. That's it. That's it. Now it has reached that. It took so much time after asking. Anyways.",
            "Okay, close the yo yo yo it did it did it did it did it",
        ] {
            assert!(is_done_already(t), "{t}");
        }
        assert!(is_told("And it was a little bit more."));
        for t in [
            "yeah that's it, now scroll down",
            "click on that's it",
            "it was the wrong one, open the second one",
            "close it",
            "that's the one, click it",
        ] {
            assert!(!is_done_already(t) && !is_told(t), "{t}");
        }
    }

    #[test]
    fn a_closed_tab_comes_back() {
        for t in [
            "Open the closed tab.",
            "Reopen the closed tab.",
            "Uh press control yeah yeah yeah again do this again do this reopen the uh closed tab",
            "could you restore that tab",
            "open the tab you closed",
        ] {
            assert!(reopens(t, false), "{t}");
        }
        for t in [
            "Why did you close the last step? Open that again.",
            "bring it back",
            "reopen it",
        ] {
            assert!(reopens(t, true), "{t}");
            assert!(!reopens(t, false), "{t}");
        }
        for t in [
            "open a new tab",
            "go back",
            "reopen both tabs",
            "open the last tab",
            "open Safari again",
        ] {
            assert!(!reopens(t, true), "{t}");
        }
        assert!(closes_one_more("Close this time as well."));
        assert!(closes_one_more("close that one too"));
        assert!(!closes_one_more("close this time"));
    }

    #[test]
    fn a_tab_is_known_by_its_name() {
        let name = |t: &str| tab_named(t).map(|v| v.join(" "));
        assert_eq!(name("Click on the X tab.").as_deref(), Some("x"));
        assert_eq!(
            name("Open uh X on uh I mean the X tab on uh helium browser. It's already there.")
                .as_deref(),
            Some("x")
        );
        assert_eq!(
            name("go to the unity pricing tab").as_deref(),
            Some("unity pricing")
        );
        for t in [
            "open a new tab",
            "switch to the last tab",
            "close the X tab",
            "go to the second tab",
            "click on the tab",
            "open another tab and search for tea",
        ] {
            assert_eq!(name(t), None, "{t}");
        }
        let tab = |index, title: &str, url: &str| nf_context::TabEntry {
            index,
            title: title.into(),
            url: url.into(),
            active: false,
        };
        let tabs = [
            tab(1, "Unity Plans & Pricing", "https://unity.com/pricing"),
            tab(2, "What is X? - Wiki", "https://en.wikipedia.org/wiki/X"),
            tab(3, "Home / X", "https://x.com/home"),
        ];
        let at = |n: &str| tab_for(&all_words(n), &tabs);
        assert_eq!(at("x"), Some(3));
        assert_eq!(at("unity pricing"), Some(1));
        let two = [
            tab(1, "Books", "https://a.test/"),
            tab(2, "Books", "https://b.test/"),
        ];
        assert_eq!(tab_for(&all_words("books"), &two), Some(2));
        assert_eq!(at("reddit"), None);
    }

    #[test]
    fn the_sound_of_a_video_has_its_own_button() {
        assert!(wants_sound(
            "Uh I was asking could you please turn the sound on?"
        ));
        assert!(wants_sound("Please uh uh s please make the sound on."));
        assert!(wants_sound("unmute it"));
        assert!(!wants_sound("turn the sound down"));
        assert!(!wants_sound("turn on the lights"));
        let els = nf_screen::parse_tree(
            "e1 Window \"R\" @0,0,1400,900\n e2 WebArea \"R\" @0,100,1400,800\n  \
             e3 Button \"Pause\" @20,860,30,30\n  e4 Button \"Toggle volume\" @1400,860,30,30",
        );
        assert_eq!(sound_button(&els).map(|e| e.r#ref.as_str()), Some("e4"));
        let on = nf_screen::parse_tree(
            "e2 WebArea \"R\" @0,100,1400,800\n  e3 Button \"Mute (m)\" @20,860,30,30",
        );
        assert!(sound_button(&on).is_none());
    }

    #[test]
    fn the_computer_the_pointer_and_the_key() {
        for t in [
            "No, open the search for this uh laptop.",
            "could you please open search apps?",
            "open the search bar of my mac",
        ] {
            assert!(searches_the_computer(t), "{t}");
        }
        for t in [
            "open search",
            "search for this laptop",
            "open the search page for laptop bags",
        ] {
            assert!(!searches_the_computer(t), "{t}");
        }
        assert_eq!(
            pointer_to("Could you move your cursor to the right?", false),
            Some((0.85, 0.5))
        );
        assert_eq!(
            pointer_to("Just take it right anywhere.", true),
            Some((0.85, 0.5))
        );
        assert_eq!(pointer_to("Just take it right anywhere.", false), None);
        assert_eq!(pointer_to("move the cursor to the search box", false), None);
        assert!(same_key_again("No you didn't. Please press it again."));
        assert!(!same_key_again("press the button again"));
        assert_eq!(scrolls_more("Scroll down more."), Some(1));
        assert_eq!(scrolls_more("scroll up a bit more"), Some(-1));
        assert_eq!(scrolls_more("scroll down"), None);
    }
}

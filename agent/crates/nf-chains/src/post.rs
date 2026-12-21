//! Postconditions: exact checks on the screen state after an action.
//!
//! Rules (design report, "A free host-side gate on every step"):
//! * A pass needs positive evidence in the observation. An unchanged or unexpected screen is a
//!   fail ("blocked"), never a success.
//! * A fact that could not be read makes the check `Unknown`, never a pass.
//! * A modal the action did not predict is a fail with a bounded, allow-listed recovery.

use crate::observe::{norm, Modal, Observation};
use nf_fuzzy::similarity;
use nf_screen::{find_like, LikeState};

/// One exact expectation about the screen after an action.
#[derive(Debug, Clone, PartialEq)]
pub enum Post {
    /// The frontmost app is this one.
    FrontIs(String),
    /// The app is no longer running.
    AppGone(String),
    /// The front window title contains this text.
    WindowTitleHas(String),
    /// The page address contains this text.
    UrlHas(String),
    /// Some element has a label or value that holds this text when only letters and digits are
    /// compared (a speech engine's punctuation and a screen's differ).
    ElementHasLoose(String),
    /// The page address contains this text when it can be read; when it cannot, a new tab is
    /// the evidence. A readable wrong address is a fail, whatever the tab count did.
    UrlOrNewTab(String),
    /// The tab count changed by this much since before the action.
    TabDelta(i32),
    /// The active tab is a different one than before.
    ActiveTabChanged,
    /// The active tab is this one (1-based).
    ActiveTabIs(usize),
    /// A dialog or sheet is on screen that was not before.
    SheetAppeared,
    /// No dialog or sheet is on screen.
    NoModal,
    /// The open chat is headed by this name.
    ChatHeaderIs(String),
    /// The focused text field holds exactly this text.
    FieldHolds(String),
    /// What the focused text field gained is exactly this text (nothing before, nothing after;
    /// case and a closing full stop aside). Typed content must be what was said, no more.
    FieldAdds(String),
    /// The app in front or the page address is one of these names: what an open step was told
    /// to open, as said and as the machine calls it (the evidence must cite the goal's words).
    Named(Vec<String>),
    /// The focused text field is empty.
    FieldEmpty,
    /// Some element has a label (or value) containing this text.
    ElementHas(String),
    /// No element has a label containing this text any more.
    ElementGone(String),
    /// The like control shows the liked state (or not).
    Liked(bool),
    /// Something on screen changed.
    ScreenChanged,
    /// The state changed, not only content: the app, window (title, count, frame), page, tabs,
    /// dialogs or the focused element differ. A click or key that only moved text is a fail.
    StateChanged,
    /// The content moved or refreshed while the window stayed the same (a scroll).
    ContentScrolled,
    /// The element clicked (by ref, read before) changed its own state or went away, elements
    /// appeared or went away (a pane opened), or the state changed (see `StateChanged`). Text that
    /// only changed in place somewhere else is not enough.
    ClickEffect(Option<String>),
    /// A read-only getter now answers this (numbers within `tol`).
    Reading {
        /// The getter tool.
        tool: String,
        /// The field of its answer.
        key: String,
        /// The expected value.
        want: serde_json::Value,
        /// Allowed difference for numbers.
        tol: f64,
    },
    /// A read-only getter's number moved up (`true`) or down (`false`) since before.
    ReadingMoved {
        /// The getter tool.
        tool: String,
        /// The field of its answer.
        key: String,
        /// Direction.
        up: bool,
    },
    /// At least one of these holds.
    AnyOf(Vec<Post>),
    /// The document in front is saved: no dialog is open, the title has no edited mark and does
    /// not still say "untitled".
    Saved,
    /// The item that was clicked is what opened: the page address holds its address part, or the
    /// title or a heading is exactly its name (a name that only starts with it is another item).
    OpenedItem {
        /// The name of the item.
        lead: String,
        /// The address part of its label, when it has one.
        addr: String,
    },
    /// The app was running before and is not running now.
    AppClosed(String),
    /// The window that was in front is gone: fewer windows, or another title.
    WindowClosed,
    /// The open chat is headed by a name that matches what the user said (spoken, so the match
    /// tolerates how names sound: "Ryan Bains" for "Aaryan Bains").
    ChatHeaderLike(String),
    /// A results list for this query is on screen: the query is in the title, the address or the
    /// search field, and the list has at least two result rows.
    ResultsFor(String),
    /// Media is playing: a control labelled pause, or an element that says playing.
    Playing,
}

/// Result of one check.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    /// Positive evidence that the postcondition holds.
    Pass(String),
    /// The state contradicts it (or nothing changed).
    Fail(String),
    /// The state could not be read, so nothing can be said.
    Unknown(String),
}

impl Check {
    /// Whether this is a pass.
    pub fn passed(&self) -> bool {
        matches!(self, Check::Pass(_))
    }
}

/// Whether two names are the same name (spaces, case and punctuation aside; a small typo is
/// tolerated for names of six letters or more).
pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || (a.len().min(b.len()) >= 6 && similarity(&a, &b) >= 0.9)
}

/// Whether an app name matches a spoken or resolved one ("Google Chrome" and "Chrome").
pub fn same_app(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    !a.is_empty()
        && !b.is_empty()
        && (a == b || (a.len() >= 4 && b.contains(&a)) || (b.len() >= 4 && a.contains(&b)))
}

/// Sites that send a visitor to another address (the web, not an app: one line per brand move).
const REDIRECTS: &[(&str, &str)] = &[("twitter.com", "x.com"), ("fb.com", "facebook.com")];

/// Whether a page address is the site `want` names, redirects included.
pub fn same_site_url(url: &str, want: &str) -> bool {
    let (u, w) = (url.to_lowercase(), want.to_lowercase());
    if u.contains(&w) {
        return true;
    }
    REDIRECTS.iter().any(|(from, to)| {
        (w.contains(from) && u.contains(&w.replace(from, to)))
            || (w.contains(to) && u.contains(&w.replace(to, from)))
    })
}

fn has_text(o: &Observation, needle: &str) -> Option<bool> {
    let n = needle.to_lowercase();
    let els = o.elements.as_ref()?;
    Some(
        els.iter()
            .any(|e| e.label.to_lowercase().contains(&n) || e.value.to_lowercase().contains(&n)),
    )
}

fn click_effect(r: Option<&str>, before: &Observation, after: &Observation) -> Check {
    use Check::{Fail, Pass, Unknown};
    match before.state_differs(after) {
        Some(true) => return Pass("the window or page changed".into()),
        None if after.is_blind() => return Unknown("the screen could not be read".into()),
        None => return Unknown("nothing to compare with".into()),
        Some(false) => {}
    }
    // Same window and page: a pane that opened or closed (elements appeared or went away) shows
    // it; text that only changed in place (a ticker, a counter) does not.
    if let (Some(b), Some(a)) = (&before.elements, &after.elements) {
        if a.len() != b.len() {
            return Pass("elements appeared or went away".into());
        }
    }
    // Otherwise the clicked element itself must show it (a toggle, a selection, a
    // field that took focus, a control that went away).
    let (Some(b), Some(a), Some(r)) = (&before.elements, &after.elements, r) else {
        return Fail("the window and page are as they were".into());
    };
    let Some(t) = b.iter().find(|e| e.r#ref == r) else {
        return Fail("the window and page are as they were".into());
    };
    let near = |e: &nf_screen::Element| match (e.frame, t.frame) {
        (Some(x), Some(y)) => (x.0 - y.0).abs() <= 4 && (x.1 - y.1).abs() <= 4,
        _ => false,
    };
    let same = a
        .iter()
        .find(|e| e.role == t.role && e.label == t.label && near(e));
    match same {
        None => Pass("the clicked element changed or went away".into()),
        Some(e) if e.value != t.value || e.selected != t.selected || e.focused != t.focused => {
            Pass("the clicked element changed state".into())
        }
        Some(_) => Fail("the clicked element is as it was".into()),
    }
}

/// Evaluate `post` against the state before and after the action.
pub fn check(post: &Post, before: &Observation, after: &Observation) -> Check {
    use Check::{Fail, Pass, Unknown};
    match post {
        Post::FrontIs(app) => match &after.front_app {
            None => Unknown("the front app could not be read".into()),
            Some(f) if same_app(f, app) => Pass(format!("{f} is in front")),
            Some(f) => Fail(format!("{f} is in front, not {app}")),
        },
        Post::AppGone(app) => match &after.running {
            None => Unknown("the running apps could not be read".into()),
            Some(r) if r.iter().any(|n| same_app(n, app)) => {
                Fail(format!("{app} is still running"))
            }
            Some(_) => Pass(format!("{app} is not running")),
        },
        Post::OpenedItem { lead, addr } => check_opened(lead, addr, after),
        Post::AppClosed(app) => match (&before.running, &after.running) {
            (Some(b), Some(a)) => {
                if !b.iter().any(|n| same_app(n, app)) {
                    Fail(format!(
                        "{app} was not running, so there was nothing to close"
                    ))
                } else if a.iter().any(|n| same_app(n, app)) {
                    Fail(format!("{app} is still running"))
                } else {
                    Pass(format!("{app} was running and is closed"))
                }
            }
            _ => Unknown("the running apps could not be read".into()),
        },
        Post::WindowTitleHas(t) => match &after.window_title {
            None => Unknown("the window title could not be read".into()),
            Some(w) if w.to_lowercase().contains(&t.to_lowercase()) => {
                Pass(format!("the window is \"{w}\""))
            }
            Some(w) => Fail(format!("the window is \"{w}\", not \"{t}\"")),
        },
        Post::ElementHasLoose(t) => match after.elements.as_ref() {
            None => Unknown("the screen could not be read".into()),
            Some(els) => {
                let want: String = norm(t).chars().take(40).collect();
                if els
                    .iter()
                    .any(|e| norm(&e.label).contains(&want) || norm(&e.value).contains(&want))
                {
                    Pass(format!("\"{}\" is on screen", t.trim()))
                } else {
                    Fail(format!("\"{}\" is not on screen", t.trim()))
                }
            }
        },
        Post::UrlHas(t) => match &after.url {
            None => Unknown("the page address could not be read".into()),
            Some(u) if same_site_url(u, t) => Pass(format!("at {u}")),
            Some(u) => Fail(format!("the page is {u}, not {t}")),
        },
        Post::UrlOrNewTab(t) => match &after.url {
            Some(_) => check(&Post::UrlHas(t.clone()), before, after),
            None => check(&Post::TabDelta(1), before, after),
        },
        Post::TabDelta(d) => match (before.tab_count, after.tab_count) {
            (Some(b), Some(a)) if a as i64 - b as i64 == i64::from(*d) => {
                Pass(format!("tabs went from {b} to {a}"))
            }
            (Some(b), Some(a)) => Fail(format!("tabs went from {b} to {a}, wanted {d:+}")),
            _ => Unknown("the tab count could not be read".into()),
        },
        Post::ActiveTabChanged => match (before.active_tab, after.active_tab) {
            (Some(b), Some(a)) if a != b => Pass(format!("tab {} is active now", a + 1)),
            (Some(_), Some(_)) => Fail("the same tab is active".into()),
            _ => Unknown("the active tab could not be read".into()),
        },
        Post::ActiveTabIs(n) => match after.active_tab {
            Some(a) if a + 1 == *n => Pass(format!("tab {n} is active")),
            Some(a) => Fail(format!("tab {} is active, not {n}", a + 1)),
            None => Unknown("the active tab could not be read".into()),
        },
        Post::SheetAppeared => match (before.modals(), after.modals()) {
            (Some(b), Some(a)) if a.len() > b.len() => Pass("a dialog appeared".into()),
            (Some(_), Some(_)) => Fail("no new dialog".into()),
            _ => Unknown("the dialogs could not be read".into()),
        },
        Post::NoModal => match after.modals() {
            Some(m) if m.is_empty() => Pass("no dialog is open".into()),
            Some(m) => Fail(format!("the dialog \"{}\" is open", m[0].title)),
            None => Unknown("the dialogs could not be read".into()),
        },
        Post::ChatHeaderIs(name) => match after.chat_header() {
            None => Unknown("the chat header could not be read".into()),
            Some(h) if same_name(&h, name) => Pass(format!("the chat is {h}")),
            Some(h) => Fail(format!("the chat is {h}, not {name}")),
        },
        Post::FieldHolds(text) => {
            if after.field_is_secret() {
                return Unknown("the field is a password field".into());
            }
            match after.focused_field() {
                None if after.elements.is_none() => Unknown("the field could not be read".into()),
                None => Fail("no text field has focus".into()),
                Some(f) if squash_ws(&f.value).contains(&squash_ws(text)) => {
                    Pass("the field holds the text".into())
                }
                Some(f) => Fail(format!("the field holds \"{}\"", f.value)),
            }
        }
        Post::FieldAdds(text) => {
            if after.field_is_secret() {
                return Unknown("the field is a password field".into());
            }
            match after.focused_field() {
                None if after.elements.is_none() => Unknown("the field could not be read".into()),
                None => Fail("no text field has focus".into()),
                Some(f) => {
                    let now = squash_ws(&f.value);
                    let was = before
                        .focused_field()
                        .map(|x| squash_ws(&x.value))
                        .unwrap_or_default();
                    let added = if !was.is_empty() && now.starts_with(&was) {
                        now[was.len()..].trim().to_string()
                    } else {
                        now.clone()
                    };
                    if same_text(&added, text) {
                        Pass("the field holds exactly the text".into())
                    } else {
                        Fail(format!(
                            "the field holds \"{added}\", which is not just \"{}\"",
                            squash_ws(text)
                        ))
                    }
                }
            }
        }
        Post::Named(names) => {
            if after.front_app.is_none() && after.url.is_none() {
                return Unknown("the front app and the page could not be read".into());
            }
            let front = after.front_app.clone().unwrap_or_default();
            let url = after.url.clone().unwrap_or_default();
            let hit = names.iter().any(|n| {
                let n = n.trim();
                !n.is_empty()
                    && (same_app(&front, n)
                        || (!url.is_empty()
                            && (same_site_url(
                                &url,
                                &format!("{}.com", n.trim_end_matches(".com")),
                            ) || same_site_url(&url, n))))
            });
            if hit {
                Pass(format!(
                    "{} is what was asked for",
                    if url.is_empty() { front } else { url }
                ))
            } else {
                Fail(format!(
                    "{} is in front, which is not \"{}\"",
                    if front.is_empty() { url } else { front },
                    names.first().cloned().unwrap_or_default()
                ))
            }
        }
        Post::FieldEmpty => {
            if after.field_is_secret() {
                return Unknown("the field is a password field".into());
            }
            match after.focused_field() {
                None if after.elements.is_none() => Unknown("the field could not be read".into()),
                // A field that lost focus is not evidence it was emptied.
                None => Unknown("no text field has focus".into()),
                Some(f) if f.value.trim().is_empty() => Pass("the field is empty".into()),
                Some(f) => Fail(format!("the field still holds \"{}\"", f.value)),
            }
        }
        Post::ElementHas(t) => match has_text(after, t) {
            None => Unknown("the screen could not be read".into()),
            Some(true) => Pass(format!("\"{t}\" is on screen")),
            Some(false) => Fail(format!("\"{t}\" is not on screen")),
        },
        Post::ElementGone(t) => match has_text(after, t) {
            None => Unknown("the screen could not be read".into()),
            Some(false) => Pass(format!("\"{t}\" is gone")),
            Some(true) => Fail(format!("\"{t}\" is still on screen")),
        },
        Post::Liked(want) => match after.elements.as_ref() {
            None => Unknown("the screen could not be read".into()),
            Some(els) => match find_like(els) {
                LikeState::NotFound => Unknown("no like control found".into()),
                LikeState::On { .. } if *want => Pass("it shows as liked".into()),
                LikeState::Off { .. } if !*want => Pass("it shows as not liked".into()),
                _ => Fail(format!(
                    "it does not show as {}",
                    if *want { "liked" } else { "not liked" }
                )),
            },
        },
        Post::ScreenChanged => match before.same_as(after) {
            None if after.is_blind() => Unknown("the screen could not be read".into()),
            None => Unknown("nothing to compare with".into()),
            Some(true) => Fail("nothing on screen changed".into()),
            Some(false) => Pass("the screen changed".into()),
        },
        Post::StateChanged => match before.state_differs(after) {
            None if after.is_blind() => Unknown("the screen could not be read".into()),
            None => Unknown("nothing to compare with".into()),
            Some(true) => Pass("the window or page changed".into()),
            Some(false) => Fail("the window and page are as they were".into()),
        },
        Post::ContentScrolled => match (&before.elements, &after.elements) {
            (Some(_), Some(_)) => {
                if before.window_title != after.window_title
                    || before.front_app != after.front_app
                    || before.url != after.url
                {
                    Fail("the window changed instead of the content moving".into())
                } else if before.same_as(after) == Some(true) {
                    Fail("the content did not move".into())
                } else {
                    Pass("the content moved".into())
                }
            }
            _ => Unknown("the screen could not be read".into()),
        },
        Post::ClickEffect(r) => click_effect(r.as_deref(), before, after),
        Post::Reading {
            tool,
            key,
            want,
            tol,
        } => match after.reading(tool, key) {
            None => Unknown(format!("{tool} could not be read")),
            Some(got) => {
                let ok = match (got.as_f64(), want.as_f64()) {
                    (Some(g), Some(w)) => (g - w).abs() <= *tol,
                    _ => got == want,
                };
                if ok {
                    Pass(format!("{key} reads {got}"))
                } else {
                    Fail(format!("{key} reads {got}, not {want}"))
                }
            }
        },
        Post::ReadingMoved { tool, key, up } => {
            match (
                before.reading(tool, key).and_then(|v| v.as_f64()),
                after.reading(tool, key).and_then(|v| v.as_f64()),
            ) {
                (Some(b), Some(a)) if (a > b) == *up && a != b => {
                    Pass(format!("{key} went from {b} to {a}"))
                }
                (Some(b), Some(a)) => Fail(format!("{key} went from {b} to {a}")),
                _ => Unknown(format!("{tool} could not be read")),
            }
        }
        Post::Saved => check_saved(after),
        Post::WindowClosed if after.is_blind() || after.front_app.is_none() => {
            Unknown("the screen could not be read".into())
        }
        Post::WindowClosed => match (before.window_count, after.window_count) {
            (Some(b), Some(a)) if a < b => Pass(format!("windows went from {b} to {a}")),
            _ => match (&before.window_title, &after.window_title) {
                (Some(b), Some(a)) if b != a => Pass(format!("the window is \"{a}\" now")),
                (Some(_), None) => Pass("no window is left".into()),
                (Some(b), Some(_)) => Fail(format!("the window \"{b}\" is still open")),
                _ => Unknown("the windows could not be read".into()),
            },
        },
        Post::ChatHeaderLike(spoken) => match after.chat_header() {
            None => Unknown("the chat header could not be read".into()),
            Some(h) if header_matches(spoken, &h) => Pass(format!("the chat is {h}")),
            Some(h) => Fail(format!("the chat is {h}, not what was said")),
        },
        Post::ResultsFor(q) => check_results(q, after),
        Post::Playing => match after.elements.as_ref() {
            None => Unknown("the screen could not be read".into()),
            Some(els) => {
                let on = els.iter().any(|e| {
                    let l = e.label.to_lowercase();
                    l.starts_with("pause") || l == "playing" || e.value.to_lowercase() == "playing"
                });
                if on {
                    Pass("a pause control shows, so it is playing".into())
                } else {
                    Fail("nothing shows that it is playing".into())
                }
            }
        },
        Post::AnyOf(list) => {
            let rs: Vec<Check> = list.iter().map(|p| check(p, before, after)).collect();
            if let Some(p) = rs.iter().find(|r| r.passed()) {
                return p.clone();
            }
            if rs.iter().all(|r| matches!(r, Fail(_))) {
                let why: Vec<String> = rs
                    .into_iter()
                    .filter_map(|r| if let Fail(w) = r { Some(w) } else { None })
                    .collect();
                return Fail(why.join("; "));
            }
            Unknown("some facts could not be read".into())
        }
    }
}

/// Whitespace collapsed to single spaces (a tree flattens line breaks).
fn squash_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A text as compared for "is this what was said": words squashed, case folded, quotes and a
/// closing full stop, comma or question mark left out.
pub fn plain_text(s: &str) -> String {
    squash_ws(s)
        .to_lowercase()
        .trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '.' | ',' | ';' | '!' | '?' | '\u{201c}' | '\u{201d}' | '`'
            ) || c.is_whitespace()
        })
        .to_string()
}

/// Whether two texts are the same words (see [`plain_text`]).
pub fn same_text(a: &str, b: &str) -> bool {
    plain_text(a) == plain_text(b)
}

/// Whether a window title carries the "edited" mark of an unsaved document.
pub fn has_edit_mark(title: &str) -> bool {
    let t = title.trim();
    t.starts_with(['*', '\u{2022}', '\u{25cf}'])
        || t.ends_with('*')
        || t.to_lowercase().contains("edited")
}

fn check_opened(lead: &str, addr: &str, after: &Observation) -> Check {
    use Check::{Fail, Pass, Unknown};
    if after.is_blind() {
        return Unknown("the screen could not be read".into());
    }
    let l = lead.trim().to_lowercase();
    if !addr.trim().is_empty() {
        if let Some(u) = &after.url {
            if u.to_lowercase().contains(&addr.trim().to_lowercase()) {
                return Pass(format!("the page is {u}"));
            }
        }
    }
    let delimited = |t: &str| {
        let t = t.trim().to_lowercase();
        t == l
            || t.strip_prefix(&l).is_some_and(|r| {
                r.starts_with([' ', '/', '|', '-', '\u{2014}'])
                    && r.trim_start().starts_with(['/', '|', '-', '\u{2014}'])
            })
    };
    if after.window_title.as_deref().is_some_and(delimited) {
        return Pass(format!(
            "the window is \"{}\"",
            after.window_title.clone().unwrap_or_default()
        ));
    }
    if let Some(els) = &after.elements {
        if els
            .iter()
            .any(|e| e.role == "Heading" && e.label.trim().to_lowercase() == l)
        {
            return Pass(format!("the heading is \"{lead}\""));
        }
    }
    Fail(format!("\"{lead}\" is not what opened"))
}

fn check_saved(after: &Observation) -> Check {
    use Check::{Fail, Pass, Unknown};
    match after.modals() {
        Some(m) if !m.is_empty() => {
            return Fail(format!("the dialog \"{}\" is still open", m[0].title))
        }
        None => return Unknown("the dialogs could not be read".into()),
        Some(_) => {}
    }
    match &after.window_title {
        None => Unknown("the window title could not be read".into()),
        Some(t) if has_edit_mark(t) => {
            Fail(format!("the title \"{t}\" still shows unsaved changes"))
        }
        Some(t) if t.to_lowercase().contains("untitled") && !t.contains('.') => {
            Fail(format!("the document is still untitled (\"{t}\")"))
        }
        Some(t) => Pass(format!("saved: the title is \"{t}\" with no edited mark")),
    }
}

/// Whether the header of a chat is the person the user named (by name or by sound, first or
/// last name alone included).
fn header_matches(spoken: &str, header: &str) -> bool {
    same_name(spoken, header)
        || crate::task::contacts::pick(spoken, &[header.to_string()]).is_some()
}

fn check_results(q: &str, after: &Observation) -> Check {
    use Check::{Fail, Pass, Unknown};
    let Some(els) = after.elements.as_ref() else {
        return Unknown("the screen could not be read".into());
    };
    let words: Vec<String> = q
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(str::to_string)
        .collect();
    if words.is_empty() {
        return Unknown("no query to look for".into());
    }
    let hay = format!(
        "{} {} {}",
        after.window_title.clone().unwrap_or_default(),
        after.url.clone().unwrap_or_default(),
        els.iter()
            .filter(|e| e.is_text_input())
            .map(|e| e.value.clone())
            .collect::<Vec<_>>()
            .join(" ")
    )
    .to_lowercase()
    .replace(['+', '%'], " ");
    let hits = words.iter().filter(|w| hay.contains(w.as_str())).count();
    let rows = els
        .iter()
        .filter(|e| matches!(e.role.as_str(), "Link" | "Row" | "ListItem" | "Cell"))
        .count();
    if hits * 2 < words.len() {
        Fail(format!("the page is not about \"{q}\""))
    } else if rows < 2 {
        Fail("no results list is on screen".into())
    } else {
        Pass(format!("results for \"{q}\" ({rows} rows)"))
    }
}

/// How a set of checks adds up.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Every check passed.
    Verified(Vec<String>),
    /// A check failed: the action did not do what it should.
    Blocked(String),
    /// Nothing failed but something could not be read.
    Unknown(String),
}

/// Combine checks: any fail blocks, any unknown without a fail is unknown, else verified.
pub fn combine(results: Vec<Check>) -> Verdict {
    let mut ok = Vec::new();
    let mut unknown: Option<String> = None;
    for r in results {
        match r {
            Check::Fail(w) => return Verdict::Blocked(w),
            Check::Unknown(w) => {
                unknown.get_or_insert(w);
            }
            Check::Pass(w) => ok.push(w),
        }
    }
    match unknown {
        Some(w) => Verdict::Unknown(w),
        None => Verdict::Verified(ok),
    }
}

/// Buttons a recovery may press without asking the user. Only ways of leaving a dialog without
/// doing anything: nothing here agrees to, replaces, deletes, sends, quits or discards.
const SAFE_DISMISS: &[&str] = &[
    "not now",
    "later",
    "remind me later",
    "maybe later",
    "dismiss",
    "close",
    "cancel",
    "no thanks",
    "skip",
    "got it",
    "ok",
    "okay",
];

/// Words in a dialog that make even "OK" or "Close" unsafe to press: the dialog is about
/// something the user must decide.
const SENSITIVE: &[&str] = &[
    "delete",
    "erase",
    "replace",
    "overwrite",
    "discard",
    "save",
    "send",
    "quit",
    "sign out",
    "log out",
    "password",
    "install",
    "allow",
    "permission",
    "pay",
    "purchase",
    "buy",
    "subscribe",
    "format",
    "restart",
    "shut down",
    "reset",
    "remove",
    "empty",
];

/// The button to press to leave an unexpected dialog, when pressing it is safe. `None` means hand
/// back to the user.
pub fn dismiss_button(m: &Modal) -> Option<String> {
    let blob = format!("{} {}", m.title, m.text).to_lowercase();
    if SENSITIVE.iter().any(|w| blob.contains(w)) {
        // Only a plain Cancel stays safe on a dialog about something sensitive: it undoes.
        return m
            .buttons
            .iter()
            .find(|(_, l)| l.trim().eq_ignore_ascii_case("cancel"))
            .map(|(r, _)| r.clone());
    }
    for want in SAFE_DISMISS {
        if let Some((r, _)) = m
            .buttons
            .iter()
            .find(|(_, l)| l.trim().eq_ignore_ascii_case(want))
        {
            return Some(r.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    fn obs(title: &str, tree: &str) -> Observation {
        Observation {
            front_app: Some("Notes".into()),
            window_title: Some(title.into()),
            elements: Some(nf_screen::parse_tree(tree)),
            ..Default::default()
        }
    }

    const PAGE: &str = "e1 Window \"W\" @0,0,100,100\n e2 Button \"Save\" @10,10,40,20\n e3 StaticText \"Row 0\" @10,50,40,20";

    #[test]
    fn a_click_needs_a_state_change_or_its_own_element_to_change() {
        let before = obs("Doc", PAGE);
        // Only some other text refreshed: not evidence.
        let other = obs("Doc", &PAGE.replace("Row 0", "Row 1"));
        assert!(matches!(
            check(&Post::ClickEffect(Some("e2".into())), &before, &other),
            Check::Fail(_)
        ));
        // The title changed.
        assert!(check(
            &Post::ClickEffect(Some("e2".into())),
            &before,
            &obs("Doc *", PAGE)
        )
        .passed());
        // The clicked button is gone.
        let gone = obs(
            "Doc",
            "e1 Window \"W\" @0,0,100,100\n e3 StaticText \"Row 0\" @10,50,40,20",
        );
        assert!(check(&Post::ClickEffect(Some("e2".into())), &before, &gone).passed());
        // A coordinate click has only the page-level evidence.
        assert!(matches!(
            check(&Post::ClickEffect(None), &before, &other),
            Check::Fail(_)
        ));
    }

    #[test]
    fn a_scroll_moves_content_and_leaves_the_window_alone() {
        let before = obs("Doc", PAGE);
        let moved = obs("Doc", &PAGE.replace("Row 0", "Row 5"));
        assert!(check(&Post::ContentScrolled, &before, &moved).passed());
        assert!(matches!(
            check(&Post::ContentScrolled, &before, &before.clone()),
            Check::Fail(_)
        ));
        assert!(matches!(
            check(&Post::ContentScrolled, &before, &obs("Other", PAGE)),
            Check::Fail(_)
        ));
    }

    #[test]
    fn a_getter_reading_proves_a_setting() {
        let mut after = Observation::default();
        after
            .readings
            .push(("audio_get_volume".into(), serde_json::json!({"volume": 31})));
        let p = Post::Reading {
            tool: "audio_get_volume".into(),
            key: "volume".into(),
            want: serde_json::json!(30),
            tol: 2.0,
        };
        assert!(check(&p, &Observation::default(), &after).passed());
        let none = Observation::default();
        assert!(matches!(check(&p, &none, &none), Check::Unknown(_)));
        after.readings[0].1 = serde_json::json!({"volume": 50});
        assert!(matches!(check(&p, &none, &after), Check::Fail(_)));
    }

    use super::*;
    use nf_screen::parse_tree;

    fn tree(t: &str) -> Observation {
        Observation {
            elements: Some(parse_tree(t)),
            ..Default::default()
        }
    }

    #[test]
    fn a_field_must_gain_exactly_the_typed_text() {
        let field = |v: &str| {
            tree(&format!(
                "e1 TextField \"Body\" =\"{v}\" @0,0,5,5 [focused]"
            ))
        };
        let none = field("");
        let want = Post::FieldAdds("renew the library card".into());
        assert!(check(&want, &none, &field("renew the library card")).passed());
        // case and a closing full stop are not a difference
        assert!(check(&want, &none, &field("Renew the library card.")).passed());
        // a pointing word left in, or a word dropped, is
        assert!(matches!(
            check(&want, &none, &field("this renew the library card")),
            Check::Fail(_)
        ));
        assert!(matches!(
            check(&want, &none, &field("renew the library")),
            Check::Fail(_)
        ));
        // text that was there before does not count against it
        let before = field("first line");
        assert!(check(&want, &before, &field("first line renew the library card")).passed());
    }

    #[test]
    fn front_app_needs_the_reading() {
        let b = Observation::default();
        let mut a = Observation::default();
        assert!(matches!(
            check(&Post::FrontIs("Safari".into()), &b, &a),
            Check::Unknown(_)
        ));
        a.front_app = Some("Google Chrome".into());
        assert!(check(&Post::FrontIs("Chrome".into()), &b, &a).passed());
        assert!(matches!(
            check(&Post::FrontIs("Safari".into()), &b, &a),
            Check::Fail(_)
        ));
    }

    #[test]
    fn unchanged_screen_is_a_fail_not_a_pass() {
        let a = tree("e1 Button \"Go\" @0,0,5,5");
        assert!(matches!(
            check(&Post::ScreenChanged, &a, &a.clone()),
            Check::Fail(_)
        ));
        let b = tree("e1 Button \"Stop\" @0,0,5,5");
        assert!(check(&Post::ScreenChanged, &a, &b).passed());
        assert!(matches!(
            check(
                &Post::ScreenChanged,
                &Observation::default(),
                &Observation::default()
            ),
            Check::Unknown(_)
        ));
    }

    #[test]
    fn tab_delta_and_unread_tabs() {
        let b = Observation {
            tab_count: Some(3),
            ..Default::default()
        };
        let a = Observation {
            tab_count: Some(4),
            ..Default::default()
        };
        assert!(check(&Post::TabDelta(1), &b, &a).passed());
        assert!(matches!(check(&Post::TabDelta(-1), &b, &a), Check::Fail(_)));
        assert!(matches!(
            check(&Post::TabDelta(1), &Observation::default(), &a),
            Check::Unknown(_)
        ));
    }

    #[test]
    fn the_field_must_hold_the_typed_text() {
        let a = tree("e1 TextField \"Message\" =\"hello there\" @0,0,5,5 [focused]");
        let b = Observation::default();
        assert!(check(&Post::FieldHolds("hello there".into()), &b, &a).passed());
        assert!(matches!(
            check(&Post::FieldHolds("bye".into()), &b, &a),
            Check::Fail(_)
        ));
        let s = tree("e1 SecureTextField \"Password\" @0,0,5,5 [focused]");
        assert!(matches!(
            check(&Post::FieldHolds("x".into()), &b, &s),
            Check::Unknown(_)
        ));
        let none = tree("e1 Button \"x\"");
        assert!(matches!(
            check(&Post::FieldHolds("x".into()), &b, &none),
            Check::Fail(_)
        ));
    }

    #[test]
    fn chat_header_must_equal_the_contact() {
        let b = Observation::default();
        let a = tree("e1 Heading \"Alex Rao\"");
        assert!(check(&Post::ChatHeaderIs("alex rao".into()), &b, &a).passed());
        assert!(matches!(
            check(&Post::ChatHeaderIs("Alex Roy".into()), &b, &a),
            Check::Fail(_)
        ));
    }

    #[test]
    fn sheet_appeared_needs_a_new_one() {
        let b = tree("e1 Window");
        let a = tree("e1 Window\n e2 Sheet \"Save?\"");
        assert!(check(&Post::SheetAppeared, &b, &a).passed());
        assert!(matches!(
            check(&Post::SheetAppeared, &a, &a.clone()),
            Check::Fail(_)
        ));
        assert!(matches!(check(&Post::NoModal, &b, &a), Check::Fail(_)));
    }

    #[test]
    fn a_wrong_readable_address_is_a_fail_even_with_a_new_tab() {
        let b = Observation {
            tab_count: Some(2),
            ..Default::default()
        };
        let a = Observation {
            tab_count: Some(3),
            url: Some("https://wrong.example/".into()),
            ..Default::default()
        };
        let p = Post::UrlOrNewTab("youtube.com".into());
        assert!(matches!(check(&p, &b, &a), Check::Fail(_)));
        let a = Observation {
            tab_count: Some(3),
            ..Default::default()
        };
        assert!(check(&p, &b, &a).passed());
    }

    #[test]
    fn any_of_and_combine() {
        let b = Observation::default();
        let a = Observation {
            url: Some("https://x.com/a".into()),
            tab_count: Some(2),
            ..Default::default()
        };
        let p = Post::AnyOf(vec![Post::UrlHas("x.com".into()), Post::TabDelta(1)]);
        assert!(check(&p, &b, &a).passed());
        let v = combine(vec![Check::Pass("a".into()), Check::Unknown("b".into())]);
        assert!(matches!(v, Verdict::Unknown(_)));
        let v = combine(vec![Check::Unknown("b".into()), Check::Fail("c".into())]);
        assert_eq!(v, Verdict::Blocked("c".into()));
    }

    #[test]
    fn dismiss_only_pressing_buttons_that_change_nothing() {
        let m = |text: &str, buttons: &[&str]| Modal {
            role: "Sheet".into(),
            title: String::new(),
            text: text.into(),
            buttons: buttons
                .iter()
                .enumerate()
                .map(|(i, b)| (format!("e{i}"), (*b).into()))
                .collect(),
        };
        assert_eq!(
            dismiss_button(&m("Turn on notifications?", &["Allow", "Not Now"])).as_deref(),
            Some("e1")
        );
        assert_eq!(
            dismiss_button(&m(
                "Do you want to save changes?",
                &["Save", "Cancel", "Don't Save"]
            ))
            .as_deref(),
            Some("e1")
        );
        assert_eq!(
            dismiss_button(&m("Replace the file?", &["Replace", "Stop"])),
            None
        );
        assert_eq!(dismiss_button(&m("Keyboard setup", &["Continue"])), None);
        assert_eq!(
            dismiss_button(&m("Update available", &["Install", "Later"])).as_deref(),
            Some("e1")
        );
    }
}

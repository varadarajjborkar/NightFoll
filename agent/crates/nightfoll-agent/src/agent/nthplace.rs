//! "Open the third app from the dock", "click on the second one in the bookmarks bar", "open the
//! portal from my bookmarks": a thing by its number or its name in a row the user can count. The
//! row is read from the machine, so the number is counted and never guessed from a picture.

use super::sense::Sense;
use super::*;
use nf_screen::Element;

/// The rows that are counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Dock,
    Bookmarks,
}

/// Which one of the row was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Which {
    /// From the left, 1 is the first; negative from the right, -1 is the last.
    Nth(i64),
    /// The words that may be its name.
    Named(Vec<String>),
}

const NTH: &[&str] = &[
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
    "eleventh", "twelfth",
];
const COUNT: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// "Third", "3rd", "number three", "the second last", "second from the right".
fn number(w: &[String]) -> Option<i64> {
    let plain = |x: &str| -> Option<i64> {
        let digits = x.trim_end_matches(|c: char| c.is_alphabetic());
        let n = NTH.iter().position(|n| *n == x).map(|i| i as i64 + 1);
        n.or_else(|| {
            (digits.len() < x.len() && matches!(&x[digits.len()..], "st" | "nd" | "rd" | "th"))
                .then(|| digits.parse().ok())
                .flatten()
        })
    };
    let has = |a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    let from_end = has("the", "right") || has("the", "end") || has("right", "side");
    let last = w.iter().any(|x| x == "last" || x == "rightmost");
    let n = w.iter().find_map(|x| plain(x)).or_else(|| {
        let i = w.iter().position(|x| x == "number")?;
        let x = w.get(i + 1)?;
        x.parse()
            .ok()
            .or_else(|| COUNT.iter().position(|c| c == x).map(|i| i as i64 + 1))
    });
    match (n, last) {
        (Some(n), true) if n > 0 => Some(-n),
        (Some(n), false) if n > 0 => Some(if from_end { -n } else { n }),
        (None, true) => Some(-1),
        _ => None,
    }
}

/// The place and the thing a request means. `None` for anything that is no opening of one thing.
fn asked(text: &str) -> Option<(Which, Place)> {
    const OPENS: &[&str] = &[
        "open", "click", "select", "launch", "press", "start", "go", "switch", "choose", "pick",
        "hit", "tap", "show", "run", "visit", "get",
    ];
    const NOT: &[&str] = &[
        "remove", "delete", "add", "pin", "unpin", "move", "drag", "close", "quit", "hide", "put",
        "take", "rename", "edit", "and", "then", "don't", "not", "how", "what", "which", "why",
        "is", "are", "many",
    ];
    let w = words(text);
    let at = w.iter().position(|x| {
        x == "dock" || x.starts_with("bookmark") || (x == "favorites" || x == "favourites")
    })?;
    let place = if w[at] == "dock" {
        Place::Dock
    } else {
        Place::Bookmarks
    };
    let verb = w.iter().position(|x| OPENS.contains(&x.as_str()))?;
    // "What is the third app in the dock" asks; "can you see the dock and ..." is two things.
    if w[verb..].iter().any(|x| NOT.contains(&x.as_str()))
        || w[..verb].iter().any(|x| NOT[..14].contains(&x.as_str()))
        || w.len() - verb > 16
    {
        return None;
    }
    if let Some(n) = number(&w[verb..]) {
        return Some((Which::Nth(n), place));
    }
    // "Open the college portal from my bookmarks": the name stands before the place.
    if place == Place::Dock || at <= verb + 1 {
        return None;
    }
    let name: Vec<String> = w[verb + 1..at]
        .iter()
        .filter(|x| {
            !matches!(
                x.as_str(),
                "the"
                    | "a"
                    | "my"
                    | "on"
                    | "in"
                    | "from"
                    | "of"
                    | "to"
                    | "up"
                    | "uh"
                    | "um"
                    | "please"
                    | "page"
                    | "site"
                    | "link"
                    | "one"
                    | "that"
                    | "this"
                    | "option"
            )
        })
        .cloned()
        .collect();
    (!name.is_empty()).then_some((Which::Named(name), place))
}

/// "Go up one level", "one folder up", "go to the parent folder".
fn up_a_level(text: &str) -> bool {
    let w: Vec<String> = words(text)
        .into_iter()
        .filter(|x| {
            !matches!(
                x.as_str(),
                "uh" | "um"
                    | "please"
                    | "can"
                    | "could"
                    | "you"
                    | "now"
                    | "okay"
                    | "so"
                    | "the"
                    | "a"
                    | "just"
                    | "and"
                    | "to"
                    | "me"
                    | "back"
            )
        })
        .collect();
    let has = |x: &str| w.iter().any(|y| y == x);
    let all = w.iter().all(|x| {
        matches!(
            x.as_str(),
            "go" | "move"
                | "take"
                | "up"
                | "one"
                | "level"
                | "folder"
                | "parent"
                | "enclosing"
                | "directory"
        )
    });
    all && ((has("up") && (has("one") || has("level") || has("folder")))
        || has("parent")
        || has("enclosing"))
}

/// How long "the third one" still means one more of what was asked for by its number.
const ONE_MORE_WITHIN: Duration = Duration::from_secs(180);

const NUMBERED: &[&str] = &[
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
    "last", "1st", "2nd", "3rd", "4th", "5th", "6th",
];

/// The things a page lists, said after their number: "video" of "open the second video".
fn kind_by_number(text: &str) -> Option<String> {
    const LISTED: &[&str] = &[
        "video", "result", "image", "picture", "photo", "link", "article", "story", "post",
        "product", "book", "song", "item",
    ];
    let w = words(text);
    // "The third item in the sidebar" is counted somewhere else than on the page.
    if w.len() > 14 || elsewhere(&w) {
        return None;
    }
    w.windows(2)
        .find(|p| NUMBERED.contains(&p[0].as_str()) && LISTED.contains(&p[1].as_str()))
        .map(|p| p[1].clone())
}

/// Whether the words name a part of the window or of the screen that is no page.
fn elsewhere(w: &[String]) -> bool {
    w.iter().any(|x| {
        matches!(
            x.as_str(),
            "sidebar"
                | "toolbar"
                | "bar"
                | "dock"
                | "tab"
                | "tabs"
                | "list"
                | "menu"
                | "folder"
                | "bookmark"
                | "bookmarks"
        )
    })
}

/// "Open the third one" with the kind it stands for, when it says nothing else of it.
fn one_as(text: &str, kind: &str) -> Option<String> {
    let w = words(text);
    if w.len() > 10 || elsewhere(&w) {
        return None;
    }
    let at = w
        .windows(2)
        .position(|p| NUMBERED.contains(&p[0].as_str()) && p[1] == "one")?;
    // "The second one on the left", "the third one from the bottom" say where it is.
    let ends = w[at + 2..].iter().all(|x| {
        matches!(
            x.as_str(),
            "please" | "now" | "then" | "instead" | "for" | "me" | "as" | "well" | "too" | "here"
        )
    });
    ends.then(|| {
        let mut w = w.clone();
        w[at + 1] = kind.to_string();
        w.join(" ")
    })
}

/// "Take me to where I was before".
fn where_i_was(text: &str) -> bool {
    let t = format!(" {} ", words(text).join(" "));
    [
        " where i was ",
        " where we were ",
        " what i was on ",
        " page i was on ",
    ]
    .iter()
    .any(|p| t.contains(p))
        && words(text).len() < 14
}

/// The one a number means, counted from either end.
fn pick<T>(row: &[T], n: i64) -> Option<&T> {
    let i = if n > 0 {
        usize::try_from(n - 1).ok()?
    } else {
        row.len().checked_sub(usize::try_from(-n).ok()?)?
    };
    row.get(i)
}

/// The bookmarks of the bar from left to right: what is pressed there, without the folder of all
/// the others at its end.
fn bookmarks(els: &[Element]) -> Vec<&Element> {
    let named = |e: &Element| {
        let l = words(&e.label);
        l.iter()
            .any(|x| x.starts_with("bookmark") || x == "favorites" || x == "favourites")
    };
    let Some((at, bar)) = els.iter().enumerate().find_map(|(i, e)| {
        let f = e.frame?;
        (matches!(e.role.as_str(), "Toolbar" | "Group" | "TabGroup" | "List")
            && named(e)
            && f.2 > 200
            && (13..70).contains(&f.3))
        .then_some((i, f))
    }) else {
        return Vec::new();
    };
    // What hangs in the bar by the tree. A bubble that lies over it is not in it, and a bar inside
    // the bar (Chrome's tab groups) is no bookmark.
    let depth = els[at].depth;
    let mut nested: Option<usize> = None;
    let mut own: Vec<&Element> = Vec::new();
    for e in els[at + 1..].iter().take_while(|e| e.depth > depth) {
        if nested.is_some_and(|d| e.depth > d) {
            continue;
        }
        nested = None;
        if e.role == "Toolbar" {
            nested = Some(e.depth);
            continue;
        }
        own.push(e);
    }
    let mut row: Vec<&Element> = own
        .into_iter()
        .filter(|e| {
            matches!(
                e.role.as_str(),
                "Button" | "PopUpButton" | "MenuButton" | "Link" | "CheckBox" | "RadioButton"
            ) && !e.label.trim().is_empty()
        })
        .filter(|e| {
            e.frame
                .is_some_and(|f| f.1 >= bar.1 - 2 && f.0 + f.2 <= bar.0 + bar.2 + 2)
        })
        .filter(|e| {
            let l = words(&e.label);
            !(l.len() <= 2
                && l.last().is_some_and(|x| x == "bookmarks")
                && matches!(l[0].as_str(), "other" | "all" | "mobile"))
                && !matches!(l.first().map(String::as_str), Some("overflow" | "more"))
        })
        .collect();
    row.sort_by_key(|e| e.frame.map_or(0, |f| f.0));
    row.dedup_by(|a, b| {
        a.label == b.label
            && a.frame
                .zip(b.frame)
                .is_some_and(|(x, y)| (x.0 - y.0).abs() < 8)
    });
    row
}

/// The one bookmark that is called what was said.
fn by_name<'a>(row: &[&'a Element], name: &[String]) -> Option<&'a Element> {
    let said = name.concat();
    let squash = |e: &Element| words(e.lead()).concat();
    let one = |f: &dyn Fn(&str) -> bool| -> Option<&'a Element> {
        let mut hits = row.iter().filter(|e| f(&squash(e)));
        let first = hits.next()?;
        hits.next().is_none().then_some(*first)
    };
    one(&|l| l == said).or_else(|| {
        (said.len() > 2)
            .then(|| one(&|l| l.contains(&said)))
            .flatten()
    })
}

impl Agent {
    /// The thing meant in the Dock or among the bookmarks, or `None` to go on as before.
    pub(super) async fn nth_in_place(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        let (which, place) = asked(text)?;
        match place {
            Place::Dock => {
                let Which::Nth(n) = which else { return None };
                let apps = self.dock_apps(cancel).await;
                if apps.is_empty() {
                    return None;
                }
                rep.rules.push("own.nth_in_dock".into());
                Some(match pick(&apps, n) {
                    Some(a) => Sense::Calls(vec![ToolCall::new("app_open", json!({ "app": a }))]),
                    None => Sense::Say(format!("I count {} apps in the Dock.", apps.len())),
                })
            }
            Place::Bookmarks => {
                let front = self.refresh_front(cancel).await.unwrap_or_default();
                if !nf_chains::observe::is_browser(&front) {
                    return None;
                }
                let els = self.fresh_screen(cancel, rep).await;
                let row = bookmarks(&els);
                if row.is_empty() {
                    return None;
                }
                let hit = match &which {
                    Which::Nth(n) => pick(&row, *n).copied(),
                    Which::Named(name) => by_name(&row, name),
                };
                match (hit, which) {
                    (Some(e), _) => {
                        rep.rules.push("own.bookmark".into());
                        Some(Sense::Calls(vec![ToolCall::new(
                            "ui_click",
                            json!({ "ref": e.r#ref }),
                        )]))
                    }
                    (None, Which::Nth(_)) => {
                        rep.rules.push("own.bookmark".into());
                        Some(Sense::Say(format!(
                            "I count {} bookmarks in the bar.",
                            row.len()
                        )))
                    }
                    (None, Which::Named(_)) => None,
                }
            }
        }
    }

    /// "Open the second video", "go back", "open the third one": the third video. Only in the same
    /// app and a little while after, and never while a question of ours waits for its answer.
    pub(super) fn one_more_of_them(&self, tr: &mut Transcript, rep: &mut RequestReport) {
        let app = self.px.front().0;
        let mut g = self.kind_last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(kind) = kind_by_number(&tr.text) {
            *g = Some((kind, app, Instant::now()));
            return;
        }
        let Some((kind, at, when)) = g.as_ref() else {
            return;
        };
        if *at != app || when.elapsed() > ONE_MORE_WITHIN || self.standing_question().is_some() {
            return;
        }
        if let Some(t) = one_as(&tr.text, kind) {
            tr.text = t;
            tr.words.clear();
            rep.rules.push("own.one_more".into());
        }
    }

    /// "The third folder in the list", "the last option in the sidebar", "go up one level": what
    /// is said by its number or its spot, in any window.
    pub(super) async fn counted_in_place(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        use nf_screen::counted::{asked, find, Area, Found, Which};
        let front = self.refresh_front(cancel).await.unwrap_or_default();
        let files = matches!(front.as_str(), "Finder" | "File Explorer" | "Files");
        let mac = self.platform == Platform::MacOs;
        if files && up_a_level(text) {
            rep.rules.push("own.up_a_level".into());
            let chord = if mac { "cmd+up" } else { "alt+up" };
            return Some(Sense::Calls(vec![ToolCall::new(
                "ui_key",
                json!({ "chord": chord }),
            )]));
        }
        if let Some(s) = self.beside_the_last_press(text, cancel, rep).await {
            return Some(s);
        }
        let browser = nf_chains::observe::is_browser(&front);
        if browser && where_i_was(text) {
            rep.rules.push("own.back".into());
            let chord = if mac { "cmd+[" } else { "alt+left" };
            return Some(Sense::Calls(vec![ToolCall::new(
                "ui_key",
                json!({ "chord": chord }),
            )]));
        }
        // With files in front an app is one of them, and only there it is counted like one.
        let mut ask = asked(text).or_else(|| {
            let low = text.to_lowercase();
            (files && !low.contains("dock"))
                .then(|| asked(&low.replace("application", "item").replace("app", "item")))
                .flatten()
        })?;
        {
            let mut g = self.counted_last.lock().unwrap_or_else(|e| e.into_inner());
            if ask.area == Area::Same {
                ask.area = g.unwrap_or(Area::Content);
            }
            *g = Some(ask.area);
        }
        let mut els = self.fresh_screen(cancel, rep).await;
        // A page or a window that is still coming shows its things a moment later.
        let looks = if self.did_lately(Duration::from_secs(25)) {
            9
        } else {
            3
        };
        for _ in 0..looks {
            if find(&ask, &els).is_some() || cancel.is_cancelled() {
                break;
            }
            Self::nap(Duration::from_millis(600), cancel).await;
            self.px.bump();
            els = self.fresh_screen(cancel, rep).await;
        }
        match find(&ask, &els)? {
            Found::One(r) => {
                rep.rules.push("own.counted".into());
                self.note_page(&els, &r);
                let mut args = json!({ "ref": r });
                // In a window of files one press only selects.
                let opens = words(text)
                    .iter()
                    .any(|w| matches!(w.as_str(), "open" | "into" | "enter"));
                if files && opens && ask.area == Area::Content {
                    args["count"] = json!(2);
                }
                Some(Sense::Calls(vec![ToolCall::new("ui_click", args)]))
            }
            Found::Only(n) => {
                rep.rules.push("own.counted".into());
                // Four are in view and the fifth was asked for: it comes next.
                if let (Which::Nth(k), true) = (ask.which, browser && ask.area == Area::Content) {
                    let k = usize::try_from(k).unwrap_or(0);
                    if let Some(r) = self.count_on(&ask, k, &els, cancel, rep).await {
                        return Some(Sense::Calls(vec![ToolCall::new(
                            "ui_click",
                            json!({ "ref": r }),
                        )]));
                    }
                }
                Some(Sense::Say(format!("I count only {n} here.")))
            }
        }
    }

    /// Scroll on and go on counting until the nth is in view. What was counted before is known by
    /// its name.
    async fn count_on(
        &self,
        ask: &nf_screen::counted::Ask,
        n: usize,
        els: &[Element],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<String> {
        use nf_screen::counted::{made_like, one_list, things};
        let first = things(ask, els);
        let mut seen: Vec<String> = first.iter().map(|e| e.label.clone()).collect();
        let mut same_list = false;
        let mut still = false;
        for _ in 0..5 {
            let out = self
                .mcp
                .call_tool(
                    "ui_scroll",
                    json!({ "dy": 380 }),
                    Self::call_opts(cancel, 2500),
                )
                .await;
            if cancel.is_cancelled() {
                return None;
            }
            if !out.is_ok_and(|o| o.ok) {
                if std::mem::replace(&mut still, true) {
                    return None;
                }
                Self::nap(Duration::from_millis(900), cancel).await;
                continue;
            }
            self.px.bump();
            Self::nap(Duration::from_millis(450), cancel).await;
            let now = self.fresh_screen(cancel, rep).await;
            let mut grew = false;
            let list = things(ask, &now);
            // The menu at the head of the page was counted, and the wall of cards only came into
            // view now: the count starts at the first card.
            if !same_list && !one_list(&first, &list) {
                if let Some(model) = list.first() {
                    seen = made_like(model, els)
                        .iter()
                        .map(|e| e.label.clone())
                        .collect();
                }
            }
            same_list = true;
            let list: Vec<(String, String)> = list
                .iter()
                .map(|e| (e.label.clone(), e.r#ref.clone()))
                .collect();
            for (l, r) in list {
                if seen.contains(&l) {
                    continue;
                }
                grew = true;
                seen.push(l);
                if seen.len() == n {
                    self.note_page(&now, &r);
                    return Some(r);
                }
            }
            // A page that is still loading does not scroll yet: it gets one more try.
            if !grew {
                if std::mem::replace(&mut still, true) {
                    return None;
                }
                Self::nap(Duration::from_millis(900), cancel).await;
                self.px.bump();
            }
        }
        None
    }

    /// The apps in the Dock as they stand there. Without the list of icons, Finder and the pinned
    /// ones.
    async fn dock_apps(&self, cancel: &CancelToken) -> Vec<String> {
        let Ok(o) = self
            .mcp
            .call_tool("dock_list", json!({}), Self::call_opts(cancel, 1500))
            .await
        else {
            return Vec::new();
        };
        let list = |k: &str| o.data.get(k).and_then(Value::as_array).cloned();
        let seen: Vec<String> = list("icons")
            .unwrap_or_default()
            .iter()
            .filter(|i| i.get("kind").and_then(Value::as_str) == Some("app"))
            .filter_map(|i| i.get("name")?.as_str().map(str::to_string))
            .collect();
        if !seen.is_empty() {
            return seen;
        }
        let mut pinned: Vec<String> = list("apps")
            .unwrap_or_default()
            .iter()
            .filter_map(|a| a.as_str().map(str::to_string))
            .collect();
        if self.platform == Platform::MacOs
            && !pinned.is_empty()
            && !pinned.iter().any(|a| a == "Finder")
        {
            pinned.insert(0, "Finder".into());
        }
        pinned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: &str = "e2 Toolbar @0,66,1440,40\n\
        e10 Toolbar \"Bookmarks\" @0,106,1440,30\n\
        \x20 e8 Toolbar \"Saved Tab Groups\" @4,106,6,28\n\
        \x20\x20 e9 Button \"Tab groups\" @4,106,6,28\n\
        \x20 e11 Button \"Gmail\" @10,110,60,22\n\
        \x20 e12 Button \"College portal\" @80,110,100,22\n\
        \x20 e13 PopUpButton \"Reading\" @190,110,70,22\n\
        \x20 e14 Button \"Drive\" @270,110,60,22\n\
        \x20 e15 PopUpButton \"Other Bookmarks\" @1300,110,120,22\n\
        e20 WebArea \"Example\" @0,136,1440,689\n\
        \x20 e22 Link \"First article\" @300,260,300,24\n\
        e30 Button \"Close\" @1390,112,24,20";

    #[test]
    fn numbers_and_places_are_read() {
        for (t, n, p) in [
            ("open the third app from the dock", 3, Place::Dock),
            (
                "Uh, could you open the 2nd app in my dock please",
                2,
                Place::Dock,
            ),
            ("open the last app on the dock", -1, Place::Dock),
            ("click the second last icon in the dock", -2, Place::Dock),
            (
                "open the third one from the right in the dock",
                -3,
                Place::Dock,
            ),
            ("open the second bookmark", 2, Place::Bookmarks),
            (
                "click on the third one in the bookmarks bar",
                3,
                Place::Bookmarks,
            ),
            (
                "open number four from the bookmarks bar",
                4,
                Place::Bookmarks,
            ),
        ] {
            assert_eq!(asked(t), Some((Which::Nth(n), p)), "{t}");
        }
        for t in [
            "remove the third app from the dock",
            "add Notes to the dock",
            "what is the third app in the dock",
            "open the third link",
            "bookmark this page",
            "open the dock settings",
            "show the bookmarks bar",
            "hide the dock",
        ] {
            assert_eq!(asked(t), None, "{t}");
        }
        assert_eq!(
            asked("open the college portal from my bookmarks"),
            Some((
                Which::Named(vec!["college".into(), "portal".into()]),
                Place::Bookmarks
            ))
        );
    }

    #[test]
    fn up_and_back_are_said_in_many_ways() {
        for t in [
            "go up one level",
            "go one up",
            "one folder up please",
            "go to the parent folder",
        ] {
            assert!(up_a_level(t), "{t}");
        }
        for t in ["go up", "scroll up", "turn it up one", "go up one floor"] {
            assert!(!up_a_level(t), "{t}");
        }
        assert!(where_i_was("take me to where I was before"));
        assert_eq!(
            kind_by_number("open the second video").as_deref(),
            Some("video")
        );
        for t in [
            "open the second item in the sidebar",
            "open the second tab",
            "play some video",
        ] {
            assert_eq!(kind_by_number(t), None, "{t}");
        }
        assert_eq!(
            one_as("Open the third one please.", "video").as_deref(),
            Some("open the third video please")
        );
        for t in [
            "the second one on the left",
            "open the third one in the dock",
            "one more time",
            "open the third result",
        ] {
            assert_eq!(one_as(t, "video"), None, "{t}");
        }
        assert!(!where_i_was("take me to Coorg"));
    }

    #[test]
    fn the_bar_is_counted_from_either_end() {
        let els = nf_screen::parse_tree(BAR);
        let row = bookmarks(&els);
        let r = |n: i64| pick(&row, n).map(|e| e.r#ref.clone());
        assert_eq!(row.len(), 4);
        assert_eq!(r(1).as_deref(), Some("e11"));
        assert_eq!(r(3).as_deref(), Some("e13"));
        assert_eq!(r(-1).as_deref(), Some("e14"));
        assert_eq!(r(5), None);
        assert_eq!(r(-5), None);
        let by = |n: &[&str]| {
            let n: Vec<String> = n.iter().map(|x| (*x).to_string()).collect();
            by_name(&row, &n).map(|e| e.r#ref.clone())
        };
        assert_eq!(by(&["college", "portal"]).as_deref(), Some("e12"));
        assert_eq!(by(&["portal"]).as_deref(), Some("e12"));
        assert_eq!(by(&["music"]), None);
    }
}

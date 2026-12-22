//! "Close this", "close that popup", "close the Bluetooth thing you opened": what is open on top
//! decides what is meant. A small window over the front one is closed with Escape, whatever it is
//! called; turning a feature off or quitting an app is never how its panel is closed. With nothing
//! on top, a bare "close this" is the tab of a browser, else the window in front.

use super::*;
use nf_screen::Element;

/// Words that may come before the verb in a request to close.
const LEAD: &[&str] = &[
    "now", "okay", "ok", "so", "yeah", "yes", "please", "just", "can", "could", "would", "will",
    "you", "uh", "um", "and", "then", "also", "go", "ahead", "i", "want", "need", "to", "alright",
    "hey", "opened", "it", "that", "this", "kindly", "anyway", "anyways",
];
/// Words after the object that add nothing.
const TAIL: &[&str] = &[
    "for", "me", "please", "now", "too", "again", "already", "quickly",
];
/// What a thing that popped up is called.
const POPPED: &[&str] = &[
    "popup", "popover", "pop", "panel", "menu", "dialog", "little", "thing",
];

/// What a request to close names: the words after the verb, lower case. `None` when the words are
/// not a request to close one thing ("don't close this", "did you close it", "close the tab").
pub(super) fn close_ask(text: &str) -> Option<Vec<String>> {
    let low = text.to_lowercase();
    let sentence = low.split(['.', '!', '?']).rfind(|s| !s.trim().is_empty())?;
    // "Search the, uh, sorry, I mean close the search bar": what follows the correction.
    let sentence = ["i mean ", "sorry "].iter().fold(sentence, |s, c| {
        s.rsplit_once(c).map_or(s, |(_, after)| after)
    });
    let words: Vec<&str> = sentence
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    let v = words
        .iter()
        .position(|w| matches!(*w, "close" | "dismiss"))?;
    if !words[..v].iter().all(|w| LEAD.contains(w)) {
        return None;
    }
    let mut rest: Vec<String> = words[v + 1..].iter().map(|w| w.to_string()).collect();
    while rest.last().is_some_and(|w| TAIL.contains(&w.as_str())) {
        rest.pop();
    }
    let other = |w: &str| {
        matches!(
            w,
            "tab" | "tabs" | "app" | "application" | "and" | "then" | "all"
        )
    };
    (!rest.is_empty() && rest.len() <= 9 && !rest.iter().any(|w| other(w))).then_some(rest)
}

/// Whether the words only point ("this", "that one"), naming nothing.
fn only_points(rest: &[String]) -> bool {
    rest.iter()
        .all(|w| matches!(w.as_str(), "this" | "that" | "it" | "one"))
}

/// Words that name a panel of the system's menu bar, which no window of an app holds.
const PANELS: &[&str] = &[
    "wifi",
    "wi-fi",
    "bluetooth",
    "sound",
    "volume",
    "battery",
    "control",
    "center",
    "centre",
    "notification",
    "notifications",
];
/// What only something that popped up is called.
const ONLY_POPPED: &[&str] = &[
    "popup", "popover", "pop", "popped", "panel", "menu", "dialog",
];
/// Words around such a name.
const AROUND: &[&str] = &[
    "the", "this", "that", "it", "one", "of", "little", "small", "thing", "window", "up", "you",
    "have", "just", "opened",
];

/// Whether the words name a menu or panel. It may be open without the window's tree showing it
/// (a menu bar panel is another process's), and Escape closes it.
fn names_a_panel(rest: &[String]) -> bool {
    let is = |set: &[&str], w: &String| set.contains(&w.as_str());
    rest.iter()
        .all(|w| is(PANELS, w) || is(ONLY_POPPED, w) || is(AROUND, w))
        && rest.iter().any(|w| is(PANELS, w) || is(ONLY_POPPED, w))
}

/// Whether an action opened a menu or a panel of the menu bar, from what the executor said of it.
fn opened_a_panel(summary: &str) -> bool {
    summary.contains("AXMenuBarItem")
        || summary.contains("AXMenuExtra")
        || summary.contains("in the menu bar")
        || summary.starts_with("Opened Control Center")
        || (summary.starts_with("Opened the ") && summary.contains(" menu in "))
}

/// Whether the words mean a find bar and the window shows one.
fn closes_the_find_bar(rest: &[String], els: &[Element]) -> bool {
    let said = |w: &str| rest.iter().any(|r| r == w);
    said("bar")
        && (said("find") || said("search"))
        && els
            .iter()
            .any(|e| e.is_text_input() && e.label.to_lowercase().starts_with("find"))
}

/// Much smaller than the other: a panel or dialog, not a second document window.
fn small(area: f64, main: f64) -> bool {
    area > 0.0 && area * 5.0 < main * 2.0
}

/// The label of the popover or sheet of the window, or of a small window drawn over it. The real
/// Mac's tree holds one window with what hangs from it, so a second window is over the first only
/// when it follows it.
pub(super) fn on_top(els: &[Element]) -> Option<&str> {
    let area = |e: &Element| e.frame.map_or(0.0, |f| (f.2 * f.3) as f64);
    let main = els
        .iter()
        .enumerate()
        .filter(|(_, e)| e.role == "Window")
        .max_by(|a, b| area(a.1).total_cmp(&area(b.1)));
    els.iter()
        .enumerate()
        .rev()
        .find(|(i, e)| {
            matches!(e.role.as_str(), "Popover" | "Sheet")
                || (e.role == "Window"
                    && main.is_some_and(|(m, w)| *i > m && small(area(e), area(w))))
        })
        .map(|(_, e)| e.label.as_str())
}

/// The title of the front app's window that lies over a much larger one of the same app (a
/// dialog, a palette, a pop-out). A small window behind the main one is not on top.
fn over_the_main<'a>(windows: &'a [nf_attention::WindowView], app: &str) -> Option<&'a str> {
    let mut own: Vec<_> = windows
        .iter()
        .filter(|w| !w.minimized && !w.host && w.app.eq_ignore_ascii_case(app))
        .collect();
    own.sort_by_key(|w| w.z);
    let (first, rest) = own.split_first()?;
    let main = rest.iter().map(|w| w.bounds.area()).fold(0.0, f64::max);
    small(first.bounds.area(), main).then_some(first.title.as_str())
}

/// Whether the words mean the thing on top, called `label`.
fn means_top(rest: &[String], label: &str) -> bool {
    let named: Vec<String> = label
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    only_points(rest)
        || rest.iter().any(|w| POPPED.contains(&w.as_str()))
        || (!named.is_empty() && named.iter().all(|n| rest.iter().any(|w| w == n)))
}

impl Agent {
    /// The front app's window over its main one, from the last read of the windows.
    fn att_over_the_main(&self) -> Option<String> {
        self.att_window_list()
            .and_then(|(w, app)| over_the_main(&w, &app).map(str::to_string))
    }

    /// The click on a row's own button, when the request names both and the screen shows them.
    pub(super) async fn row_control(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<ToolCall> {
        let low = tr.text.to_lowercase();
        if !self.cfg.perception.enabled
            || !(low.contains("button") || low.contains("icon"))
            || self.screen_goes_stale(&tr.text)
        {
            return None;
        }
        self.px_poll(cancel, Some(rep)).await;
        let els = self.px_elements_req(cancel, rep, None).await?;
        let r = nf_screen::row_button(&tr.text, &els)?;
        rep.rules.push("row_button".into());
        Some(ToolCall::new("ui_click", json!({ "ref": r })))
    }

    /// The calls that close what "this" means on this screen, when the words and the screen say.
    pub(super) async fn close_on_top(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        if self.platform == Platform::Android || !self.cfg.perception.enabled {
            return None;
        }
        let rest = close_ask(&tr.text)?;
        self.px_poll(cancel, Some(rep)).await;
        let els = self.px_elements_req(cancel, rep, None).await?;
        let over = on_top(&els)
            .map(str::to_string)
            .or_else(|| self.att_over_the_main());
        let escape = Some(vec![ToolCall::new("ui_key", json!({ "chord": "escape" }))]);
        if over.is_some_and(|l| means_top(&rest, &l)) {
            rep.rules.push("close_on_top".into());
            return escape;
        }
        let just_opened = self
            .context
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recent
            .last()
            .is_some_and(|a| opened_a_panel(&a.summary));
        if closes_the_find_bar(&rest, &els)
            || names_a_panel(&rest)
            || (just_opened && only_points(&rest))
        {
            rep.rules.push("close_panel".into());
            return escape;
        }
        if !only_points(&rest) {
            return None;
        }
        let place = self.current_place(cancel).await;
        let ours = self
            .host_apps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&place.app));
        if place.app.is_empty() || ours {
            return None;
        }
        rep.rules.push("close_in_front".into());
        let tool = if place.browser {
            "browser_tab_close"
        } else {
            "window_close"
        };
        Some(vec![ToolCall::new(tool, json!({}))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    #[test]
    fn a_request_to_close_names_its_object() {
        for said in [
            "So close that",
            "Can you close this?",
            "I want you to close this.",
            "You opened it, now Uh could you close the Wi-Fi thing you have opened?",
            "It didn't work. So could you close that Sound popup?",
        ] {
            assert!(close_ask(said).is_some(), "{said}");
        }
        for said in [
            "don't close this",
            "did you close it",
            "I'll close this myself",
            "close this tab",
            "close Mail and open Notes",
            "you closed the wrong one",
            "close the tab, sorry I mean open one",
        ] {
            assert_eq!(close_ask(said), None, "{said}");
        }
    }

    #[test]
    fn a_find_bar_is_closed_when_the_window_shows_one() {
        let rest = close_ask(
            "Could you search the uh sorry I mean could you please close the search bar?",
        )
        .expect("close");
        let bar = parse_tree(
            "e1 Window \"w\" @0,0,900,700\n e2 TextField \"Find in page\" @500,80,200,30",
        );
        assert!(closes_the_find_bar(&rest, &bar));
        let page =
            parse_tree("e1 Window \"w\" @0,0,900,700\n e2 TextField \"Search\" @500,80,200,30");
        assert!(!closes_the_find_bar(&rest, &page));
    }

    #[test]
    fn what_is_on_top_decides_what_is_closed() {
        let els = parse_tree(
            "e1 Window \"notes\" @0,25,1440,875\ne2 Window \"Bluetooth\" @1040,30,320,300",
        );
        assert_eq!(on_top(&els), Some("Bluetooth"));
        for (said, means) in [
            ("close this", true),
            ("close the Bluetooth thing you have opened", true),
            ("close Bluetooth", true),
            ("close this little window that popped up", true),
            ("close Safari", false),
        ] {
            let rest = close_ask(said).expect(said);
            assert_eq!(means_top(&rest, "Bluetooth"), means, "{said}");
        }
        let plain = parse_tree("e1 Window \"notes\" @0,25,1440,875");
        assert_eq!(on_top(&plain), None);
        // Listed before the window it is small beside: behind it, not on top of it.
        let behind =
            parse_tree("e1 Window \"Colours\" @0,0,200,300\ne2 Window \"notes\" @0,25,1440,875");
        assert_eq!(on_top(&behind), None);
        let sheet =
            parse_tree("e1 Window \"notes\" @0,25,1440,875\n e2 Sheet \"Save\" @400,25,500,200");
        assert_eq!(on_top(&sheet), Some("Save"));
    }

    #[test]
    fn a_small_window_of_the_front_app_is_on_top_only_above_its_main_window() {
        let win = |title: &str, z: usize, w: f64, h: f64| nf_attention::WindowView {
            app: "Ledger".into(),
            title: title.into(),
            z,
            bounds: nf_attention::Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
            },
            ..Default::default()
        };
        let above = [
            win("Find", 0, 300.0, 200.0),
            win("Accounts", 1, 1400.0, 800.0),
        ];
        assert_eq!(over_the_main(&above, "Ledger"), Some("Find"));
        let below = [
            win("Accounts", 0, 1400.0, 800.0),
            win("Find", 1, 300.0, 200.0),
        ];
        assert_eq!(over_the_main(&below, "Ledger"), None);
        assert_eq!(over_the_main(&above[1..], "Ledger"), None);
        assert_eq!(over_the_main(&above, "Pinboard"), None);
    }

    #[test]
    fn a_panel_of_the_menu_bar_is_closed_by_name_without_being_in_the_tree() {
        for said in [
            "close the Wi-Fi thing you have opened",
            "close Bluetooth",
            "close that Sound popup",
            "close this little window that popped up",
            "dismiss the menu",
        ] {
            assert!(names_a_panel(&close_ask(said).expect(said)), "{said}");
        }
        for said in [
            "close this",
            "close this window",
            "close the notification settings",
            "close Safari",
            "close the little thing",
        ] {
            assert!(!names_a_panel(&close_ask(said).expect(said)), "{said}");
        }
        assert!(opened_a_panel("Clicked at 1191,15 (AXMenuBarItem)."));
        assert!(!opened_a_panel("Clicked at 100,300 (AXButton)."));
    }
}

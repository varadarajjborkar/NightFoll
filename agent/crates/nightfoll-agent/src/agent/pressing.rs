//! How a press is made, and what stands beside the last one. "Right click on the second file" is "click
//! on the second file" with the other button: the target is found as for any click, and the button, the
//! count or the held key is put on the press itself. "The one below that" is counted from the last press.

use super::sense::Sense;
use super::*;
use nf_screen::turn::{
    again, beside, beside_asked, called, page_address, page_asked, page_control, where_now, Page,
    Side,
};
use nf_screen::Element;

/// How long "it" and "the one below" are still about the last press.
const STANDS: Duration = Duration::from_secs(180);

/// What is special about a press.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct How {
    right: bool,
    count: u8,
    held: Option<&'static str>,
}

impl How {
    /// Put it on a click.
    fn put_on(&self, call: &mut ToolCall) {
        if call.name != "ui_click" {
            return;
        }
        if self.right {
            call.arguments["button"] = json!("right");
        }
        if self.count > 1 {
            call.arguments["count"] = json!(self.count);
        }
        if let Some(k) = self.held {
            call.arguments["modifiers"] = json!([k]);
        }
    }

    /// "Clicked Report." as it was done.
    fn told(&self, said: &str) -> String {
        let as_done = if self.right {
            "Right-clicked"
        } else if self.count == 2 {
            "Double-clicked"
        } else {
            return said.to_string();
        };
        said.replacen("Clicked", as_done, 1)
    }
}

/// "Right click on X", "double-click X", "open the context menu of X": how to press, and the request
/// as a plain click. A comma between the words ("right, click on X") makes "right" a filler.
fn how_to_press(text: &str) -> Option<(How, String)> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = raw
        .iter()
        .map(|w| w.to_lowercase().replace('\u{2011}', "-"))
        .collect();
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let kind = |w: &str| -> Option<How> {
        Some(match w {
            "right" | "secondary" => How {
                right: true,
                ..How::default()
            },
            "double" => How {
                count: 2,
                ..How::default()
            },
            "triple" => How {
                count: 3,
                ..How::default()
            },
            "command" | "cmd" => How {
                held: Some("cmd"),
                ..How::default()
            },
            "shift" => How {
                held: Some("shift"),
                ..How::default()
            },
            "option" | "alt" => How {
                held: Some("alt"),
                ..How::default()
            },
            // On a Mac this is the other button.
            "control" | "ctrl" => How {
                right: true,
                ..How::default()
            },
            _ => return None,
        })
    };
    let click = |w: &str| matches!(w, "click" | "clicks" | "press" | "tap");
    for i in 0..low.len() {
        // "right-click", "doubleclick"
        let one = bare(&low[i]);
        let joined = one
            .strip_suffix("click")
            .map(|p| p.trim_end_matches('-'))
            .filter(|p| !p.is_empty())
            .and_then(kind);
        let (how, end) = match joined {
            Some(h) => (h, i + 1),
            None => {
                let Some(h) = kind(&low[i]) else { continue };
                if !low.get(i + 1).is_some_and(|n| click(&bare(n))) {
                    continue;
                }
                (h, i + 2)
            }
        };
        // "Open the right click menu of the file", "the context menu": the menu is asked for.
        let menu = low.get(end).is_some_and(|w| bare(w) == "menu");
        // "Press command", "how do I right click": it is not said first, or it is asked about.
        let before: Vec<String> = low[..i].iter().map(|w| bare(w)).collect();
        if before.iter().any(|w| {
            matches!(
                w.as_str(),
                "how" | "why" | "not" | "didn't" | "dont" | "don't"
            )
        }) {
            return None;
        }
        let rest = &raw[if menu { end + 1 } else { end }..];
        let told = before.iter().any(|w| {
            matches!(
                w.as_str(),
                "requires" | "require" | "needs" | "need" | "takes" | "wants"
            )
        });
        let lead = if menu || told {
            Vec::new()
        } else {
            raw[..i].to_vec()
        };
        let rest = if rest.is_empty() { &["it"][..] } else { rest };
        return Some((how, plain_click(&lead, rest)));
    }
    let at = low
        .windows(2)
        .position(|p| p[0] == "context" && bare(&p[1]) == "menu")?;
    let rest = &raw[at + 2..];
    rest.first()
        .is_some_and(|w| matches!(w.to_lowercase().as_str(), "of" | "for" | "on"))
        .then(|| {
            (
                How {
                    right: true,
                    ..How::default()
                },
                plain_click(&[], rest),
            )
        })
}

/// The request again, as a click on what is named.
fn plain_click(lead: &[&str], rest: &[&str]) -> String {
    let rest = match rest.first().map(|w| w.to_lowercase()) {
        Some(w) if matches!(w.as_str(), "on" | "of" | "for" | "at" | "onto") => &rest[1..],
        _ => rest,
    };
    let mut w: Vec<&str> = lead.to_vec();
    w.extend(["click", "on"]);
    w.extend(rest);
    w.join(" ")
}

/// Whether a click names nothing but what was pressed or pointed at before: "click on it".
fn names_only_that(text: &str) -> bool {
    let low = text.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| {
            matches!(
                w,
                "click"
                    | "on"
                    | "it"
                    | "that"
                    | "this"
                    | "here"
                    | "there"
                    | "one"
                    | "please"
                    | "now"
                    | "can"
                    | "could"
                    | "you"
                    | "just"
                    | "and"
                    | "okay"
                    | "ok"
                    | "uh"
                    | "um"
                    | "the"
                    | "same"
                    | "thing"
                    | "again"
                    | "then"
                    | "so"
            )
        })
}

/// Whether it stands in the bars of a browser, outside the page.
fn is_of_the_bars(e: &Element, els: &[Element]) -> bool {
    let page = els
        .iter()
        .find(|x| x.role == "WebArea")
        .and_then(|x| x.frame);
    page.zip(e.frame)
        .is_some_and(|(p, f)| f.1 + f.3 / 2 < p.1 || f.1 + f.3 / 2 > p.1 + p.3)
}

/// "Home", "the main page": a place with a link of its own.
fn names_a_start(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            matches!(
                w,
                "home" | "homepage" | "main" | "start" | "beginning" | "top"
            )
        })
}

/// The name in "return to the shop please".
fn what_to(text: &str) -> Option<String> {
    let low = text.to_lowercase();
    let at = ["back to ", "return to "]
        .iter()
        .find_map(|p| low.find(p).map(|i| i + p.len()))?;
    let name: Vec<&str> = low[at..]
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            !w.is_empty()
                && !matches!(
                    *w,
                    "the" | "my" | "that" | "a" | "all" | "please" | "now" | "page"
                )
        })
        .collect();
    (!name.is_empty()).then(|| name.join(" "))
}

/// What the control for that page may be called, with some page numbers: a number is one of a page
/// only beside others.
fn words_of(page: Page) -> Vec<String> {
    let some = |l: &[&str]| l.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
    match page {
        Page::Next => some(&[
            "next", "older", "more", "\u{203a}", "\u{bb}", "\u{2192}", "2", "3",
        ]),
        Page::Previous => some(&["prev", "newer", "\u{2039}", "\u{ab}", "\u{2190}", "1", "2"]),
        Page::First => some(&["first", "prev", "1", "2", "3"]),
        Page::Last => some(&["last", "next", "1", "2", "3", "4", "5", "0"]),
        Page::Nth(n) => {
            let mut v = vec![n.to_string()];
            v.extend(some(&["next", "prev", "1", "2", "3"]));
            v
        }
    }
}

/// The last thing that was pressed.
#[derive(Debug, Clone)]
pub(super) struct Pressed {
    it: Element,
    app: String,
    at: Instant,
}

impl Agent {
    /// Take "right", "double" and the held key out of the request and keep them for the press.
    pub(super) fn take_how(&self, tr: &mut Transcript) {
        let how = (self.finish_requests && self.platform != Platform::Android)
            .then(|| how_to_press(&tr.text))
            .flatten();
        let mut g = self.press_how.lock().unwrap_or_else(|e| e.into_inner());
        *g = how.map(|(h, plain)| {
            tr.text = plain;
            tr.words.clear();
            h
        });
    }

    fn how(&self) -> Option<How> {
        self.press_how
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Whether this request asked for a special press: one of them is all of it.
    pub(super) fn has_how(&self) -> bool {
        self.how().is_some()
    }

    /// The call as it was asked for, and a note of what it presses.
    pub(super) fn as_pressed(&self, mut call: ToolCall) -> ToolCall {
        if call.name != "ui_click" {
            return call;
        }
        if let Some(h) = self.how() {
            h.put_on(&mut call);
        }
        let els = self.known_elements();
        let num = |k: &str| call.arguments.get(k).and_then(Value::as_f64);
        let it = match call.arguments.get("ref").and_then(Value::as_str) {
            Some(r) => els.iter().find(|e| e.r#ref == r),
            // A press at a place is one on what stands there.
            None => num("x")
                .zip(num("y"))
                .and_then(|(x, y)| nf_screen::element_at(&els, x, y)),
        }
        .map(|e| (is_of_the_bars(e, &els), e.clone()));
        // "Go back" and "the one beside it": the way back is not what "it" stands for.
        if it.as_ref().is_some_and(|(bars, _)| *bars) {
            return call;
        }
        let it = it.map(|(_, e)| e);
        *self.last_pressed.lock().unwrap_or_else(|e| e.into_inner()) = it.map(|it| Pressed {
            it,
            app: self.px.front().0,
            at: Instant::now(),
        });
        call
    }

    /// Say it as it was done.
    pub(super) fn tell_how(&self, rep: &mut RequestReport) {
        if let Some(h) = self.how() {
            rep.message = h.told(&rep.message);
        }
    }

    fn pressed_lately(&self) -> Option<Element> {
        let app = self.px.front().0;
        self.last_pressed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|p| p.at.elapsed() < STANDS && p.app == app)
            .map(|p| p.it.clone())
    }

    /// The screen and what `find` finds on it. Right after something was done the page or window may
    /// still be coming: it is looked at again a few times.
    async fn there(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        find: impl Fn(&[Element]) -> Option<Element>,
    ) -> (Vec<Element>, Option<Element>) {
        let mut els = self.fresh_screen(cancel, rep).await;
        let mut it = find(&els);
        let coming = self.did_lately(Duration::from_secs(12));
        for _ in 0..5 {
            if it.is_some() || !coming || cancel.is_cancelled() {
                break;
            }
            Self::nap(Duration::from_millis(500), cancel).await;
            self.px.bump();
            els = self.fresh_screen(cancel, rep).await;
            it = find(&els);
        }
        (els, it)
    }

    /// Bring the link or button of the page that is called exactly that into view.
    async fn show_named(&self, name: &str, cancel: &CancelToken) -> bool {
        if !nf_chains::observe::is_browser(&self.px.front().0) {
            return false;
        }
        let ask = |a: Value| {
            self.mcp
                .call_tool("page_find", a, Self::call_opts(cancel, 4000))
        };
        let Ok(o) = ask(json!({ "texts": [name] })).await else {
            return false;
        };
        let all = nf_screen::parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""));
        let Some(e) = called(name, &all) else {
            return false;
        };
        let shown = ask(json!({ "show": e.r#ref })).await.is_ok_and(|o| o.ok);
        if shown {
            Self::nap(Duration::from_millis(350), cancel).await;
            self.px.bump();
        }
        shown
    }

    /// "The one below that", "right click it": found from what was pressed last.
    pub(super) async fn beside_the_last_press(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        let asked = beside_asked(text);
        let same = asked.is_none() && self.has_how() && names_only_that(text);
        if asked.is_none() && !same {
            return None;
        }
        self.refresh_front(cancel).await;
        let side = asked.as_ref().map(|a| a.side);
        // "The icon below Home": beside what is called that. A name that is not here is left to
        // the ways that know more of names.
        if let Some(name) = asked.as_ref().and_then(|a| a.of.as_deref()) {
            let (mut els, mut it) = self
                .there(cancel, rep, |els| called(name, els).cloned())
                .await;
            // Further down the page: it is brought into view.
            if it.is_none() && self.show_named(name, cancel).await {
                (els, it) = self
                    .there(cancel, rep, |els| called(name, els).cloned())
                    .await;
            }
            let to = beside(&it?, side?, &els)?;
            rep.rules.push("own.beside".into());
            self.note_page(&els, &to.r#ref);
            return Some(Sense::Calls(vec![ToolCall::new(
                "ui_click",
                json!({ "ref": to.r#ref }),
            )]));
        }
        // "You can see it's on Home. Click the icon below": said now or a moment ago.
        let (request, before) = (self.whole_request(), self.previous_text());
        let said_at = [Some(request.as_str()), before.as_deref()]
            .into_iter()
            .flatten()
            .find_map(where_now)
            .filter(|_| side.is_some());
        let mut els = Vec::new();
        let mut it = None;
        if let Some(n) = said_at {
            (els, it) = self
                .there(cancel, rep, |els| called(&n, els).cloned())
                .await;
        }
        let Some(it) = it.or_else(|| self.pressed_lately()) else {
            // "The link below" with nothing pressed may describe a place on the page. "The link
            // below that" does not, and is no guess either.
            let points = text
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| matches!(w, "one" | "that" | "it" | "this" | "there"));
            if side.is_some() && !points {
                return None;
            }
            rep.rules.push("unfinished".into());
            return Some(Sense::Say(match side {
                Some(_) => "Next to what? Tell me its name.".into(),
                None => "On what?".into(),
            }));
        };
        // The press may have led to another page that is still coming. What was pressed is called
        // the same there, also when it became the title of a list or its chosen entry.
        let find = |els: &[Element]| {
            again(&it, els)
                .or_else(|| called(it.lead(), els).filter(|_| it.lead().trim().len() > 1))
                .cloned()
        };
        let mut here = find(&els);
        if here.is_none() {
            (els, here) = self.there(cancel, rep, find).await;
        }
        let Some(here) = here else {
            // It is gone, and nothing says what stood below it.
            rep.rules.push("own.beside".into());
            return Some(Sense::Say(format!(
                "{} is not here any more. Tell me the name of what you want.",
                if (1..=40).contains(&it.lead().trim().chars().count()) {
                    it.lead().trim()
                } else {
                    "What I pressed last"
                }
            )));
        };
        let to = match side {
            Some(s) => match beside(&here, s, &els) {
                Some(e) => e,
                None => {
                    rep.rules.push("own.beside".into());
                    let name = here.label.trim();
                    let place = match s {
                        Side::Below => "below",
                        Side::Above => "above",
                        Side::Left => "to the left of",
                        Side::Right => "to the right of",
                        Side::After => "after",
                        Side::Before => "before",
                    };
                    return Some(Sense::Say(if name.is_empty() || name.len() > 40 {
                        format!("I see nothing {place} that one.")
                    } else {
                        format!("I see nothing {place} {name}.")
                    }));
                }
            },
            None => &here,
        };
        rep.rules.push("own.beside".into());
        self.note_page(&els, &to.r#ref);
        Some(Sense::Calls(vec![ToolCall::new(
            "ui_click",
            json!({ "ref": to.r#ref }),
        )]))
    }

    /// What the page itself calls by the bare word an address was made of: "go to People" with a
    /// People tab in view.
    pub(super) async fn place_of_the_page(
        &self,
        calls: &[ToolCall],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<ToolCall> {
        let [c] = calls else { return None };
        if !self.finish_requests || c.name != "browser_open_url" {
            return None;
        }
        let url = c.arguments.get("url")?.as_str()?;
        let host = url.split("://").last()?.split('/').next()?;
        let name = nf_screen::site_name(host).to_string();
        let els = self.fresh_screen(cancel, rep).await;
        let e = called(&name, &els).filter(|e| {
            !is_of_the_bars(e, &els)
                && matches!(
                    e.role.as_str(),
                    "Link" | "Button" | "Tab" | "TabItem" | "RadioButton" | "Row" | "MenuButton"
                )
        })?;
        rep.rules.push("own.named_here".into());
        self.note_page(&els, &e.r#ref);
        Some(ToolCall::new("ui_click", json!({ "ref": e.r#ref })))
    }

    /// Where the like button that was pressed a moment ago stands now, whatever it is called since.
    pub(super) fn liked_spot(&self, els: &[Element]) -> Option<String> {
        let it = self.pressed_lately()?;
        nf_screen::like_label_state(it.lead())?;
        let a = it.frame?;
        els.iter()
            .filter(|e| e.is_actionable())
            .filter_map(|e| Some((e, e.frame?)))
            .filter(|(_, f)| {
                (f.0 - a.0).abs() <= 12
                    && (f.1 - a.1).abs() <= 12
                    && (f.2 - a.2).abs() <= 24
                    && (f.3 - a.3).abs() <= 24
            })
            .min_by_key(|(_, f)| (f.0 - a.0).abs() + (f.1 - a.1).abs())
            .map(|(e, _)| e.r#ref.clone())
    }

    /// "Return to the shop" right after a press on the page: the page it was on. A start page is a
    /// place of its own, reached by its link.
    pub(super) async fn returns_from_a_press(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        if !tabfix::returns_to(text) || names_a_start(text) || page_asked(text).is_some() {
            return None;
        }
        let pressed_last = self
            .last_own_act()
            .is_some_and(|c| c.name == "ui_click" && c.arguments.get("button").is_none());
        let front = self.refresh_front(cancel).await.unwrap_or_default();
        if !pressed_last || !self.opened_from_a_page() || !nf_chains::observe::is_browser(&front) {
            return None;
        }
        // An open tab of that name is meant when there is one.
        let tabs = self.tabs_of(&front, cancel).await.unwrap_or_default();
        let named = |t: &nf_context::TabEntry| {
            let l = tabfix::label(t).to_lowercase();
            what_to(text).is_some_and(|w| l.contains(&w))
        };
        if tabs.len() > 1 && tabs.iter().any(named) {
            return None;
        }
        rep.rules.push("own.back".into());
        Some(Sense::Calls(vec![self.back_call()]))
    }

    /// Look for the control on the whole page and bring it into view. The page stays where it is when
    /// it has none, and with an executor that can not look there.
    async fn show_page_control(&self, page: Page, cancel: &CancelToken) -> bool {
        let ask = |a: Value| {
            self.mcp
                .call_tool("page_find", a, Self::call_opts(cancel, 4000))
        };
        let Ok(o) = ask(json!({ "texts": words_of(page) })).await else {
            return false;
        };
        let tree = o.data.get("tree").and_then(Value::as_str).unwrap_or("");
        // Which page is open is read from the address.
        let mut all: Vec<Element> = self
            .known_elements()
            .into_iter()
            .find(|e| e.is_text_input() && e.value.contains('/'))
            .into_iter()
            .collect();
        all.extend(nf_screen::parse_tree(tree));
        let Some(e) = page_control(page, &all) else {
            return false;
        };
        let shown = ask(json!({ "show": e.r#ref })).await.is_ok_and(|o| o.ok);
        if shown {
            Self::nap(Duration::from_millis(350), cancel).await;
            self.px.bump();
        }
        shown
    }

    /// "Next page" on a page that has a control for it. One that has none is scrolled, and a document
    /// in another program is turned by its own command.
    pub(super) async fn turns_the_page(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        let page = page_asked(text)?;
        let front = self.refresh_front(cancel).await.unwrap_or_default();
        if !nf_chains::observe::is_browser(&front) {
            return None;
        }
        let mut els = self.fresh_screen(cancel, rep).await;
        // It mostly stands at the end of the page, below what is in view.
        // A page that was opened a moment ago may not be there yet: it is looked at again.
        let fresh = self.did_lately(Duration::from_secs(12));
        for again in 0..4 {
            if page_control(page, &els).is_some() || cancel.is_cancelled() {
                break;
            }
            if self.show_page_control(page, cancel).await {
                els = self.fresh_screen(cancel, rep).await;
                break;
            }
            if !fresh || again == 3 {
                break;
            }
            Self::nap(Duration::from_millis(600), cancel).await;
            self.px.bump();
            els = self.fresh_screen(cancel, rep).await;
        }
        if let Some(e) = page_control(page, &els) {
            rep.rules.push("own.page_turn".into());
            self.note_page(&els, &e.r#ref);
            return Some(Sense::Calls(vec![ToolCall::new(
                "ui_click",
                json!({ "ref": e.r#ref }),
            )]));
        }
        // The page has no control for it in reach, and its address holds the number.
        let number = match page {
            Page::First => Some(1),
            Page::Nth(n) => Some(n),
            _ => None,
        };
        if let Some(url) = number.and_then(|n| page_address(n, &els)) {
            rep.rules.push("own.page_turn".into());
            return Some(Sense::Calls(vec![ToolCall::new(
                "browser_open_url",
                json!({ "browser": front, "url": url }),
            )]));
        }
        match page {
            Page::Next => {
                rep.rules.push("own.page_turn".into());
                Some(Sense::Calls(vec![ToolCall::new(
                    "ui_scroll",
                    json!({ "dy": 490 }),
                )]))
            }
            Page::Nth(n) => Some(Sense::Say(format!("I do not see a page {n} here."))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_of_press_is_taken_out_of_the_request() {
        for (t, right, count, held, plain) in [
            (
                "right click on the second file",
                true,
                0,
                None,
                "click on the second file",
            ),
            (
                "Okay, right-click the report",
                true,
                0,
                None,
                "Okay, click on the report",
            ),
            (
                "could you double click on Notes",
                false,
                2,
                None,
                "could you click on Notes",
            ),
            (
                "command click the first link",
                false,
                0,
                Some("cmd"),
                "click on the first link",
            ),
            ("control click on it", true, 0, None, "click on it"),
            (
                "open the context menu of the first file",
                true,
                0,
                None,
                "click on the first file",
            ),
            (
                "show the right click menu for Trash",
                true,
                0,
                None,
                "click on Trash",
            ),
            ("right click", true, 0, None, "click on it"),
            ("It requires a double click.", false, 2, None, "click on it"),
        ] {
            let (h, p) = how_to_press(t).expect(t);
            assert_eq!((h.right, h.count, h.held), (right, count, held), "{t}");
            assert_eq!(p, plain, "{t}");
        }
        for t in [
            "right, click on the first one",
            "click the one on the right",
            "click on the right arrow",
            "how do I right click",
            "press command shift T",
            "turn right",
            "open the menu",
        ] {
            assert!(how_to_press(t).is_none(), "{t}");
        }
    }

    #[test]
    fn it_is_put_on_the_click_and_told() {
        let (h, _) = how_to_press("right click on Report").expect("right");
        let mut c = ToolCall::new("ui_click", json!({ "ref": "e3" }));
        h.put_on(&mut c);
        assert_eq!(c.arguments, json!({ "ref": "e3", "button": "right" }));
        assert_eq!(h.told("Clicked Report."), "Right-clicked Report.");
        let mut k = ToolCall::new("ui_key", json!({ "chord": "cmd+c" }));
        h.put_on(&mut k);
        assert_eq!(k.arguments, json!({ "chord": "cmd+c" }));
        assert_eq!(
            what_to("Return to the shop please").as_deref(),
            Some("shop")
        );
        assert_eq!(
            what_to("take me back to all the books").as_deref(),
            Some("books")
        );
        assert!(names_a_start("go back to the home page"));
        assert!(names_only_that("click on it"));
        assert!(names_only_that("click on"));
        assert!(!names_only_that("click on the report"));
    }
}

//! A click that was refused because its ref expired is not asked of the planner again: the
//! agent remembers what the old ref was (role and label), reads the screen once, finds the same
//! thing in the new tree and clicks that. The 13:32 demo repeated a dead `e99` after a fresh read,
//! because the planner copied the ref it had been given before.
//!
//! The same holds inside one plan: a ref read before the plan opened an app, a window, a tab or an
//! address says nothing about the screen that came up, so it is found again there or not used.

use super::*;
use nf_screen::{Element, Pick, Target};

/// What an old ref stood for: its role and label when it was read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub role: String,
    pub label: String,
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The ref of `old` in `fresh`: the same role and label when exactly one element has both, else
/// the same lead label, else the matcher's pick for the label's words. `None` when nothing fits
/// well enough or two things fit equally (then the planner decides).
pub(super) fn find_again(old: &Seen, fresh: &[Element]) -> Option<String> {
    let exact: Vec<&Element> = fresh
        .iter()
        .filter(|e| e.role == old.role && e.label == old.label)
        .collect();
    if let [e] = exact.as_slice() {
        return Some(e.r#ref.clone());
    }
    let lead = old
        .label
        .split(" | ")
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if lead.is_empty() {
        return None;
    }
    let same_lead: Vec<&Element> = fresh
        .iter()
        .filter(|e| e.is_actionable() && e.lead().trim().to_lowercase() == lead)
        .collect();
    let by_role: Vec<&&Element> = same_lead.iter().filter(|e| e.role == old.role).collect();
    match (by_role.as_slice(), same_lead.as_slice()) {
        ([e], _) => return Some(e.r#ref.clone()),
        ([], [e]) => return Some(e.r#ref.clone()),
        // two of the same name and role: which one is the planner's call (or a question)
        (_, [_, _, ..]) => return None,
        _ => {}
    }
    let t = Target {
        name: words(&lead),
        noun: None,
        quant: None,
    };
    match nf_screen::match_target(&t, fresh) {
        Pick::Ref { r#ref, .. } => Some(r#ref),
        _ => None,
    }
}

/// Whether the call brings another screen to the front.
fn opens(c: &ToolCall) -> bool {
    matches!(
        c.name.as_str(),
        "app_open"
            | "app_focus"
            | "window_focus"
            | "window_close"
            | "settings_open"
            | "browser_open_url"
            | "browser_tab_new"
            | "browser_tab_switch"
            | "browser_tab_close"
    ) || (c.name == "ui_key"
        && matches!(
            c.arguments.get("chord").and_then(Value::as_str),
            Some("cmd+t" | "cmd+n" | "cmd+tab" | "cmd+w" | "ctrl+t" | "ctrl+n" | "ctrl+w")
        ))
}

/// Whether the call opens or focuses a browser.
pub(super) fn opens_a_browser(c: &ToolCall) -> bool {
    matches!(c.name.as_str(), "app_open" | "app_focus")
        && c.arguments
            .get("app")
            .and_then(Value::as_str)
            .is_some_and(context::browser)
}

/// Whether the tree is a browser's: a page, or the bar its address is typed in.
pub(super) fn shows_a_page(els: &[Element]) -> bool {
    els.iter().any(|e| {
        let l = e.label.to_lowercase();
        e.role == "WebArea" || (e.is_text_input() && l.contains("address"))
    })
}

/// The keys of a call that point into a screen.
const POINTERS: [&str; 3] = ["ref", "from_ref", "to_ref"];

/// The element refs of a call ("e12"). A `screen:` description is read when it runs.
fn refs(c: &ToolCall) -> impl Iterator<Item = (&'static str, &str)> {
    POINTERS.iter().filter_map(|k| {
        let r = c.arguments.get(*k)?.as_str()?;
        let digits = r.strip_prefix('e')?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some((*k, r))
    })
}

/// The index of the first call that points at a screen (by ref or description) after a call that
/// brought another one up.
pub(super) fn first_after_opening(calls: &[ToolCall]) -> Option<usize> {
    let open = calls.iter().position(opens)?;
    calls[open + 1..]
        .iter()
        .position(|c| POINTERS.iter().any(|k| c.arguments.get(*k).is_some()))
        .map(|i| open + 1 + i)
}

impl Agent {
    /// What each ref of the calls stood for when it was read.
    pub(super) fn seen_in_plan(&self, calls: &[ToolCall]) -> Vec<(String, Seen)> {
        let mut all = self.px.shown();
        all.extend(self.px.last_elements());
        all.extend(self.att_elements());
        calls
            .iter()
            .flat_map(refs)
            .filter_map(|(_, r)| {
                all.iter().find(|e| e.r#ref == r).map(|e| {
                    let seen = Seen {
                        role: e.role.clone(),
                        label: e.label.clone(),
                    };
                    (r.to_string(), seen)
                })
            })
            .collect()
    }

    /// Point the calls at the screen that is up now: the same thing by role and name; a search
    /// box for a search, else its address. `false`: a thing is not there, and that was said.
    pub(super) async fn on_new_screen(
        &self,
        calls: &mut Vec<ToolCall>,
        seen: &[(String, Seen)],
        request: &str,
        opens_browser: bool,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        if calls.iter().all(|c| refs(c).next().is_none()) {
            self.px_settle(cancel, rep, self.cfg.perception.settle_ms)
                .await;
            self.px.bump();
            return true;
        }
        self.px_settle(cancel, rep, self.cfg.perception.settle_ms)
            .await;
        self.px.bump();
        let fresh = self
            .px_elements(cancel, rep, None)
            .await
            .unwrap_or_default();
        rep.rules.push("ref_after_opening".into());
        for i in 0..calls.len() {
            // Up to the next call that opens something: what follows is read again after it.
            if opens(&calls[i]) {
                break;
            }
            let found: Vec<(&str, String)> =
                refs(&calls[i]).map(|(k, r)| (k, r.to_string())).collect();
            for (key, old) in found {
                let was = seen.iter().find(|(r, _)| *r == old).map(|(_, s)| s);
                let typed = calls
                    .get(i + 1)
                    .filter(|c| c.name == "ui_type")
                    .and_then(|c| c.arguments.get("text").and_then(Value::as_str))
                    .map(str::to_string);
                let query = typed.filter(|_| place::asks_to_search(request));
                let browser =
                    query.is_some() && (opens_browser || self.current_place(cancel).await.browser);
                let new = match &query {
                    // A browser's screen shows a page or an address bar: a box on anything
                    // else is not the box of what was opened.
                    Some(_) if browser && !shows_a_page(&fresh) => None,
                    Some(_) => nf_screen::page_search_box(&fresh).map(|j| fresh[j].r#ref.clone()),
                    None => was.and_then(|w| {
                        let same =
                            |e: &&Element| e.r#ref == old && e.role == w.role && e.label == w.label;
                        match fresh.iter().find(same) {
                            Some(_) => Some(old.clone()),
                            None => find_again(w, &fresh),
                        }
                    }),
                };
                match (new, query) {
                    (Some(r), _) => calls[i].arguments[key] = json!(r),
                    // No box on the new screen: the search goes by its address.
                    (None, Some(q)) if browser => {
                        calls.truncate(i);
                        let url = nf_screen::site_search_url("google", &q).unwrap_or_default();
                        calls.push(ToolCall::new("browser_open_url", json!({ "url": url })));
                        return true;
                    }
                    _ => {
                        let what = was
                            .map(|w| w.label.trim())
                            .filter(|l| !l.is_empty())
                            .map_or("that".to_string(), |l| format!("\"{l}\""));
                        let q = format!(
                            "I opened it, but I do not see {what} there, so I did not click it."
                        );
                        rep.route = Route::Reply;
                        rep.message = q.clone();
                        rep.reply = Some(q);
                        return false;
                    }
                }
            }
        }
        true
    }

    /// A click on a Send, Submit or Post button the utterance did not ask for (a send needs a
    /// send word in the current utterance, whatever draft the context holds).
    pub(super) fn is_unasked_send_click(&self, request: &str, call: &ToolCall) -> bool {
        if call.name != "ui_click" || super::guard::asks_to_send(request) {
            return false;
        }
        let Some(r) = call.arguments.get("ref").and_then(Value::as_str) else {
            return false;
        };
        let mut all = self.px.shown();
        all.extend(self.px.last_elements());
        all.extend(self.att_elements());
        all.iter()
            .find(|e| e.r#ref == r)
            .is_some_and(|e| super::guard::is_send_label(&e.label))
    }

    /// What the refs of the failed calls stood for, from the last reads (the tree the planner or
    /// the screen route used, and the attention view). Taken before the tree is read again.
    pub(super) fn seen_refs(&self, steps: &[PriorStep]) -> Vec<(ToolCall, Option<Seen>)> {
        let px = self.px.shown();
        let all = self.px.last_elements();
        let att: Vec<Element> = self.att_elements();
        steps
            .iter()
            .filter(|s| Self::stale_ref(s))
            .map(|s| {
                let r = s.call.arguments.get("ref").and_then(Value::as_str);
                let hit = r.and_then(|r| {
                    px.iter()
                        .chain(all.iter())
                        .chain(att.iter())
                        .find(|e| e.r#ref == r)
                });
                (
                    s.call.clone(),
                    hit.map(|e| Seen {
                        role: e.role.clone(),
                        label: e.label.clone(),
                    }),
                )
            })
            .collect()
    }

    /// The same calls with refs found again in the fresh tree. `None` when any failed call has no
    /// remembered meaning or no unique match: the planner replans instead.
    pub(super) fn calls_for_fresh_tree(
        old: &[(ToolCall, Option<Seen>)],
        fresh: &[Element],
    ) -> Option<Vec<ToolCall>> {
        if old.is_empty() || fresh.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for (call, seen) in old {
            let seen = seen.as_ref()?;
            let r = find_again(seen, fresh)?;
            let mut c = call.clone();
            if let Some(o) = c.arguments.as_object_mut() {
                o.insert("ref".into(), json!(r));
            }
            out.push(c);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    fn seen(role: &str, label: &str) -> Seen {
        Seen {
            role: role.into(),
            label: label.into(),
        }
    }

    #[test]
    fn the_same_role_and_label_gets_its_new_ref() {
        let fresh = parse_tree(
            "e3 Button \"Share\" @0,0,10,10\n e7 Button \"Subscribe\" @0,20,10,10\n e8 Link \"Subscribe\" @0,40,10,10",
        );
        assert_eq!(
            find_again(&seen("Button", "Subscribe"), &fresh).as_deref(),
            Some("e7")
        );
        assert_eq!(
            find_again(&seen("Link", "Subscribe"), &fresh).as_deref(),
            Some("e8")
        );
    }

    #[test]
    fn a_renamed_role_still_finds_the_one_label() {
        let fresh = parse_tree("e2 Row \"Priya Sharma | ok | Yesterday\" @0,0,10,10");
        assert_eq!(
            find_again(&seen("Cell", "Priya Sharma | ok | Yesterday"), &fresh).as_deref(),
            Some("e2")
        );
    }

    #[test]
    fn a_plan_is_cut_before_the_first_pointer_after_an_opening() {
        let c = |n: &str, a: Value| ToolCall::new(n, a);
        let open = c("app_open", json!({ "app": "Notes" }));
        let click = c("ui_click", json!({ "ref": "e3" }));
        let typed = c("ui_type", json!({ "text": "milk" }));
        let plan = [open.clone(), typed.clone(), click.clone()];
        assert_eq!(first_after_opening(&plan), Some(2));
        let described = c("ui_click", json!({ "ref": "screen: New Note" }));
        assert_eq!(first_after_opening(&[open.clone(), described]), Some(1));
        assert_eq!(first_after_opening(&[click.clone(), open.clone()]), None);
        assert_eq!(first_after_opening(&[open, typed]), None);
    }

    #[test]
    fn nothing_or_two_equals_is_left_to_the_planner() {
        let fresh = parse_tree(
            "e1 Button \"Like\" @0,0,10,10\n e2 Button \"Like\" @0,20,10,10\n e3 Button \"Share\" @0,40,10,10",
        );
        assert_eq!(find_again(&seen("Button", "Like"), &fresh), None);
        assert_eq!(find_again(&seen("Button", "Download"), &fresh), None);
    }
}

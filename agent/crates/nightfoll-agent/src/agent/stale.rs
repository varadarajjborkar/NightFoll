//! A click that was refused because its ref expired is not asked of the planner again: the
//! agent remembers what the old ref was (role and label), reads the screen once, finds the same
//! thing in the new tree and clicks that. The 13:32 demo repeated a dead `e99` after a fresh read,
//! because the planner copied the ref it had been given before.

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

impl Agent {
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
    fn nothing_or_two_equals_is_left_to_the_planner() {
        let fresh = parse_tree(
            "e1 Button \"Like\" @0,0,10,10\n e2 Button \"Like\" @0,20,10,10\n e3 Button \"Share\" @0,40,10,10",
        );
        assert_eq!(find_again(&seen("Button", "Like"), &fresh), None);
        assert_eq!(find_again(&seen("Button", "Download"), &fresh), None);
    }
}

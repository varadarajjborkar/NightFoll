//! The risk table: one place that says which actions need a yes from the user.
//!
//! Tiers follow the report (CORA tier list): navigation, scrolling and opening apps are `Allow`;
//! quit, close, delete, send, purchase and the like are `Confirm`, whatever confidence the
//! planner had. The table only ever raises a call to `Confirm`; it never lowers what
//! `spec/tools.json` or `nf_safety::escalate` already decided.
//!
//! One exception exists, and it comes from the user, not from the model: quit, close and the
//! other rows with a [`Waiver::SaidVerb`] run without a question when the user's own words
//! contain a verb of that row (user decision 2026-12-19: "close WhatsApp" is instant). Model
//! confidence never waives anything. Rows with [`Waiver::Never`] always ask.

use nf_core_types::ToolCall;
use serde_json::Value;

/// How much a call needs before it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// Runs without asking.
    Allow,
    /// Asks the user first.
    Confirm,
}

/// What lifts a `Confirm` row back to running at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiver {
    /// Nothing: always ask.
    Never,
    /// The user said one of the row's verbs.
    SaidVerb,
}

/// One row of the table.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    /// Short name of the action class.
    pub class: &'static str,
    /// Its tier.
    pub tier: Tier,
    /// What can waive the ask.
    pub waiver: Waiver,
    /// Verbs that, said by the user, waive the ask ([`Waiver::SaidVerb`] rows).
    pub verbs: &'static [&'static str],
}

const fn row(
    class: &'static str,
    tier: Tier,
    waiver: Waiver,
    verbs: &'static [&'static str],
) -> Row {
    Row {
        class,
        tier,
        waiver,
        verbs,
    }
}

/// The allow row, for everything the table does not name.
pub const ALLOW: Row = row("navigate", Tier::Allow, Waiver::Never, &[]);
const QUIT: Row = row(
    "quit",
    Tier::Confirm,
    Waiver::SaidVerb,
    &["quit", "exit", "close", "kill", "terminate"],
);
const CLOSE: Row = row(
    "close",
    Tier::Confirm,
    Waiver::SaidVerb,
    &["close", "quit", "exit", "shut", "dismiss"],
);
// The send and delete verbs are not listed here: they come from `nf_screen::dupes`, the same
// list that decides which requests ask "which one?" on a duplicate name.
const DELETE: Row = row(
    "delete",
    Tier::Confirm,
    Waiver::SaidVerb,
    nf_screen::DELETE_VERBS,
);
const SEND: Row = row(
    "send",
    Tier::Confirm,
    Waiver::SaidVerb,
    nf_screen::SEND_VERBS,
);
const PURCHASE: Row = row("purchase", Tier::Confirm, Waiver::Never, &[]);
const DESTROY: Row = row("destroy", Tier::Confirm, Waiver::Never, &[]);
const ACCOUNT: Row = row("account", Tier::Confirm, Waiver::Never, &[]);
const POWER: Row = row("power", Tier::Confirm, Waiver::Never, &[]);

/// Labels of controls (what a click would press) and the row each belongs to, matched on whole
/// words of the lowercase label. First match wins, so the dangerous rows come first.
const LABELS: &[(&[&str], Row)] = &[
    (
        &[
            "buy now",
            "place order",
            "place your order",
            "pay now",
            "pay",
            "purchase",
            "checkout",
            "check out",
            "subscribe",
            "confirm purchase",
            "complete purchase",
            "donate",
            "buy",
        ],
        PURCHASE,
    ),
    (
        &[
            "empty trash",
            "erase",
            "format",
            "factory reset",
            "reset all",
            "delete forever",
            "delete permanently",
            "delete account",
        ],
        DESTROY,
    ),
    (
        &[
            "sign out",
            "log out",
            "logout",
            "sign off",
            "unsubscribe",
            "deactivate",
        ],
        ACCOUNT,
    ),
    (&["shut down", "restart", "sleep"], POWER),
    (
        &[
            "delete",
            "remove",
            "move to trash",
            "discard",
            "don't save",
            "clear all",
        ],
        DELETE,
    ),
    (
        &[
            "send",
            "send message",
            "reply",
            "post",
            "publish",
            "tweet",
            "submit",
            "forward",
        ],
        SEND,
    ),
    (&["quit", "quit app", "force quit"], QUIT),
    (&["close", "close window", "close tab"], CLOSE),
];

/// Chords that run a risky command, by their lowercase form without spaces.
const CHORDS: &[(&str, Row)] = &[
    ("cmd+q", QUIT),
    ("alt+f4", CLOSE),
    ("cmd+w", CLOSE),
    ("ctrl+w", CLOSE),
    ("cmd+delete", DELETE),
    ("cmd+backspace", DELETE),
    ("cmd+shift+delete", DESTROY),
    ("shift+delete", DESTROY),
    ("cmd+opt+q", ACCOUNT),
    ("cmd+shift+q", ACCOUNT),
];

fn words(s: &str) -> Vec<String> {
    nf_fuzzy::words(s)
}

fn label_row(label: &str) -> Option<Row> {
    let l = label.trim().to_lowercase();
    // "Send" and "Send message" are the control; "Send feedback to the team later" is not: a
    // label is matched whole, or as its leading words when it is short.
    let lw = words(&l);
    if lw.is_empty() || lw.len() > 5 {
        return None;
    }
    for (names, r) in LABELS {
        for n in *names {
            let nw = words(n);
            if lw == nw
                || (lw.len() > nw.len() && lw[..nw.len()] == nw[..] && lw.len() <= nw.len() + 2)
            {
                return Some(*r);
            }
        }
    }
    None
}

/// The row a call falls in. `label` is the visible label of the control a click presses, when
/// the caller knows it.
pub fn row_of(call: &ToolCall, label: Option<&str>) -> Row {
    let arg = |k: &str| call.arguments.get(k);
    match call.name.as_str() {
        "app_quit" => {
            if arg("force").and_then(Value::as_bool) == Some(true) {
                row("force quit", Tier::Confirm, Waiver::Never, &[])
            } else {
                QUIT
            }
        }
        "window_close" | "browser_tab_close" => CLOSE,
        "dock_remove" => DELETE,
        "system_lock" | "system_sleep" => POWER,
        "ui_key" => {
            let chord = arg("chord")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase()
                .replace(' ', "");
            CHORDS
                .iter()
                .find(|(c, _)| *c == chord)
                .map_or(ALLOW, |(_, r)| *r)
        }
        "ui_click" => label.and_then(label_row).unwrap_or(ALLOW),
        _ => ALLOW,
    }
}

/// Words the user said that waive a `SaidVerb` row.
fn said(row: &Row, request: &str) -> bool {
    let ws = words(request);
    row.verbs.iter().any(|v| ws.iter().any(|w| w == v))
}

/// A reason to ask before running `call`, or `None` when it may run. `request` is what the user
/// said; planner confidence is deliberately not an input.
pub fn needs_confirm(call: &ToolCall, label: Option<&str>, request: &str) -> Option<String> {
    let r = row_of(call, label);
    if r.tier == Tier::Allow {
        return None;
    }
    if r.waiver == Waiver::SaidVerb && said(&r, request) {
        return None;
    }
    Some(format!("{} needs a yes", r.class))
}

/// The tier of a call before any waiver (for reports and tests).
pub fn tier_of(call: &ToolCall, label: Option<&str>) -> Tier {
    row_of(call, label).tier
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(n: &str, a: Value) -> ToolCall {
        ToolCall::new(n, a)
    }

    #[test]
    fn navigation_scroll_and_open_are_allow() {
        for (n, a) in [
            ("app_open", json!({"app":"Safari"})),
            ("app_focus", json!({"app":"Safari"})),
            ("browser_open_url", json!({"url":"https://a.com"})),
            ("browser_tab_switch", json!({"index":2})),
            ("ui_scroll", json!({"dy":5})),
            ("window_focus", json!({"app":"Notes"})),
            ("media_play_pause", json!({})),
        ] {
            assert_eq!(tier_of(&call(n, a), None), Tier::Allow, "{n}");
        }
    }

    #[test]
    fn quit_close_delete_send_purchase_are_confirm() {
        assert_eq!(
            tier_of(&call("app_quit", json!({"app":"WhatsApp"})), None),
            Tier::Confirm
        );
        assert_eq!(
            tier_of(&call("window_close", json!({"app":"Notes"})), None),
            Tier::Confirm
        );
        assert_eq!(
            tier_of(&call("browser_tab_close", json!({})), None),
            Tier::Confirm
        );
        assert_eq!(
            tier_of(&call("dock_remove", json!({"app":"Slack"})), None),
            Tier::Confirm
        );
        assert_eq!(
            tier_of(&call("ui_key", json!({"chord":"Cmd+Q"})), None),
            Tier::Confirm
        );
        for l in [
            "Send",
            "Delete",
            "Buy now",
            "Place your order",
            "Empty Trash",
            "Sign out",
        ] {
            assert_eq!(
                tier_of(&call("ui_click", json!({"ref":"e1"})), Some(l)),
                Tier::Confirm,
                "{l}"
            );
        }
        assert_eq!(
            tier_of(
                &call("ui_click", json!({"ref":"e1"})),
                Some("Send feedback to the team later today")
            ),
            Tier::Allow
        );
        assert_eq!(
            tier_of(&call("ui_click", json!({"ref":"e1"})), Some("Inbox")),
            Tier::Allow
        );
    }

    #[test]
    fn a_said_verb_waives_quit_but_never_a_purchase() {
        let q = call("app_quit", json!({"app":"WhatsApp"}));
        assert!(needs_confirm(&q, None, "close WhatsApp").is_none());
        assert!(needs_confirm(&q, None, "I think WhatsApp is annoying").is_some());
        let force = call("app_quit", json!({"app":"WhatsApp","force":true}));
        assert!(needs_confirm(&force, None, "quit WhatsApp").is_some());
        let buy = call("ui_click", json!({"ref":"e1"}));
        assert!(needs_confirm(&buy, Some("Buy now"), "buy the charger").is_some());
        let send = call("ui_click", json!({"ref":"e1"}));
        assert!(needs_confirm(&send, Some("Send"), "send it").is_none());
        assert!(needs_confirm(&send, Some("Send"), "open the chat then type hi").is_some());
    }

    #[test]
    fn the_send_and_delete_verbs_are_the_duplicate_gate_verbs() {
        // One source of truth: a verb that waives a risk row also makes the request risky for
        // the duplicate-name ask, and the other way round.
        for v in SEND.verbs.iter().chain(DELETE.verbs) {
            assert!(nf_screen::is_risky(&format!("{v} it")), "{v}");
        }
        for v in nf_screen::REACH_VERBS {
            assert!(nf_screen::is_risky(&format!("{v} him")), "{v}");
            assert!(!SEND.verbs.contains(v) && !DELETE.verbs.contains(v), "{v}");
        }
        assert!(!nf_screen::is_risky("open the chat"));
    }

    #[test]
    fn model_confidence_is_not_an_input() {
        // The signature has no confidence argument: the table cannot be talked out of a row.
        let q = call("app_quit", json!({"app":"Notes"}));
        assert!(needs_confirm(&q, None, "notes are long").is_some());
    }
}

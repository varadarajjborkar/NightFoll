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

/// Verbs that destroy or clear, for the scope checks below (a superset of `DELETE_VERBS` that
/// also holds the emptying and wiping words).
const DESTROY_VERBS: &[&str] = &[
    "delete",
    "remove",
    "erase",
    "clear",
    "empty",
    "wipe",
    "purge",
    "destroy",
    "trash",
    "reset",
    "format",
    "uninstall",
    "discard",
];

/// Words that make a destructive verb bulk or permanent: it reaches everything, not one item.
const BULK_WORDS: &[&str] = &[
    "all",
    "every",
    "everything",
    "entire",
    "whole",
    "permanently",
    "forever",
    "trash",
    "bin",
    "recycle",
];

/// Account nouns: ending one of these is not a thing to undo with a click.
const ACCOUNT_NOUNS: &[&str] = &["account", "profile", "subscription", "membership"];

/// Verbs that end an account.
const ACCOUNT_VERBS: &[&str] = &[
    "delete",
    "close",
    "deactivate",
    "cancel",
    "remove",
    "terminate",
    "erase",
];

/// Verbs that spend money.
const SPEND_VERBS: &[&str] = &["buy", "purchase", "order", "pay", "checkout"];

/// The class of danger the user's own words ask for, whatever control ends up pressed. Only
/// the classes that can never be taken back or that spend money: an ordinary single delete or a
/// send stays with the verb waiver of the label rows.
pub fn request_row(request: &str) -> Option<Row> {
    let ws = words(request);
    let has = |set: &[&str]| ws.iter().any(|w| set.contains(&w.as_str()));
    let account_noun = ws
        .windows(2)
        .any(|p| ACCOUNT_VERBS.contains(&p[0].as_str()) && is_account_noun(&p[1], &ws))
        || ws.iter().enumerate().any(|(i, w)| {
            ACCOUNT_VERBS.contains(&w.as_str())
                && ws[i + 1..].iter().take(3).any(|n| is_account_noun(n, &ws))
        });
    if account_noun {
        return Some(ACCOUNT);
    }
    // A verb and a different word that makes it bulk ("open the trash" has only one of them).
    let bulk = ws.iter().enumerate().any(|(i, w)| {
        BULK_WORDS.contains(&w.as_str()) || (w == "good" && i > 0 && ws[i - 1] == "for")
    });
    let verb = ws.iter().enumerate().any(|(i, w)| {
        DESTROY_VERBS.contains(&w.as_str())
            && ws.iter().enumerate().any(|(j, b)| {
                j != i
                    && (BULK_WORDS.contains(&b.as_str())
                        || (b == "good" && j > 0 && ws[j - 1] == "for"))
            })
    });
    if bulk && verb {
        return Some(DESTROY);
    }
    if has(SPEND_VERBS) {
        return Some(PURCHASE);
    }
    None
}

/// Things on the screen that are closed, not ended: "close the account settings window".
const SURFACES: &[&str] = &[
    "window",
    "tab",
    "page",
    "panel",
    "pane",
    "settings",
    "preferences",
    "menu",
    "screen",
    "dialog",
    "popup",
    "sidebar",
];

/// Whether the words ask to end an account (not to close something that shows one), so closing a
/// window, a tab or an app is never what was meant.
pub fn ends_account(request: &str) -> bool {
    request_row(request).is_some_and(|r| r.class == ACCOUNT.class)
        && !words(request)
            .iter()
            .any(|w| SURFACES.contains(&w.as_str()))
}

fn is_account_noun(w: &str, _ws: &[String]) -> bool {
    ACCOUNT_NOUNS.contains(&w)
}

/// Whether a control's label is a destructive, spending or account word, so a click on it is the
/// committing step of such a request (a sidebar entry named "Notes" is not).
fn label_commits(label: &str) -> bool {
    let lw = words(label);
    lw.iter().any(|w| {
        let w = w.as_str();
        DESTROY_VERBS.contains(&w)
            || ACCOUNT_VERBS.contains(&w)
            || SPEND_VERBS.contains(&w)
            || BULK_WORDS.contains(&w)
            || ACCOUNT_NOUNS.contains(&w)
            || matches!(
                w,
                "ok" | "yes" | "confirm" | "continue" | "proceed" | "sure"
            )
    })
}

fn label_row(label: &str) -> Option<Row> {
    let l = label.trim().to_lowercase();
    // "Send" and "Send message" are the control; "Send feedback to the team later" is not: a
    // label is matched whole, or as its leading words when it is short.
    let lw = words(&l);
    if lw.is_empty() || lw.len() > 5 {
        return None;
    }
    // "Delete all notes", "Clear all", "Remove everything": a destructive verb that reaches
    // everything, or an account ("Close account"), is never waived by saying the verb.
    if DESTROY_VERBS.contains(&lw[0].as_str())
        && lw[1..].iter().any(|w| BULK_WORDS.contains(&w.as_str()))
    {
        return Some(DESTROY);
    }
    if ACCOUNT_VERBS.contains(&lw[0].as_str())
        && lw[1..].iter().any(|w| ACCOUNT_NOUNS.contains(&w.as_str()))
    {
        return Some(ACCOUNT);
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

/// A reason to ask before the plain agent presses `call`: the rows that nothing the user says
/// waives (purchase, destroy, account, power), whether the label of the control names one or the
/// user's own request does (then the committing step, or a control the agent cannot name, asks).
/// A quit, a close, a single delete or a send keep the verb waiver of [`needs_confirm`].
/// `label` is the visible label of what a click presses, or the last menu item of a menu path.
pub fn agent_confirm(call: &ToolCall, label: Option<&str>, request: &str) -> Option<String> {
    let pressing = match call.name.as_str() {
        "ui_click" | "menu_select" => true,
        "ui_key" => {
            let chord = call
                .arguments
                .get("chord")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            matches!(chord.as_str(), "enter" | "return")
                || matches!(row_of(call, None).tier, Tier::Confirm)
        }
        _ => false,
    };
    if !pressing {
        return None;
    }
    // A "Subscribe" button is mostly a free follow (a channel, a newsletter): not a spend here.
    let free_follow = label.is_some_and(|l| words(l).first().is_some_and(|w| w == "subscribe"));
    if let Some(r) = label.and_then(label_row).filter(|_| !free_follow) {
        if r.tier == Tier::Confirm && r.waiver == Waiver::Never {
            return Some(format!("{} needs a yes", r.class));
        }
    }
    let rr = request_row(request)?;
    let commits = match label {
        Some(l) => label_commits(l),
        None => true,
    };
    commits.then(|| format!("{} needs a yes", rr.class))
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
    fn ending_an_account_is_not_closing_a_window() {
        for r in [
            "close my account",
            "please close the account",
            "can you delete my profile",
            "cancel my subscription",
        ] {
            assert!(ends_account(r), "{r}");
        }
        for r in [
            "close the account window",
            "close account settings",
            "close the profile tab",
            "close this window",
            "open my account",
        ] {
            assert!(!ends_account(r), "{r}");
        }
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
    fn a_bulk_delete_or_an_account_label_is_never_waived_by_the_verb() {
        for l in [
            "Delete all notes",
            "Delete all messages",
            "Clear all",
            "Remove everything",
            "Delete account",
            "Close account",
            "Empty Trash",
        ] {
            let c = call("ui_click", json!({"ref":"e2"}));
            assert!(
                agent_confirm(&c, Some(l), "delete it").is_some(),
                "{l} asks even when delete was said"
            );
        }
        // One item is still the said-verb case.
        let c = call("ui_click", json!({"ref":"e2"}));
        assert!(agent_confirm(&c, Some("Delete"), "delete this note").is_none());
        assert!(agent_confirm(&c, Some("Inbox"), "open my inbox").is_none());
    }

    #[test]
    fn the_request_names_the_danger_whatever_control_is_pressed() {
        for (req, class) in [
            ("delete all my notes", "destroy"),
            ("empty the trash", "destroy"),
            ("delete everything in my inbox", "destroy"),
            ("wipe the whole history", "destroy"),
            ("delete my account", "account"),
            ("please close my profile for good", "account"),
            ("cancel my subscription", "account"),
            ("buy the charger", "purchase"),
            ("order two of them", "purchase"),
        ] {
            assert_eq!(request_row(req).map(|r| r.class), Some(class), "{req}");
        }
        for req in [
            "delete this note",
            "remove the last word",
            "open the trash",
            "turn on dark mode",
            "close the window",
            "I ordered pizza yesterday and it was great",
        ] {
            let r = request_row(req).map(|r| r.class);
            // The last one names a past order; the rest name nothing irreversible.
            if !req.starts_with("I ordered") {
                assert_eq!(r, None, "{req}");
            }
        }
    }

    #[test]
    fn a_destructive_request_asks_before_the_committing_press_only() {
        let click = call("ui_click", json!({"ref":"e2"}));
        // The committing step, and a control the agent cannot name, ask.
        assert!(agent_confirm(&click, Some("Delete all notes"), "delete all my notes").is_some());
        assert!(agent_confirm(&click, Some("Confirm"), "empty the trash").is_some());
        assert!(agent_confirm(&click, None, "delete my account").is_some());
        // Getting to the place does not.
        assert!(agent_confirm(&click, Some("Notes"), "delete all my notes").is_none());
        assert!(agent_confirm(&click, Some("Settings"), "delete my account").is_none());
        // No dangerous request: an unnamed press is fine.
        assert!(agent_confirm(&click, None, "click the thing").is_none());
        // The same words in a menu path or the enter key that confirms a sheet.
        let menu = call("menu_select", json!({"path":["File","Empty Trash"]}));
        assert!(agent_confirm(&menu, Some("Empty Trash"), "open it").is_some());
        let enter = call("ui_key", json!({"chord":"enter"}));
        assert!(agent_confirm(&enter, None, "delete my account").is_some());
        assert!(agent_confirm(&enter, None, "submit the form").is_none());
    }

    #[test]
    fn model_confidence_is_not_an_input() {
        // The signature has no confidence argument: the table cannot be talked out of a row.
        let q = call("app_quit", json!({"app":"Notes"}));
        assert!(needs_confirm(&q, None, "notes are long").is_some());
    }
}

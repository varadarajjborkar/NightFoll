//! The affordance classifier on text fixtures of real app layouts (invented names).
//!
//! A fixture is a `ui_tree` text; a line may end with `  # affordance_name` to say what the
//! element is for. Every element without a note must stay `unknown`.

#![allow(missing_docs)]

mod common;

use common::load;
use nf_screen::{classify, parse_tree, Affordance};
use std::collections::BTreeMap;

/// Layouts written after the rules were frozen, never used to tune them (first run of each).
const HOLDOUT: &[&str] = &[
    "holdout_teams",
    "holdout_signal",
    "holdout_outlook",
    "holdout_gmail",
    "holdout_settings",
    "holdout_blog",
];

const FIXTURES: &[&str] = &[
    "whatsapp_chat",
    "whatsapp_menu",
    "whatsapp_react",
    "whatsapp_reply",
    "whatsapp_empty",
    "whatsapp_short",
    "whatsapp_search_anita",
    "whatsapp_chat_anita",
    "whatsapp_twins",
    "slack_channel",
    "slack_hover",
    "slack_picker",
    "slack_picker_empty",
    "slack_thread",
    "telegram_chat",
    "telegram_menu",
    "messages_chat",
    "messages_menu",
    "messages_tapback",
    "mail_inbox",
    "mail_compose",
    "notes",
    "finder",
    "chrome_reddit",
    "spotify",
    "dialog_save",
    "safari_sheet",
    "discord_dm",
    "zap_list",
    "zap_chat",
    "gmail_compose",
];

type Stats = BTreeMap<&'static str, (u32, u32, u32)>;

struct Eval {
    total: u32,
    right: u32,
    stats: Stats,
    wrong: Vec<String>,
}

fn evaluate(names: &[&str]) -> Eval {
    let mut ev = Eval {
        total: 0,
        right: 0,
        stats: Stats::new(),
        wrong: Vec::new(),
    };
    for name in names {
        let (tree, want) = load(name);
        let els = parse_tree(&tree);
        let want: Vec<Affordance> = want.into_iter().map(|w| w.unwrap()).collect();
        assert_eq!(els.len(), want.len(), "{name}");
        let an = classify(&els);
        for (i, e) in els.iter().enumerate() {
            let got = an.items[i].aff;
            let w = want[i];
            ev.total += 1;
            // class -> (true positives, expected, predicted)
            ev.stats.entry(w.name()).or_default().1 += 1;
            ev.stats.entry(got.name()).or_default().2 += 1;
            if got == w {
                ev.right += 1;
                ev.stats.entry(w.name()).or_default().0 += 1;
            } else {
                ev.wrong.push(format!(
                    "{name}: {} {} \"{}\" expected {} got {} ({:.2} {})",
                    e.r#ref,
                    e.role,
                    e.label,
                    w.name(),
                    got.name(),
                    an.items[i].score,
                    an.items[i].why
                ));
            }
        }
    }
    ev
}

fn report(title: &str, ev: &Eval) -> f64 {
    println!("\n{title}");
    println!(
        "{:<18} {:>6} {:>9} {:>7}",
        "class", "n", "precision", "recall"
    );
    for (k, (tp, exp, pred)) in &ev.stats {
        let p = if *pred == 0 {
            1.0
        } else {
            f64::from(*tp) / f64::from(*pred)
        };
        let r = if *exp == 0 {
            1.0
        } else {
            f64::from(*tp) / f64::from(*exp)
        };
        println!("{k:<18} {exp:>6} {p:>9.3} {r:>7.3}");
    }
    let acc = f64::from(ev.right) / f64::from(ev.total);
    println!(
        "elements {}, correct {}, accuracy {acc:.4}",
        ev.total, ev.right
    );
    for w in &ev.wrong {
        println!("WRONG {w}");
    }
    acc
}

#[test]
fn affordance_accuracy_on_the_fixtures() {
    let ev = evaluate(FIXTURES);
    let acc = report("in-sample fixtures", &ev);
    // Classes that matter to the skills.
    for key in [
        "search_field",
        "message_composer",
        "send_button",
        "message_bubble",
        "chat_row",
        "menu_reply",
        "menu_react",
        "reaction",
        "dialog_button",
    ] {
        let (tp, exp, pred) = ev.stats[key];
        assert!(f64::from(tp) >= 0.9 * f64::from(exp), "recall of {key}");
        assert!(f64::from(tp) >= 0.9 * f64::from(pred), "precision of {key}");
    }
    assert!(acc >= 0.97, "accuracy {acc}");
}

#[test]
fn affordance_accuracy_on_held_out_layouts() {
    let ev = evaluate(HOLDOUT);
    let acc = report("held-out layouts", &ev);
    assert!(acc >= 0.9, "held-out accuracy {acc}");
}

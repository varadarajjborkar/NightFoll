//! Read steps: take a value off the screen for a later step ("collect its pricing").
//!
//! The text comes from the accessibility tree of the window in front. A tree with no text is not
//! guessed at: the step fails and says the page could not be read. The source (app, window title,
//! address) is kept with the value so the report can say where it came from.

use super::ledger::{Source, Value};
use crate::observe::Observation;
use nf_screen::Element;

/// Longest value kept, in characters.
const MAX_CHARS: usize = 900;
/// Most lines kept.
const MAX_LINES: usize = 14;

/// Words that mean the thing is the page address.
const ADDRESS: &[&str] = &["address", "url", "link", "website", "site", "page", "web"];
/// Words that mean the thing is the page title.
const TITLE: &[&str] = &["title", "heading", "headline"];
/// Words that say the text is about money.
const MONEY: &[&str] = &[
    "price", "prices", "pricing", "cost", "costs", "rate", "rates", "fee", "fees", "tier", "tiers",
    "plan", "plans", "charge", "charges",
];
/// Words in a line that show it is a price.
const PRICE_HINT: &[&str] = &[
    "$", "\u{20b9}", "\u{20ac}", "\u{a3}", "free", "per ", "/m", "/mo", "million", "month",
    "token", "usd", "inr", "eur",
];

fn norm(s: &str) -> String {
    s.to_lowercase()
}

/// Roles that hold page content.
fn is_content(e: &Element) -> bool {
    matches!(
        e.role.as_str(),
        "StaticText" | "Text" | "Cell" | "Row" | "Heading" | "ListItem" | "Link" | "Paragraph"
    ) && !e.label.trim().is_empty()
}

/// Read `what` from the observation. `Err` carries the plain reason.
pub fn read(what: &str, obs: &Observation) -> Result<Value, String> {
    let source = Source {
        app: obs.front_app.clone().unwrap_or_default(),
        window: obs.window_title.clone().unwrap_or_default(),
        url: obs.url.clone().unwrap_or_default(),
    };
    let words: Vec<String> = norm(what)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(&w.as_str()));
    let name = if words.is_empty() {
        "text".to_string()
    } else {
        words.join(" ")
    };
    if has(ADDRESS) && !has(MONEY) {
        return match obs.url.as_deref().filter(|u| !u.is_empty()) {
            Some(u) => Ok(Value {
                name,
                text: u.to_string(),
                source,
            }),
            None => Err("the page address could not be read".into()),
        };
    }
    if has(TITLE) {
        return match obs.window_title.as_deref().filter(|t| !t.is_empty()) {
            Some(t) => Ok(Value {
                name,
                text: t.to_string(),
                source,
            }),
            None => Err("the window title could not be read".into()),
        };
    }
    let Some(els) = obs.elements.as_ref() else {
        return Err("the page could not be read".into());
    };
    let content: Vec<&Element> = els.iter().filter(|e| is_content(e)).collect();
    if content.is_empty() {
        return Err("there is no readable text on the page".into());
    }
    let money = has(MONEY);
    let mut lines: Vec<String> = Vec::new();
    for e in &content {
        let l = e.label.trim();
        let lower = norm(l);
        let keep = if money {
            PRICE_HINT.iter().any(|h| lower.contains(h))
                && (lower.chars().any(|c| c.is_ascii_digit()) || lower.contains("free"))
        } else if words
            .iter()
            .any(|w| w.len() > 3 && lower.contains(w.as_str()))
        {
            true
        } else {
            // "details", "text", "summary": the body of the page
            matches!(
                words.first().map(String::as_str),
                None | Some(
                    "text"
                        | "details"
                        | "info"
                        | "information"
                        | "summary"
                        | "content"
                        | "contents"
                        | "list"
                        | "data"
                        | "table"
                        | "stuff"
                        | "things"
                        | "thing"
                        | "result"
                        | "results"
                        | "output"
                        | "answer"
                )
            )
        };
        if keep && !lines.iter().any(|x| x == l) {
            lines.push(l.to_string());
        }
    }
    if lines.is_empty() {
        return Err(format!("I did not find the {name} on the page"));
    }
    lines.truncate(MAX_LINES);
    let mut text = lines.join("\n");
    if text.chars().count() > MAX_CHARS {
        text = text.chars().take(MAX_CHARS).collect();
    }
    Ok(Value { name, text, source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    fn obs(tree: &str) -> Observation {
        Observation {
            front_app: Some("Chrome".into()),
            window_title: Some("Pricing | Router".into()),
            url: Some("https://router.example/pricing".into()),
            elements: Some(parse_tree(tree)),
            ..Default::default()
        }
    }

    const PAGE: &str = "e1 Window \"Pricing | Router\" @0,0,1000,800\n e2 Heading \"Pricing\" @10,10,100,30\n e3 Row \"model-a | $1.00 per million tokens\" @10,60,400,20\n e4 Row \"model-b | $3.50 per million tokens\" @10,90,400,20\n e5 StaticText \"Free tier: 20 requests a day\" @10,120,400,20\n e6 StaticText \"About us\" @10,150,100,20\n e7 Button \"Sign in\" @900,10,60,20";

    #[test]
    fn pricing_comes_from_rows_with_prices_and_keeps_its_source() {
        let v = read("pricing", &obs(PAGE)).unwrap();
        assert!(v.text.contains("model-a") && v.text.contains("model-b"));
        assert!(v.text.contains("Free tier"));
        assert!(!v.text.contains("About us") && !v.text.contains("Sign in"));
        assert_eq!(v.source.app, "Chrome");
        assert_eq!(v.source.window, "Pricing | Router");
        assert_eq!(v.source.url, "https://router.example/pricing");
    }

    #[test]
    fn the_address_and_the_title_come_from_the_facts() {
        assert_eq!(
            read("address", &obs(PAGE)).unwrap().text,
            "https://router.example/pricing"
        );
        assert_eq!(read("title", &obs(PAGE)).unwrap().text, "Pricing | Router");
    }

    #[test]
    fn a_page_with_no_text_is_not_guessed_at() {
        let e = read(
            "pricing",
            &obs("e1 Window \"W\" @0,0,10,10\n e2 Button \"x\" @0,0,5,5"),
        );
        assert!(e.unwrap_err().contains("no readable text"));
        assert!(read("pricing", &Observation::default())
            .unwrap_err()
            .contains("could not be read"));
        let e = read(
            "pricing",
            &obs("e1 Window \"W\"\n e2 StaticText \"hello there\" @0,0,5,5"),
        );
        assert!(e.unwrap_err().contains("did not find"));
    }
}

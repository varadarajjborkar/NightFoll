//! The speech corrector with the vocabulary of the screen, over the prompt-v6 eval cases (139 demo
//! cases and 79 unseen-app cases, each with the mock screen it ran on). A rewrite is right when it
//! turns the misheard span into the visible name; every other case must come out unchanged.

use nf_digest::{screen_vocabulary, VocabInput, VocabOpts};
use nf_screen::parse_tree;
use nf_vocab::{Corrector, CorrectorConfig};
use serde_json::Value;
use std::path::PathBuf;

fn load(name: &str) -> Vec<Value> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../evals/prompt6")
        .join(name);
    std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Hand-labelled mishearings in the cases: the text as heard, the name it must read as (the
/// lowercase label, or empty when the right answer is to leave it for the resolver).
const MISHEARD: &[(&str, &str)] = &[
    // The chat is named "Me" (the user's own reading of "my jet"): label and kind noun.
    (
        "uh okay, g select me jet. m i sorry m e jet mi jet",
        "me chat",
    ),
    ("click on my jet.", "me chat"),
    ("open me jet", "me chat"),
    ("open mi jet chat", "me chat"),
    ("uh type in r and bains.", ""),
    ("could you please open atarov sarav chat?", "atharv sarav"),
    ("open atharv sarah chat", "atharv sarav"),
    ("open the mail from pria sharma", "priya sharma"),
    ("open anshu verma", "priyanshu verma"),
    ("click on anshu verma chat", "priyanshu verma"),
    ("open avya kapoor", "bhavya kapoor"),
    ("click on bavya kapoor", "bhavya kapoor"),
    (
        "could you please click on ryan bains chat? could you please open his chat?",
        "aaryan bains",
    ),
    ("i asked you to open the ryan bains chat", "aaryan bains"),
];

fn run(name: &str) -> (usize, usize, Vec<String>) {
    let c = Corrector::new(CorrectorConfig::default());
    let (mut right, mut wrong) = (0, 0);
    let mut notes = Vec::new();
    for case in load(name) {
        let st = &case["state"];
        let els = parse_tree(st["ui_tree"].as_str().unwrap_or(""));
        let tabs = strings(&st["tabs"]);
        let running = strings(&st["running"]);
        let installed = strings(&st["installed"]);
        let windows: Vec<String> = st["windows"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|w| w["title"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let v = screen_vocabulary(
            &VocabInput {
                elements: &els,
                window_titles: &windows,
                tab_titles: &tabs,
                running: &running,
                installed: &installed,
                conversation: &[],
            },
            &VocabOpts::default(),
        );
        let text = case["text"].as_str().unwrap();
        let out = c.correct(text, &v);
        let want = MISHEARD
            .iter()
            .find(|(h, _)| *h == text.to_lowercase())
            .map(|(_, w)| *w);
        if out.text == text {
            continue;
        }
        let lower = out.text.to_lowercase().replace(' ', "");
        match want {
            Some(w) if !w.is_empty() && lower.contains(&w.replace(' ', "")) => {
                eprintln!("RIGHT {}: {text:?} -> {:?}", case["id"], out.text);
                right += 1;
            }
            _ => {
                wrong += 1;
                notes.push(format!("{}: {text:?} -> {:?}", case["id"], out.text));
            }
        }
    }
    (right, wrong, notes)
}

#[test]
fn the_demo_cases_get_no_wrong_rewrite() {
    let (right, wrong, notes) = run("cases.jsonl");
    assert_eq!(wrong, 0, "{notes:#?}");
    assert!(right >= 3, "right rewrites: {right}");
}

#[test]
fn the_unseen_app_cases_get_no_wrong_rewrite() {
    let (_, wrong, notes) = run("unseen.jsonl");
    assert_eq!(wrong, 0, "{notes:#?}");
}

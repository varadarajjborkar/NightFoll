//! Run the corrector, with the screen vocabulary of every eval case merged, over the `heard:`
//! lines of demo logs: prints every rewrite so a person can check there is no wrong one.
//! `cargo run -p nf-digest --example stt_logs -- <logs dir> [cases.jsonl ...]`

use nf_digest::{screen_vocabulary, VocabInput, VocabOpts};
use nf_screen::parse_tree;
use nf_vocab::{Corrector, CorrectorConfig, Source};
use serde_json::Value;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = &args[0];
    let mut els = Vec::new();
    let mut installed: Vec<String> = Vec::new();
    for f in &args[1..] {
        for l in std::fs::read_to_string(f).unwrap().lines() {
            let c: Value = serde_json::from_str(l).unwrap();
            els.extend(parse_tree(c["state"]["ui_tree"].as_str().unwrap_or("")));
            for a in c["state"]["installed"].as_array().into_iter().flatten() {
                if let Some(a) = a.as_str() {
                    if !installed.iter().any(|i| i == a) {
                        installed.push(a.to_string());
                    }
                }
            }
        }
    }
    let mut v = screen_vocabulary(
        &VocabInput {
            elements: &els,
            installed: &installed,
            ..VocabInput::default()
        },
        &VocabOpts {
            max_labels: 100_000,
            ..VocabOpts::default()
        },
    );
    v.add("Aaryan Bains", Source::Chat);
    let c = Corrector::new(CorrectorConfig::default());
    let (mut n, mut changed, mut amb) = (0, 0, 0);
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "log") {
            continue;
        }
        for l in std::fs::read_to_string(&p).unwrap_or_default().lines() {
            let Some(rest) = l.strip_prefix("heard: \"") else {
                continue;
            };
            let Some(end) = rest.find("\" (") else {
                continue;
            };
            let text = &rest[..end];
            n += 1;
            let r = c.correct(text, &v);
            if r.text != text {
                changed += 1;
                println!("REWRITE {text:?}\n     -> {:?}", r.text);
                for c in &r.changes {
                    println!(
                        "     ({:?} {:.2}: {:?} -> {:?})",
                        c.source, c.score, c.from, c.to
                    );
                }
            }
            for a in &r.ambiguous {
                amb += 1;
                println!("AMBIG   {text:?}: {:?} could be {:?}", a.from, a.names);
            }
        }
    }
    println!("lines {n}, rewritten {changed}, ambiguous {amb}");
}

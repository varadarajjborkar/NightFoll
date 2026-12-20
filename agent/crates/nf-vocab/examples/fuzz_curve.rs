//! The fuzziness curve: for each fuzziness value, how many labelled mishearings the corrector
//! fixes and how many correct lines it changes by mistake.
//!
//! ```text
//! cargo run -p nf-vocab --release --example fuzz_curve -- \
//!     --errors evals/stt/demo_errors.tsv --vocab evals/stt/demo_vocab.tsv \
//!     --clean evals/stt/clean_commands.txt --logs ~/nightfoll-data/demo
//! ```
//!
//! `--logs` is optional: every distinct `heard:` line of the demo logs that is not a labelled
//! error counts as a correct line (a change there is a false correction unless it is one the
//! labels missed, which the listing shows).

use nf_vocab::{Corrector, CorrectorConfig, Source, Vocabulary};
use std::collections::HashSet;
use std::path::PathBuf;

fn norm(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn read(path: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read {path}: {e}"))
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

fn demo_lines(dir: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "log"))
        .collect();
    files.sort();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        for l in text.lines() {
            let Some(rest) = l.strip_prefix("heard: \"") else {
                continue;
            };
            let Some(end) = rest.find("\" (") else {
                continue;
            };
            let h = rest[..end].to_string();
            if seen.insert(h.clone()) {
                out.push(h);
            }
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let errors_path = arg("--errors").expect("--errors <tsv>");
    let vocab_path = arg("--vocab").expect("--vocab <tsv>");
    let clean_path = arg("--clean");
    let logs = arg("--logs");
    let list_at: Vec<f64> = arg("--list")
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_else(|| vec![0.6, 0.8, 1.0]);

    let mut vocab = Vocabulary::new();
    for l in read(&vocab_path) {
        let mut p = l.splitn(2, '\t');
        let (src, name) = (p.next().unwrap(), p.next().expect("source<TAB>name"));
        let s = match src {
            "visible" => Source::Visible,
            "running" => Source::Running,
            "chat" => Source::Chat,
            "installed" => Source::Installed,
            other => panic!("unknown source {other}"),
        };
        vocab.add(name, s);
    }
    vocab.add_sites();

    let errors: Vec<(String, String, String)> = read(&errors_path)
        .iter()
        .map(|l| {
            let p: Vec<&str> = l.split('\t').collect();
            (p[0].to_string(), p[1].to_string(), p[2].to_string())
        })
        .collect();
    let labelled: HashSet<String> = errors.iter().map(|e| e.0.clone()).collect();
    let mut clean: Vec<(String, &str)> = Vec::new();
    if let Some(p) = &clean_path {
        clean.extend(read(p).into_iter().map(|l| (l, "synthetic")));
    }
    if let Some(d) = &logs {
        let d = d.replacen('~', &std::env::var("HOME").unwrap_or_default(), 1);
        clean.extend(
            demo_lines(&d)
                .into_iter()
                .filter(|l| !labelled.contains(l))
                .map(|l| (l, "demo")),
        );
    }
    let n_demo_clean = clean.iter().filter(|c| c.1 == "demo").count();
    println!(
        "{} labelled mishearings ({} demo, {} synthetic), {} correct lines ({} synthetic, {} demo), {} vocabulary terms\n",
        errors.len(),
        errors.iter().filter(|e| e.2 == "demo").count(),
        errors.iter().filter(|e| e.2 == "synthetic").count(),
        clean.len(),
        clean.len() - n_demo_clean,
        n_demo_clean,
        vocab.len()
    );
    println!("| fuzziness | fixed | fixed demo | wrong fix | missed | false corrections (synthetic) | false corrections (demo) |");
    println!("|---|---|---|---|---|---|---|");
    let n_demo_err = errors.iter().filter(|e| e.2 == "demo").count();
    let mut listings = String::new();
    for step in 0..=20 {
        let f = f64::from(step) / 20.0;
        let c = Corrector::new(CorrectorConfig {
            fuzziness: f,
            ..Default::default()
        });
        let (mut fixed, mut fixed_demo, mut wrong, mut missed) = (0, 0, 0, 0);
        let mut wrong_list = Vec::new();
        let mut missed_list = Vec::new();
        for (h, i, k) in &errors {
            let out = c.correct(h, &vocab).text;
            if norm(&out) == norm(i) {
                fixed += 1;
                if k == "demo" {
                    fixed_demo += 1;
                }
            } else if norm(&out) == norm(h) {
                missed += 1;
                missed_list.push(format!("  missed: {h:?} (wanted {i:?})"));
            } else {
                wrong += 1;
                wrong_list.push(format!("  {h:?} -> {out:?} (wanted {i:?})"));
            }
        }
        let (mut fs, mut fd) = (0, 0);
        let mut false_list = Vec::new();
        for (l, k) in &clean {
            let out = c.correct(l, &vocab).text;
            if norm(&out) != norm(l) {
                if *k == "synthetic" {
                    fs += 1;
                } else {
                    fd += 1;
                }
                false_list.push(format!("  {l:?} -> {out:?}"));
            }
        }
        println!(
            "| {f:.2} | {fixed}/{} | {fixed_demo}/{n_demo_err} | {wrong} | {missed} | {fs}/{} | {fd}/{n_demo_clean} |",
            errors.len(),
            clean.len() - n_demo_clean
        );
        if list_at.iter().any(|x| (x - f).abs() < 1e-9) {
            listings.push_str(&format!(
                "\nfuzziness {f:.2}: wrong fixes, misses and false corrections\n"
            ));
            for l in wrong_list
                .iter()
                .chain(missed_list.iter())
                .chain(false_list.iter())
            {
                listings.push_str(l);
                listings.push('\n');
            }
        }
    }
    print!("{listings}");
}

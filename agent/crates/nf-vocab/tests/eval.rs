//! The corrector against the labelled mishearings of the 2026-12-20 demo and the committed
//! correct commands (`evals/stt/`). The full curve over the demo logs is the `fuzz_curve`
//! example; this test keeps the default setting honest in CI.

use nf_vocab::{Corrector, CorrectorConfig, Source, Vocabulary};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../evals/stt")
}

fn lines(name: &str) -> Vec<String> {
    std::fs::read_to_string(root().join(name))
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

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

fn vocab() -> Vocabulary {
    let mut v = Vocabulary::new();
    for l in lines("demo_vocab.tsv") {
        let (src, name) = l.split_once('\t').unwrap();
        let s = match src {
            "visible" => Source::Visible,
            "running" => Source::Running,
            "chat" => Source::Chat,
            _ => Source::Installed,
        };
        v.add(name, s);
    }
    v.add_sites();
    v
}

fn corrector(f: f64) -> Corrector {
    Corrector::new(CorrectorConfig {
        fuzziness: f,
        ..Default::default()
    })
}

#[test]
fn default_fuzziness_fixes_the_demo_mishearings_and_changes_no_correct_line() {
    let v = vocab();
    let c = corrector(nf_config_default());
    let mut demo = 0;
    for l in lines("demo_errors.tsv") {
        let p: Vec<&str> = l.split('\t').collect();
        let out = c.correct(p[0], &v).text;
        if p[2] == "demo" {
            assert_eq!(norm(&out), norm(p[1]), "demo line not fixed: {:?}", p[0]);
            demo += 1;
        }
    }
    assert!(demo >= 15);
    for l in lines("clean_commands.txt") {
        let out = c.correct(&l, &v);
        assert_eq!(
            norm(&out.text),
            norm(&l),
            "false correction: {l:?} -> {:?}",
            out.text
        );
        assert!(out.changes.is_empty());
    }
}

#[test]
fn fuzziness_zero_changes_nothing_and_more_never_fixes_less_at_the_default() {
    let v = vocab();
    let off = corrector(0.0);
    let default = corrector(nf_config_default());
    let (mut off_fixed, mut def_fixed) = (0, 0);
    for l in lines("demo_errors.tsv") {
        let p: Vec<&str> = l.split('\t').collect();
        assert_eq!(off.correct(p[0], &v).text, p[0]);
        if norm(&off.correct(p[0], &v).text) == norm(p[1]) {
            off_fixed += 1;
        }
        if norm(&default.correct(p[0], &v).text) == norm(p[1]) {
            def_fixed += 1;
        }
    }
    assert!(def_fixed >= off_fixed + 20, "{def_fixed} vs {off_fixed}");
}

/// The default of `[stt] fuzziness` (kept equal to `SttConfig::default()` by a test there).
fn nf_config_default() -> f64 {
    0.6
}

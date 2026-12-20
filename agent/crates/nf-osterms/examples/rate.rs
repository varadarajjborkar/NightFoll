//! How often does the lookup add lines, and how long does it take?
//!
//! `cargo run -p nf-osterms --example rate --release -- macos texts.txt` (one request per line).

use nf_core_types::Platform;
use nf_osterms::OsTerms;
use std::time::Instant;

fn main() {
    let mut a = std::env::args().skip(1);
    let platform = Platform::parse(&a.next().expect("platform")).expect("macos or windows");
    let text = std::fs::read_to_string(a.next().expect("file")).expect("read");
    let t = OsTerms::embedded(platform);
    let (mut n, mut hit, mut chars, mut worst_ms) = (0usize, 0usize, 0usize, 0f64);
    let mut shown = 0;
    let start = Instant::now();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let t0 = Instant::now();
        let l = t.lookup(line, 900);
        worst_ms = worst_ms.max(t0.elapsed().as_secs_f64() * 1000.0);
        n += 1;
        if let Some(l) = l {
            hit += 1;
            chars += l.len();
            if shown < 25 && std::env::var_os("SHOW").is_some() {
                shown += 1;
                println!(
                    "{line:?} -> {}",
                    l.replace('\n', " | ").chars().take(110).collect::<String>()
                );
            }
        }
    }
    println!(
        "{n} requests, {hit} got lookup lines ({:.1}%), avg {} chars, mean {:.3} ms, worst {:.3} ms",
        100.0 * hit as f64 / n.max(1) as f64,
        chars / hit.max(1),
        start.elapsed().as_secs_f64() * 1000.0 / n.max(1) as f64,
        worst_ms
    );
}

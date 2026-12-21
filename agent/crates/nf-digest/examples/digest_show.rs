//! Print the digest of tree files: `digest_show [--request "words"] FILE...`.

use nf_digest::{DigestInput, Digester};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut request = String::new();
    if args.first().map(String::as_str) == Some("--request") {
        args.remove(0);
        request = args.remove(0);
    }
    for f in args {
        let tree = std::fs::read_to_string(&f).expect("read");
        let mut d = Digester::new();
        let out = d.build(&DigestInput {
            tree: &tree,
            front_app: Some("App"),
            request: &request,
            ..DigestInput::default()
        });
        println!(
            "=== {f}: {} elements, {} tokens, {} us, level {}",
            out.elements, out.tokens, out.build_us, out.level
        );
        println!("{}", out.text);
    }
}

#!/usr/bin/env python3
"""False-match probe for the fast-path resolver.

  probe_resolver.py --bin PATH/TO/fp_eval [--apps evals/understanding/apps.fixture.txt] [--words /usr/share/dict/words]

Feeds ordinary English words and short phrases ("the door") to the resolver
and counts how many resolve as an installed app or a site. None of them is a
request to open anything, so every hit counts as a false match, except the
few words that really are app or site names (listed in the output so they
can be judged by eye). Deterministic (fixed seed).
"""
import argparse, collections, json, random, subprocess, sys, tempfile
from pathlib import Path


def run(binary, apps, lines):
    with tempfile.NamedTemporaryFile("w", suffix=".txt") as f:
        f.write("\n".join(lines) + "\n")
        f.flush()
        p = subprocess.run([binary, "--apps", apps, "--probe", f.name], capture_output=True, text=True, check=True)
    return json.loads(p.stdout)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--apps", default="evals/understanding/apps.fixture.txt")
    ap.add_argument("--words", default="/usr/share/dict/words")
    ap.add_argument("--n", type=int, default=5000)
    a = ap.parse_args()
    random.seed(7)
    w = [x.strip().lower() for x in Path(a.words).read_text(errors="ignore").splitlines() if x.strip().isalpha() and 4 <= len(x.strip()) <= 12]
    random.shuffle(w)
    singles = w[: a.n]
    phrases = [f"the {x}" for x in w[a.n : a.n + 800]] + [f"{x} {y}" for x, y in zip(w[a.n + 1000 : a.n + 1800], w[a.n + 2000 : a.n + 2800])]
    for label, lines in (("single English words", singles), ("two-word phrases", phrases)):
        d = run(a.bin, a.apps, lines)
        tiers = collections.Counter(h.split(" -> ")[1].split(" ")[0] for h in d["hits"])
        n = d["probed"]
        hits = len(d["hits"])
        print(f"{label}: {n} probed, {hits} resolved ({100 * hits / n:.2f}%), by tier {dict(tiers)}")
        print("  " + "; ".join(d["hits"][:60]))


if __name__ == "__main__":
    main()

"""Spec 0.3.0 warm-start data: pointer examples (seed rows + synthetic) and the pointer dev set.

    python -m nf_train.build_pointer_data --suite ../../evals/commands/suite.v1.jsonl --out ~/nightfoll-data/datasets/planner03 --n 2500

Writes pointer.jsonl (train and val rows, source `nightfoll-pointer`, so the NightFoll planner system prompt with the context is used),
negatives.jsonl (clarify, no-tool and danger-refusal rows), dev_pointer.jsonl (the 123 suite 1.2.0 pointer rows, source `nightfoll-suite`, never trained on) and exclude_hashes.txt (hashes of every
suite utterance, any split). Training rows that collide with a suite utterance are dropped.
"""

from __future__ import annotations

import argparse
import json
import os

from .common import read_jsonl, write_jsonl
from .data_plan import drop_excluded, utterance_hash
from .nf_commands import to_row
from .nf_pointer import generate, negatives, seed_rows


def suite_pointer_rows(path: str) -> list[dict]:
    out = []
    for r in read_jsonl(path):
        if r.get("provenance", {}).get("suite_version") != "1.2.0" or r.get("split") != "dev":
            continue
        if r.get("expect") == "call":
            target = {"kind": "calls", "calls": [{"name": c["tool"], "arguments": c.get("args", {})} for c in r["calls"]]}
        else:
            target = {"kind": "clarify", "text": ""}
        plat = r.get("platform", "any")
        out.append({"id": f"suite-{r['id']}", "source": "nightfoll-suite", "category": r["family"], "domain": r.get("domain", ""),
                    "platform": plat if plat in ("macos", "windows") else "macos", "context": r.get("context") or {},
                    "messages": [{"role": "user", "content": r["text"]}], "tools": "nightfoll", "target": target, "split": "dev", "unordered": bool(r.get("unordered"))})
    return out


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--suite", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--n", type=int, default=2500)
    ap.add_argument("--n-neg", type=int, default=1500)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    out = os.path.expanduser(a.out)
    os.makedirs(out, exist_ok=True)
    suite = list(read_jsonl(a.suite))
    hashes = {utterance_hash(r["text"]) for r in suite}
    ex = seed_rows() + generate(a.n, a.seed)
    rows = [to_row(e, i) for i, e in enumerate(ex)]
    for r in rows:
        r["source"] = "nightfoll-pointer"
    rows, dropped = drop_excluded(rows, hashes)
    write_jsonl(os.path.join(out, "pointer.jsonl"), rows)
    neg = [to_row(e, i) for i, e in enumerate(negatives(a.n_neg, a.seed))]
    for r in neg:
        r["source"] = "nightfoll-negatives"
    neg, ndrop = drop_excluded(neg, hashes)
    write_jsonl(os.path.join(out, "negatives.jsonl"), neg)
    dev = suite_pointer_rows(a.suite)
    write_jsonl(os.path.join(out, "dev_pointer.jsonl"), dev)
    with open(os.path.join(out, "exclude_hashes.txt"), "w") as f:
        f.write("\n".join(sorted(hashes)) + "\n")
    stats = {"pointer_rows": len(rows), "dropped_suite_collisions": dropped, "negatives": len(neg), "negatives_dropped": ndrop, "dev_pointer": len(dev), "val": sum(r["split"] == "val" for r in rows)}
    print(json.dumps(stats))
    return stats


if __name__ == "__main__":
    main()

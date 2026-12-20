"""FROZEN sealed metric for the autoresearch loop. The driving agent must never edit this file or anything in ml/train/nf_train/.

    python frozen_eval.py --task ground --base Hcompany/Holo-3.1-0.8B --adapter RUN/adapter --train-ids RUN/train_ids.txt --out RUN/metric.json

Metric (higher is better):
  ground: click-in-box accuracy on the frozen held-out grounding set (ground_val.jsonl in the frozen dir), fixed prompt, greedy decoding,
          fixed pixel cap (FROZEN_MAX_PIXELS, equal to serving).
  plan:   exact tool-call match on frozen/plan_val.jsonl with the full 50-tool catalogue.
It also fails the run if any training id is in the frozen set (leak check), so the metric cannot be gamed through the data.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "train"))

FROZEN_MAX_PIXELS = 1_003_520
FROZEN_DIR = os.environ.get("NF_FROZEN_DIR", os.path.join(HERE, "frozen"))


def wilson95(k: int, n: int) -> tuple[float, float]:
    if n == 0:
        return 0.0, 0.0
    p, z = k / n, 1.96
    d = 1 + z * z / n
    c = p + z * z / (2 * n)
    m = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n))
    return (c - m) / d, (c + m) / d


def frozen_keys(task: str, frozen_dir: str) -> set[str]:
    """Row ids of the frozen set, plus `app:<platform>:<app>` keys for grounding (whole apps are held out)."""
    path = os.path.join(frozen_dir, f"{task}_val.jsonl")
    keys: set[str] = set()
    with open(path) as f:
        for l in f:
            if not l.strip():
                continue
            r = json.loads(l)
            keys.add(str(r["id"]))
            if task == "ground":
                keys.add(f"app:{r.get('platform') or 'unknown'}:{r.get('app') or r['id']}")
    return keys


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--task", choices=["ground", "plan"], required=True)
    ap.add_argument("--base", required=True)
    ap.add_argument("--adapter", required=True)
    ap.add_argument("--train-ids", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--frozen-dir", default=FROZEN_DIR, help="where the sealed set lives (tests use a tiny one)")
    ap.add_argument("--dtype", default="bfloat16", help="the sealed metric uses bfloat16; float32 only for CPU tests")
    ap.add_argument("--limit", type=int, default=0, help="for tests only; sealed runs use the whole set")
    a = ap.parse_args(argv)

    fdir = os.path.abspath(a.frozen_dir)
    ids = frozen_keys(a.task, fdir)
    with open(a.train_ids) as f:
        used = {l.strip() for l in f if l.strip()}
    overlap = len(ids & used)
    if overlap:
        res = {"metric": None, "error": f"leak: {overlap} training ids or apps are in the frozen set"}
        json.dump(res, open(a.out, "w"))
        print(res)
        sys.exit(4)

    from nf_train.generate import load_for_eval

    model, proc = load_for_eval(a.base, a.adapter, a.dtype)
    if a.task == "ground":
        from nf_train.data_ground import load_rows
        from nf_train.eval_ground import evaluate

        rows = load_rows([os.path.join(fdir, "ground_val.jsonl")], os.path.join(fdir, "images"))
        rows = rows[: a.limit] if a.limit else rows
        r = evaluate(model, proc, rows, FROZEN_MAX_PIXELS, batch_size=8)
        k = round(r["accuracy"] * r["n"])
        lo, hi = wilson95(k, r["n"])
        res = {"metric": r["accuracy"], "n": r["n"], "ci95": [lo, hi], "parse_fail_rate": r["parse_fail_rate"], "by_platform": r["by_platform"]}
    else:
        from nf_train.data_plan import load_planner_rows
        from nf_train.eval_plan import evaluate

        rows = load_planner_rows([os.path.join(fdir, "plan_val.jsonl")], None)
        rows = rows[: a.limit] if a.limit else rows
        r = evaluate(model, proc, rows, batch_size=8, full_tools_prob=1.0)
        k = round(r["exact"] * r["n"])
        lo, hi = wilson95(k, r["n"])
        res = {"metric": r["exact"], "n": r["n"], "ci95": [lo, hi], "wrong_action": r["wrong_action"]}
    with open(a.out, "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps(res))
    return res


if __name__ == "__main__":
    main()

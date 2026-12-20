"""One-time (human or coordinator) creation of the frozen eval sets. Never run by the driving agent.

    python build_frozen_set.py --task ground --data train.jsonl --root DATA_ROOT --n 800
    python build_frozen_set.py --task plan --data nightfoll.jsonl --n 800

ground: picks whole held-out apps (hash rule nf_train.data_ground.frozen_holdout, which every trainer also uses to drop them), balanced
        over platforms, copies the images into frozen/images so the set is self contained, and writes frozen/ground_val.jsonl.
plan:   takes rows already marked split=val by the template generator (unseen target signatures), full catalogue at eval time.
Then run `python run.py seal --lock` to record the hashes.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import shutil
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "train"))
DEFAULT_OUT = os.environ.get("NF_FROZEN_DIR", os.path.join(HERE, "frozen"))


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--task", choices=["ground", "plan"], required=True)
    ap.add_argument("--data", nargs="+", required=True)
    ap.add_argument("--root", default="")
    ap.add_argument("--n", type=int, default=800)
    ap.add_argument("--out", default=DEFAULT_OUT)
    ap.add_argument("--seed", type=int, default=1234)
    a = ap.parse_args()
    FROZEN = os.path.expanduser(a.out)
    os.makedirs(FROZEN, exist_ok=True)
    rng = random.Random(a.seed)
    if a.task == "ground":
        from nf_train.common import read_jsonl, write_jsonl

        rows = [r for p in a.data for r in read_jsonl(os.path.expanduser(p))]
        from nf_train.data_ground import frozen_holdout

        held = [r for r in rows if frozen_holdout(r.get("platform"), r.get("app"), r["id"])]
        by: dict[str, list] = {}
        for r in held:
            by.setdefault(r.get("platform", "?"), []).append(r)
        per = max(1, a.n // max(1, len(by)))
        pick = [x for v in by.values() for x in rng.sample(v, min(per, len(v)))]
        os.makedirs(os.path.join(FROZEN, "images"), exist_ok=True)
        out = []
        for r in pick:
            src = r["image"] if os.path.isabs(r["image"]) else os.path.join(os.path.expanduser(a.root), r["image"])
            rel = f"{r['id']}{os.path.splitext(src)[1]}"
            shutil.copy(src, os.path.join(FROZEN, "images", rel))
            out.append({**r, "image": rel})
        write_jsonl(os.path.join(FROZEN, "ground_val.jsonl"), out)
        print(f"frozen ground set: {len(out)} rows from {len(by)} platforms")
    else:
        from nf_train.common import read_jsonl, write_jsonl

        rows = [r for p in a.data for r in read_jsonl(os.path.expanduser(p)) if r.get("split") == "val" and r.get("source") == "nightfoll-templates"]
        pick = rng.sample(rows, min(a.n, len(rows)))
        write_jsonl(os.path.join(FROZEN, "plan_val.jsonl"), pick)
        print(f"frozen plan set: {len(pick)} rows")


if __name__ == "__main__":
    main()

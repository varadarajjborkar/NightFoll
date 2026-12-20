"""Grounding eval: click-in-box accuracy on a unified grounding JSONL (ScreenSpot-v2/Pro, UI-Vision, held-out macOS/Windows).

    python -m nf_train.eval_ground --base Hcompany/Holo-3.1-4B [--adapter runs/ground_sft/adapter] \
        --data eval_set.jsonl [--root DIR] --out results.json [--limit N] [--max-pixels 1003520]

Reports overall accuracy, by platform, by source, by app (worst 10), parse-failure rate, and mean seconds per sample.
"""

from __future__ import annotations

import argparse
import json
import os
import time
from collections import defaultdict

from .common import set_seed
from .data_ground import GroundRow, load_image, load_rows
from .generate import generate_batch, load_for_eval
from .prompts import ground_messages
from .rewards import parse_point, point_in_box


def evaluate(model, proc, rows: list[GroundRow], max_pixels: int, batch_size: int = 8) -> dict:
    t0 = time.time()
    hits, fails, ids, pts = [], 0, [], []
    by = {"platform": defaultdict(list), "source": defaultdict(list), "app": defaultdict(list)}
    for i in range(0, len(rows), batch_size):
        chunk = rows[i : i + batch_size]
        imgs = [load_image(r.image, max_pixels) for r in chunk]
        texts = [proc.apply_chat_template(ground_messages(r.instruction, im), add_generation_prompt=True, tokenize=False, enable_thinking=False) for r, im in zip(chunk, imgs)]
        outs = generate_batch(model, proc, texts, imgs, max_new_tokens=24)
        for r, o in zip(chunk, outs):
            pt = parse_point(o)
            fails += pt is None
            ok = point_in_box(pt, r.bbox1000)
            hits.append(ok)
            ids.append(r.id)
            pts.append(list(pt) if pt else None)
            by["platform"][r.platform].append(ok)
            by["source"][r.source].append(ok)
            by["app"][r.app or "?"].append(ok)
    n = max(1, len(hits))
    worst = sorted(((sum(v) / len(v), k, len(v)) for k, v in by["app"].items() if len(v) >= 5))[:10]
    return {
        "n": len(hits), "accuracy": sum(hits) / n, "parse_fail_rate": fails / n, "sec_per_sample": (time.time() - t0) / n,
        "by_platform": {k: {"acc": sum(v) / len(v), "n": len(v)} for k, v in by["platform"].items()},
        "by_source": {k: {"acc": sum(v) / len(v), "n": len(v)} for k, v in by["source"].items()},
        "worst_apps": [{"app": k, "acc": a, "n": c} for a, k, c in worst],
        "per_row": [{"id": i, "hit": bool(h), "pt": p} for i, h, p in zip(ids, hits, pts)],
    }


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--adapter")
    ap.add_argument("--data", nargs="+", required=True)
    ap.add_argument("--root", default="")
    ap.add_argument("--split", default=None, help="only rows with this split value")
    ap.add_argument("--out", required=True)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--max-pixels", type=int, default=1_003_520)
    ap.add_argument("--batch-size", type=int, default=8)
    ap.add_argument("--dtype", default="bfloat16")
    a = ap.parse_args(argv)
    set_seed(0)
    rows = load_rows(a.data, a.root)
    if a.split:
        rows = [r for r in rows if r.split == a.split]
    if a.limit:
        rows = rows[: a.limit]
    model, proc = load_for_eval(a.base, a.adapter, a.dtype)
    res = evaluate(model, proc, rows, a.max_pixels, a.batch_size)
    res.update({"base": a.base, "adapter": a.adapter, "data": a.data, "max_pixels": a.max_pixels})
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    with open(a.out, "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: v for k, v in res.items() if k in ("n", "accuracy", "parse_fail_rate", "sec_per_sample", "by_platform")}, indent=1))
    return res


if __name__ == "__main__":
    main()

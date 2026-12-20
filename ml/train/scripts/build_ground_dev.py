"""Build the grounder dev slice (for checkpoint selection) and a pool of fresh rows (for a continuation run).

    python scripts/build_ground_dev.py --train merged.jsonl --dev dev.jsonl --fresh fresh.jsonl \
        --src ginput/guiset/osatlas_macos.jsonl --src ... [--n-val 120] [--n-heldout 400] [--n-fresh 6900]

dev.jsonl = the trainer's own validation split (the first n_val rows of split_by_app on the training file, `dev_part: val`; for sources
without an app name this split is by row id, so a screenshot can sit on both sides) plus n_heldout rows whose screenshot never appears
in the training file (`dev_part: heldout`, one row per screenshot, spread over the sources). fresh.jsonl = rows that are not in the training file and whose screenshot is not in the dev slice (a screenshot
that was trained on may come back with a different target element), sampled per source with the same weights as the training mix. Neither file contains the
frozen-metric apps or guirilla_test, and nothing here is ScreenSpot-v2 or another eval set. A source that cannot fill its quota
(osatlas and screen2ax have almost no unseen screenshots) is topped up from the other sources.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
from nf_train.common import read_jsonl, write_jsonl  # noqa: E402
from nf_train.data_ground import drop_frozen, frozen_holdout, load_rows, split_by_app, to_bbox1000  # noqa: E402

MIX = {"osatlas_macos": 0.35, "screen2ax_task": 0.20, "uground_8k": 0.20, "groundcua": 0.15, "guirilla_train": 0.10}


def candidates(path: str, seen_images: set[str]) -> list[dict]:
    root = os.path.dirname(os.path.abspath(path))
    out = []
    for r in read_jsonl(path):
        img = r.get("image", "")
        full = img if os.path.isabs(img) else os.path.join(root, img)
        if full in seen_images or frozen_holdout(r.get("platform"), r.get("app", ""), str(r.get("id"))):
            continue
        try:
            to_bbox1000(r)
        except (KeyError, ValueError):
            continue
        if not os.path.exists(full):
            continue
        r = dict(r, image=full)
        r.setdefault("source", os.path.basename(path).replace(".jsonl", ""))
        out.append(r)
    return out


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--train", required=True)
    ap.add_argument("--dev", required=True)
    ap.add_argument("--fresh", required=True)
    ap.add_argument("--src", action="append", required=True)
    ap.add_argument("--n-val", type=int, default=120)
    ap.add_argument("--n-heldout", type=int, default=400)
    ap.add_argument("--n-fresh", type=int, default=6900)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--val-frac", type=float, default=0.02)
    a = ap.parse_args(argv)
    rng = random.Random(a.seed)
    train_dicts = {str(r["id"]): r for r in read_jsonl(a.train)}
    train_images = {r["image"] for r in train_dicts.values()}
    _, val = split_by_app(drop_frozen(load_rows([a.train])), a.val_frac, 0)  # same split and seed as sft.build_data
    dev = [dict(train_dicts[v.id], dev_part="val") for v in val[: a.n_val]]
    val_images = {r["image"] for r in dev}
    stats: dict = {"val": len(dev), "train_images": len(train_images)}
    names = {os.path.basename(p).replace(".jsonl", ""): p for p in a.src}
    pools: dict[str, list[dict]] = {}
    for n, p in names.items():
        c = candidates(p, train_images)
        by_img: dict[str, list[dict]] = {}
        for r in c:
            by_img.setdefault(r["image"], []).append(r)
        imgs = sorted(by_img)
        rng.shuffle(imgs)
        pools[n] = [by_img[i] for i in imgs]  # list of rows per unseen screenshot
        stats[f"{n}_unseen_screenshots"] = len(imgs)
    tot = sum(MIX[n] for n in pools)
    used: set[str] = set(val_images)
    for n, groups in pools.items():
        q = round(a.n_heldout * MIX[n] / tot)
        take = [g for g in groups if g[0]["image"] not in used][:q]
        for g in take:
            dev.append(dict(rng.choice(g), dev_part="heldout"))
            used.add(g[0]["image"])
        stats[f"{n}_heldout"] = len(take)
    short = a.n_heldout - sum(1 for r in dev if r["dev_part"] == "heldout")
    if short > 0:
        rest = [g for gs in pools.values() for g in gs if g[0]["image"] not in used]
        rng.shuffle(rest)
        for g in rest[:short]:
            dev.append(dict(rng.choice(g), dev_part="heldout"))
            used.add(g[0]["image"])
        stats["heldout_topup"] = min(short, len(rest))
    train_ids = set(train_dicts)
    fresh: list[dict] = []
    left: list[dict] = []
    for n, p in names.items():
        rows = [r for r in candidates(p, set()) if str(r["id"]) not in train_ids and r["image"] not in used]
        rng.shuffle(rows)
        q = round(a.n_fresh * MIX[n] / tot)
        fresh.extend(rows[:q])
        left.extend(rows[q:])
        stats[f"{n}_fresh"] = min(q, len(rows))
    if len(fresh) < a.n_fresh:
        rng.shuffle(left)
        fresh.extend(left[: a.n_fresh - len(fresh)])
        stats["fresh_topup"] = min(a.n_fresh - len(fresh), len(left))
    rng.shuffle(fresh)
    write_jsonl(a.dev, dev)
    write_jsonl(a.fresh, fresh)
    stats.update({"dev_total": len(dev), "fresh_total": len(fresh)})
    print(json.dumps(stats))
    return stats


if __name__ == "__main__":
    main()

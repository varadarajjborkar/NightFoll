#!/usr/bin/env python3
"""UGround-V1-8k (web, non-commercial upstream) -> unified grounding JSONL with point targets.

Input : <root>/raw/uground_8k/{metadata/hf_train.json, images/*.png}
Output: <root>/processed/grounding/uground_8k.jsonl
The source labels are click points, not boxes. Rows carry `point` (pixels) and a synthetic +-10 px
box with `bbox_synthetic: true` so the unified loader still works; use the point for center-style SFT
and do not use the box for hit/miss rewards.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, JsonlWriter, LeakGuard, grounding_row, phash_file, write_card  # noqa: E402

LICENSE = "Apache-2.0 tag on the Hub (derived from CC-BY-NC-SA UGround)"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--allow-no-eval-hashes", action="store_true")
    a = ap.parse_args()
    root = a.root.expanduser()
    base = root / "raw/uground_8k"
    guard = LeakGuard(root, allow_missing=a.allow_no_eval_hashes)
    out = JsonlWriter(root / "processed/grounding/uground_8k.jsonl")
    drop: Counter = Counter()
    meta = json.load(open(base / "metadata/hf_train.json"))
    for n, e in enumerate(meta):
        if a.limit and n >= a.limit:
            break
        p = base / "images" / e["img_url"]
        if not p.is_file():
            drop["missing_image"] += 1
            continue
        w, h = e["img_size"]
        ph = phash_file(p)
        if (leak := guard.leaks(ph)):
            drop[f"leak_{leak}"] += 1
            continue
        split = "val" if int(hashlib.sha256(e["img_url"].encode()).hexdigest()[:8], 16) % 100 < 3 else "train"
        for i, el in enumerate(e["element"]):
            x, y = el["point"]
            row = grounding_row(id=f"uground_8k:{e['img_url']}:{i}", image=str(p.relative_to(root)), width=w, height=h,
                                instruction=el["instruction"], bbox_px=[x - 10, y - 10, x + 10, y + 10], platform="web",
                                app="web", source="uground_8k", license=LICENSE, split=split, phash=ph)
            if row is None:
                drop["bad_row"] += 1
                continue
            row["point"] = [x, y]
            row["bbox_synthetic"] = True
            out.write(row)
    out.close()
    write_card(root / "processed/grounding/uground_8k.card.json", "UGround-V1-8k grounding (points, non-commercial upstream)", out.stats,
               {"rows": out.n, "dropped": dict(drop), "license": LICENSE, "leak_checked_images": guard.checked,
                "note": "point labels; boxes are synthetic +-10 px"})
    print(f"uground_8k: {out.n} rows, dropped {dict(drop)}")


if __name__ == "__main__":
    main()

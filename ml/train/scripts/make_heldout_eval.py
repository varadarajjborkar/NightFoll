#!/usr/bin/env python3
"""Grounding eval files for the two benchmarks that must stay fully held out: UI-Vision (element grounding) and OSWorld-G.

    python3 make_heldout_eval.py --out ~/nightfoll-data/evals/heldout [--ui-vision-n 600]

They are never trained on, never used for selection or early stopping: they are scored once per candidate adapter, after training, next to the old adapter. Writes
ui_vision.jsonl and osworld_g.jsonl (unified grounding rows, bbox in pixels, absolute image paths) and the images of OSWorld-G (extracted from the parquet).
Sources: ~/nightfoll-data/raw/ui_vision and ~/nightfoll-data/raw/osworld_g (downloaded 18 Dec).
"""
from __future__ import annotations

import argparse
import json
import os
import random

RAW = os.path.expanduser("~/nightfoll-data/raw")


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--ui-vision-n", type=int, default=600)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    out = os.path.expanduser(a.out)
    os.makedirs(os.path.join(out, "osworld_g_images"), exist_ok=True)
    rng = random.Random(a.seed)
    rows = []
    for kind in ("basic", "functional", "spatial"):
        for i, r in enumerate(json.load(open(f"{RAW}/ui_vision/annotations/element_grounding/element_grounding_{kind}.json"))):
            p = f"{RAW}/ui_vision/images/{r['image_path']}"
            if not os.path.exists(p):
                continue
            w, h = r["image_size"]
            x0, y0, x1, y1 = r["bbox"]
            rows.append({"id": f"ui_vision:{kind}:{i}", "image": p, "width": w, "height": h, "instruction": r["prompt_to_evaluate"], "bbox": [x0, y0, x1, y1], "platform": "desktop",
                         "app": r.get("platform", ""), "source": f"ui_vision_{kind}", "split": "test"})
    rng.shuffle(rows)
    uiv = rows[: a.ui_vision_n]
    import pyarrow.parquet as pq

    og = []
    pf = pq.ParquetFile(f"{RAW}/osworld_g/data/test-00000-of-00001.parquet")
    for g in range(pf.metadata.num_row_groups):
        for r in pf.read_row_group(g).to_pylist():
            if r["box_type"] != "bbox":
                continue
            p = os.path.join(out, "osworld_g_images", r["image_path"])
            if not os.path.exists(p):
                open(p, "wb").write(r["image"]["bytes"])
            x0, y0, x1, y1 = r["mimo_bbox"]
            w, h = r["image_size"]
            og.append({"id": f"osworld_g:{r['id']}", "image": p, "width": w, "height": h, "instruction": r["instruction"], "bbox": [x0, y0, x1, y1], "platform": "desktop", "app": "",
                       "source": "osworld_g", "split": "test"})
    for name, rs in (("ui_vision.jsonl", uiv), ("osworld_g.jsonl", og)):
        with open(os.path.join(out, name), "w") as f:
            f.write("".join(json.dumps(r) + "\n" for r in rs))
    info = {"ui_vision": len(uiv), "ui_vision_pool": len(rows), "osworld_g": len(og)}
    print(json.dumps(info))
    return info


if __name__ == "__main__":
    main()

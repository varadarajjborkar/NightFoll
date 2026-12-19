#!/usr/bin/env python3
"""GroundCUA-train (likaixin/GroundCUA-train, MIT) -> grounding rows with functional and descriptive instructions.

The earlier groundcua converter used the element text itself as the instruction. This parquet release carries the
generated instruction types of GroundCUA (functional, icon, description, text, ...) for 51,055 screenshots (20 GB, 6 shards).
Per image the converter keeps at most --per-image rows, sampled with weights that favour tiny and small targets, functional and
icon instructions and look-alike neighbours. Drops: degenerate or whole-window boxes, ambiguous instruction text (same text on
different boxes), instructions that talk about the cursor, eval leaks (phash), near-duplicate screenshots.
"""
from __future__ import annotations

import argparse
import json
import random
import re
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gx_common import (Sink, WEIGHTS, LeakGuard, bad_box, bad_text, bucket, crowd_counts, download, drop_ambiguous, open_img,  # noqa: E402
                       pick, split_of)

TYPE_W = {"functional": 2.0, "direct_icon": 2.0, "direct_description": 1.5, "direct_miscellaneous": 1.0, "direct_text": 0.4,
          "direct_general_templates": 0.4, "functional_extra": 2.0, "spatial": 1.2, "remain_desc": 1.0, "remain_general": 0.7, "remain_simple": 0.7}
REPO = "likaixin/GroundCUA-train"
# instructions whose target is the mouse cursor itself (a moving thing, not a stable element)
CURSOR = re.compile(r"[`'\"]cursor[`'\"]|\bcursor (element|icon|is |located|shape|arrow|appears)|\b(mouse|text|blinking) cursor\b|\bcursor\b.{0,40}\b(located|positioned)\b", re.I)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True, help="folder with eval_hashes.jsonl")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--job", default="gxgroundcua")
    ap.add_argument("--scratch", type=Path, default=Path("/tmp/gx_scratch"))
    ap.add_argument("--shards", default="0-5")
    ap.add_argument("--target-rows", type=int, default=15000)
    ap.add_argument("--per-image", type=int, default=3)
    ap.add_argument("--test-batches", type=int, default=0, help="read only the first N batches of the first shard through range requests")
    ap.add_argument("--image-frac", type=float, default=0.0, help="share of images to look at (0 = derive from target)")
    a = ap.parse_args()
    lo, hi = [int(v) for v in a.shards.split("-")]
    shards = list(range(lo, hi + 1))
    import pyarrow.parquet as pq
    sink = Sink(a.out, a.job, "gx_groundcua", "MIT", LeakGuard(a.root))
    # about 51k images; each kept image yields about per-image rows
    frac = a.image_frac or min(1.0, a.target_rows / (51055 * a.per_image * 0.8))
    for s in shards:
        fn = f"train-{s:05d}-of-00006.parquet"
        if a.test_batches:
            from huggingface_hub import HfFileSystem
            p = None
            pf = pq.ParquetFile(HfFileSystem().open(f"datasets/{REPO}/{fn}", "rb"))
        else:
            p = download(REPO, fn, a.scratch)
            pf = pq.ParquetFile(p)
        for bi, batch in enumerate(pf.iter_batches(batch_size=4)):
            if a.test_batches and bi >= a.test_batches:
                break
            for r in batch.to_pylist():
                iid = r["image_id"]
                rng = random.Random(iid)
                if rng.random() > frac:
                    continue
                sink.drop["images_seen"] += 1
                im = open_img(r["image"])
                w, h = im.size
                cands = []
                pts = r["coords"] or [None] * len(r["instructions"])
                boxes, is_pt = [], []
                for b, pt in zip(r["bboxes"], pts):
                    if b and len(b) == 4:
                        boxes.append(b)
                        is_pt.append(False)
                    elif pt and len(pt) == 2:  # functional_extra and spatial rows carry only the click point: a 12 px box around it
                        boxes.append([pt[0] - 6, pt[1] - 6, pt[0] + 6, pt[1] + 6])
                        is_pt.append(True)
                    else:
                        boxes.append([0.0, 0.0, 0.0, 0.0])
                        is_pt.append(False)
                crowd = [0 if p else c for p, c in zip(is_pt, crowd_counts(boxes))]
                for ins, bx, ty, cr, ip in zip(r["instructions"], boxes, r["inst_type"], crowd, is_pt):
                    if ty not in TYPE_W:
                        sink.drop["type_" + ty] += 1
                        continue
                    if CURSOR.search(ins):
                        sink.drop["cursor_ref"] += 1
                        continue
                    why = bad_text(ins) or bad_box(bx, w, h)
                    if why:
                        sink.drop[why] += 1
                        continue
                    cands.append({"instruction": ins.strip(), "box": bx, "inst_type": ty.replace("direct_", ""), "crowd": cr, "text": "", "role": "", "point": ip})
                cands, amb = drop_ambiguous(cands)
                sink.drop["ambiguous_text"] += amb
                if not cands:
                    continue
                ph, why = sink.image_ok(im)
                if why:
                    sink.drop[why] += 1
                    continue
                wts = []
                for c in cands:
                    t = c["inst_type"]
                    tw = TYPE_W.get("direct_" + t, TYPE_W.get(t, 1.0))
                    wts.append((1.5 if c["point"] else WEIGHTS[bucket((c["box"][2] - c["box"][0]) * (c["box"][3] - c["box"][1]) / (w * h))]) * tw * (1 + min(c["crowd"], 5) / 5))
                chosen = pick(rng, cands, wts, a.per_image)
                rel, w2, h2, sc = sink.save_image(im, "gxgc:" + iid)
                for j, c in enumerate(chosen):
                    sink.add(rid=f"gx_groundcua:{iid[:16]}:{j}", rel=rel, w=w2, h=h2, scale=sc, c=c, platform="desktop", app=r.get("software") or "",
                             phash=ph, split=split_of("gxgc:" + (r.get("software") or iid)))
        if p:
            Path(p).unlink(missing_ok=True)
        else:
            break
        print(f"shard {s}: rows {sink.rows}", flush=True)
    card = sink.close({"per_image": a.per_image, "image_frac": frac})
    print(json.dumps(card)[:1500])


if __name__ == "__main__":
    main()

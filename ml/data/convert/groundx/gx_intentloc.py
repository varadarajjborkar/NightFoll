#!/usr/bin/env python3
"""IntentLoc-Grounding-Data (fansunqi, research use, 2026-12) -> grounding rows: English desktop screens only.

78,853 human-annotated (screenshot, instruction, box) triples, one per screenshot, professional desktop and mobile software,
Chinese and English. Kept here: language == en and a landscape screen (width >= 1.25 * height, which removes phone screens).
Instructions are intent-level ("Activate the amount input field...") or target descriptions. Boxes are normalized. 20 GB of
parquet shards; each shard is downloaded, filtered, deleted. Source licence is research-only with heterogeneous screenshot
provenance, so the output is experimental and must stay in private kernels and datasets.
"""
from __future__ import annotations

import argparse
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gx_common import Sink, LeakGuard, bad_box, bad_text, bucket, download, open_img, split_of  # noqa: E402

REPO = "fansunqi/IntentLoc-Grounding-Data"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--job", default="gxintentloc")
    ap.add_argument("--scratch", type=Path, default=Path("/tmp/gx_scratch"))
    ap.add_argument("--shards", default="0-43")
    ap.add_argument("--target-rows", type=int, default=15000)
    ap.add_argument("--test-batches", type=int, default=0)
    a = ap.parse_args()
    lo, hi = [int(v) for v in a.shards.split("-")]
    import pyarrow.parquet as pq
    sink = Sink(a.out, a.job, "gx_intentloc", "research-only (IntentLoc)", LeakGuard(a.root))
    per_shard = a.target_rows / (hi - lo + 1)
    for s in range(lo, hi + 1):
        fn = f"data/train-{s:05d}-of-00044.parquet"
        if a.test_batches:
            from huggingface_hub import HfFileSystem
            p = None
            pf = pq.ParquetFile(HfFileSystem().open(f"datasets/{REPO}/{fn}", "rb"))
        else:
            p = download(REPO, fn, a.scratch)
            pf = pq.ParquetFile(p)
        n0 = sink.rows
        for bi, batch in enumerate(pf.iter_batches(batch_size=8)):
            if a.test_batches and bi >= a.test_batches:
                break
            for r in batch.to_pylist():
                if sink.rows - n0 >= per_shard * 1.25:
                    break
                sink.drop["rows_seen"] += 1
                if r["language"] != "en":
                    sink.drop["not_english"] += 1
                    continue
                im = open_img(r["image"])
                w, h = im.size
                if w < 1.25 * h:
                    sink.drop["not_landscape"] += 1
                    continue
                b = r["bbox_normalized_xyxy"]
                box = [b[0] * w, b[1] * h, b[2] * w, b[3] * h]
                why = bad_text(r["instruction"]) or bad_box(box, w, h)
                if why:
                    sink.drop[why] += 1
                    continue
                # keep every tiny and small target, thin out the rest so the pool is not dominated by large boxes
                frac = (box[2] - box[0]) * (box[3] - box[1]) / (w * h)
                bk = bucket(frac)
                if bk in ("medium", "large") and random.Random(r["id"]).random() > (0.5 if bk == "medium" else 0.25):
                    sink.drop["thinned_" + bk] += 1
                    continue
                ph, why = sink.image_ok(im)
                if why:
                    sink.drop[why] += 1
                    continue
                rel, w2, h2, sc = sink.save_image(im, "gxil:" + r["id"])
                sink.add(rid=f"gx_intentloc:{r['id']}", rel=rel, w=w2, h=h2, scale=sc, c={"instruction": r["instruction"], "box": box, "inst_type": "intent"},
                         platform="desktop", app="", phash=ph, split=split_of("gxil:" + r["id"]))
        if p:
            Path(p).unlink(missing_ok=True)
        print(f"shard {s}: rows {sink.rows}", flush=True)
        if a.test_batches:
            break
    card = sink.close()
    print(json.dumps(card)[:1500])


if __name__ == "__main__":
    main()

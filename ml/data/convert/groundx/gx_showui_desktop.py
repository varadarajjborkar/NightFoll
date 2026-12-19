#!/usr/bin/env python3
"""ShowUI-desktop-8K (showlab, no licence tag, OmniACT screenshots re-captioned by GPT-4o) -> grounding rows.

134 high resolution desktop screenshots (1920x1080, 2880x1800, 3360x2100; macOS, Windows and Linux apps, platform read from the
app folder of image_url) with 1,874 annotated elements, each with four instructions: original (the OmniACT element name,
often an identifier such as `type_message`, dropped), appearance, spatial and situational. Only situational (functional) is kept:
the hand check found spatial captions wrong or ambiguous in about 40 percent of rows and appearance captions in about 28 percent.
Experimental (no licence). Few images, so rows per image are high; the card reports it.
"""
from __future__ import annotations

import argparse
import hashlib
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gx_common import Sink, WEIGHTS, LeakGuard, bad_box, bad_text, bucket, crowd_counts, download, drop_ambiguous, open_img, pick, split_of  # noqa: E402

REPO = "showlab/ShowUI-desktop"
TYPES = {"situational": 1.0}  # hand check of 48 rows: spatial about 40 percent and appearance about 28 percent wrong, situational about 15 percent


def platform_of(url: str) -> str:
    u = url.lower()
    if "windows" in u or "win_" in u:
        return "windows"
    if "linux" in u or "ubuntu" in u:
        return "linux"
    return "macos"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--job", default="gxshowui")
    ap.add_argument("--scratch", type=Path, default=Path("/tmp/gx_scratch"))
    ap.add_argument("--shards", default="0-33")
    ap.add_argument("--per-image", type=int, default=60)
    a = ap.parse_args()
    lo, hi = [int(v) for v in a.shards.split("-")]
    import pyarrow.parquet as pq
    sink = Sink(a.out, a.job, "gx_showui", "none stated (ShowUI-desktop, OmniACT screenshots); experimental", LeakGuard(a.root))
    by: dict[str, dict] = {}
    for s in range(lo, hi + 1):
        p = download(REPO, f"data/train-{s:05d}-of-00034.parquet", a.scratch)
        for batch in pq.ParquetFile(p).iter_batches(batch_size=8):
            for r in batch.to_pylist():
                e = by.setdefault(r["image_url"], {"image": r["image"], "rows": []})  # the same screenshot appears in several shards
                e["rows"].append({k: r[k] for k in ("instruction", "bbox", "type")})
        Path(p).unlink(missing_ok=True)
    for url, e in by.items():
        sink.drop["images_seen"] += 1
        im = open_img(e["image"])
        w, h = im.size
        plat = platform_of(url)
        app = url.split("/")[1] if url.count("/") >= 2 else ""
        boxes = {}
        for r in e["rows"]:
            bb = r["bbox"]
            boxes[tuple(round(v, 4) for v in bb)] = [bb[0] * w, bb[1] * h, bb[2] * w, bb[3] * h]
        klist = list(boxes)
        crowd = dict(zip(klist, crowd_counts([boxes[k] for k in klist])))
        cands = []
        for r in e["rows"]:
            if r["type"] not in TYPES:
                sink.drop["type_" + r["type"]] += 1
                continue
            k = tuple(round(v, 4) for v in r["bbox"])
            bx = boxes[k]
            why = bad_text(r["instruction"]) or bad_box(bx, w, h)
            if why:
                sink.drop[why] += 1
                continue
            cands.append({"instruction": r["instruction"].strip(), "box": bx, "inst_type": r["type"], "crowd": crowd[k], "text": "", "role": ""})
        cands, amb = drop_ambiguous(cands)
        sink.drop["ambiguous_text"] += amb
        if not cands:
            continue
        ph, why = sink.image_ok(im)
        if why:
            sink.drop[why] += 1
            continue
        rng = random.Random(url)
        wts = [WEIGHTS[bucket((c["box"][2] - c["box"][0]) * (c["box"][3] - c["box"][1]) / (w * h))] * TYPES[c["inst_type"]] * (1 + min(c["crowd"], 5) / 5) for c in cands]
        chosen = pick(rng, cands, wts, a.per_image)
        rel, w2, h2, sc = sink.save_image(im, "gxshowui:" + url)
        for j, c in enumerate(chosen):
            sink.add(rid=f"gx_showui:{hashlib.sha1(url.encode()).hexdigest()[:10]}:{j}", rel=rel, w=w2, h=h2, scale=sc, c=c, platform=plat, app=app, phash=ph, split=split_of("gxshowui:" + url))
    print(sink.close({"per_image": a.per_image}))


if __name__ == "__main__":
    main()

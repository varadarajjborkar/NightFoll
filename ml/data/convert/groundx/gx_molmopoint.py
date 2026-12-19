#!/usr/bin/env python3
"""MolmoPoint-GUISyn desktop (allenai, Apache-2.0 / ODC-BY, Claude-generated HTML screens) -> grounding rows.

16,232 synthetic desktop screenshots (macOS, Windows, Linux apps) with about 54 elements each: name, five functional intents,
exact centre and size in pixels from the DOM. Many targets are tiny (macOS traffic lights, menu bar items, toolbar icons).
Per image at most --per-image elements are kept, sampled with weights for tiny/small size and look-alike neighbours; the
instruction is one of the five intents chosen at random. Elements whose name appears on two boxes are dropped (ambiguous), as are
boxes cut by the screen edge or thinner than 3 px. The data was produced by a closed LLM (Claude Sonnet 4.6) and carries its
terms: it is experimental here, flagged in the card, and needs the user's approval for the open-models-only rule.
"""
from __future__ import annotations

import argparse
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gx_common import Sink, WEIGHTS, LeakGuard, bad_box, bad_text, bucket, crowd_counts, download, drop_ambiguous, open_img, pick, split_of  # noqa: E402

REPO = "allenai/MolmoPoint-GUISyn"


def platform_of(meta: str, desc: str) -> str:
    t = (meta + " " + desc).lower()
    if "macos" in t or "mac os" in t:
        return "macos"
    if "windows" in t:
        return "windows"
    if "linux" in t or "ubuntu" in t or "gnome" in t or "kde" in t:
        return "linux"
    return "desktop"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--job", default="gxmolmopoint")
    ap.add_argument("--scratch", type=Path, default=Path("/tmp/gx_scratch"))
    ap.add_argument("--shards", default="0-17")
    ap.add_argument("--target-rows", type=int, default=15000)
    ap.add_argument("--per-image", type=int, default=4)
    ap.add_argument("--test-batches", type=int, default=0)
    a = ap.parse_args()
    lo, hi = [int(v) for v in a.shards.split("-")]
    import pyarrow.parquet as pq
    sink = Sink(a.out, a.job, "gx_molmopoint", "Apache-2.0 (card also says ODC-BY); synthetic, Claude-generated", LeakGuard(a.root))
    frac = min(1.0, a.target_rows / (16232 * a.per_image * 0.9))
    for s in range(lo, hi + 1):
        fn = f"desktop/train-{s:05d}-of-00018.parquet"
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
                rng = random.Random(r["id"])
                if rng.random() > frac:
                    continue
                sink.drop["images_seen"] += 1
                im = open_img(r["image"])
                w, h = im.size
                try:
                    meta = json.loads(r["metadata"]) if r.get("metadata") else {}
                except ValueError:
                    meta = {}
                if isinstance(meta, str):
                    meta = {"description": meta}
                plat = platform_of(str(meta.get("context", "")), str(meta.get("description", "")))
                els = r["annotation"] or []
                names: dict[str, int] = {}
                for e in els:
                    names[(e["name"] or "").strip().lower()] = names.get((e["name"] or "").strip().lower(), 0) + 1
                boxes = [[e["x_center"] - e["width"] / 2, e["y_center"] - e["height"] / 2, e["x_center"] + e["width"] / 2, e["y_center"] + e["height"] / 2] for e in els]
                crowd = crowd_counts(boxes)
                cands = []
                for e, bx, cr in zip(els, boxes, crowd):
                    nm = (e["name"] or "").strip().lower()
                    if not nm or names[nm] > 1:
                        sink.drop["duplicate_name" if nm else "no_name"] += 1
                        continue
                    ints = [t for t in (e["intent"] or []) if not bad_text(t)]
                    if not ints:
                        sink.drop["no_intent"] += 1
                        continue
                    why = bad_box(bx, w, h)
                    if why:
                        sink.drop[why] += 1
                        continue
                    cands.append({"instruction": rng.choice(ints), "box": bx, "inst_type": "functional", "crowd": cr, "text": e["name"], "role": ""})
                cands, amb = drop_ambiguous(cands)
                sink.drop["ambiguous_text"] += amb
                if not cands:
                    continue
                ph, why = sink.image_ok(im)
                if why:
                    sink.drop[why] += 1
                    continue
                wts = [WEIGHTS[bucket((c["box"][2] - c["box"][0]) * (c["box"][3] - c["box"][1]) / (w * h))] * (1 + min(c["crowd"], 5) / 5) for c in cands]
                chosen = pick(rng, cands, wts, a.per_image)
                rel, w2, h2, sc = sink.save_image(im, "gxmp:" + r["id"])
                for j, c in enumerate(chosen):
                    sink.add(rid=f"gx_molmopoint:{r['id'][-14:]}:{j}", rel=rel, w=w2, h=h2, scale=sc, c=c, platform=plat, app="", phash=ph,
                             split=split_of("gxmp:" + r["id"]))
        if p:
            Path(p).unlink(missing_ok=True)
        print(f"shard {s}: rows {sink.rows}", flush=True)
        if a.test_batches:
            break
    card = sink.close({"per_image": a.per_image, "image_frac": frac, "note": "synthetic HTML screens generated by a closed LLM"})
    print(json.dumps(card)[:1500])


if __name__ == "__main__":
    main()

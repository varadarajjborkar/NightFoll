#!/usr/bin/env python3
"""Pack a converted dataset for upload: downscale + re-encode screenshots and rewrite the rows.

Input : a rows file (grounding, trajectory or screen-state JSONL from the converters) whose image paths
        are relative to --root. Output (in --out): <name>.jsonl, images/<ab>/<hash>.jpg, <name>.pack.json.
Long side is capped at --max-side (default 1536) and encoded as JPEG quality --quality (default 85).
Pixel coordinates are scaled with the image: grounding `bbox`, `width`, `height`; trajectory step
`width`/`height`, `screen_width`/`screen_height` and action arguments x, y, x1, y1, x2, y2. Fractions
(`bbox_norm`) and the *1000 copies are scale free and untouched. Rows with an unreadable image are dropped
and counted. `--shard i/n` keeps the rows whose id hashes to shard i of n (to fit the ~20 GB kernel output).

  python3 -I pack.py --root R --rows R/processed/grounding/groundcua.jsonl --name groundcua --out OUT [--shard 0/2]
"""
from __future__ import annotations

import argparse
import hashlib
import json
from collections import Counter
from multiprocessing import Pool
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import drop_cache, ram_guard  # noqa: E402

PIX = ("x", "y", "x1", "y1", "x2", "y2")
_CFG: dict = {}


def row_images(row: dict) -> list[str]:
    out = []
    if isinstance(row.get("image"), str):
        out.append(row["image"])
    out += [s["screenshot"] for s in row.get("steps", []) if isinstance(s.get("screenshot"), str)]
    out += [p for p in row.get("images", []) if isinstance(p, str)]
    return out


def in_shard(row_id: str, shard: tuple[int, int]) -> bool:
    i, n = shard
    return n <= 1 or int(hashlib.sha1(row_id.encode()).hexdigest()[:8], 16) % n == i


def dest_of(rel: str) -> str:
    h = hashlib.sha1(rel.encode()).hexdigest()
    return f"images/{h[:2]}/{h[2:18]}.jpg"


def init(root, out, side, q) -> None:
    _CFG.update(root=root, out=out, side=side, q=q)


def work(rel: str):
    from PIL import Image, ImageFile
    ImageFile.LOAD_TRUNCATED_IMAGES = True
    root, out, side, q = _CFG["root"], _CFG["out"], _CFG["side"], _CFG["q"]
    src, dst_rel = root / rel, dest_of(rel)
    dst = out / dst_rel
    try:
        with Image.open(src) as im:
            w0, h0 = im.size
            s = min(1.0, side / max(w0, h0))
            w1, h1 = (w0, h0) if s == 1.0 else (max(1, round(w0 * s)), max(1, round(h0 * s)))
            if not dst.exists():
                im = im.convert("RGB")
                if s != 1.0:
                    im = im.resize((w1, h1), Image.LANCZOS)
                dst.parent.mkdir(parents=True, exist_ok=True)
                im.save(dst, "JPEG", quality=q)
        drop_cache(src)
        return rel, (dst_rel, w0, h0, w1, h1)
    except Exception:  # noqa: BLE001
        return rel, None


def scale_actions(actions: list[dict], k: float) -> None:
    for a in actions:
        args = a.get("arguments", {})
        for key in PIX:
            if isinstance(args.get(key), (int, float)):
                args[key] = round(args[key] * k)


def rewrite(row: dict, info: dict) -> dict | None:
    if "image" in row and isinstance(row["image"], str):
        r = info.get(row["image"])
        if r is None:
            return None
        rel, w0, h0, w1, h1 = r
        k = w1 / w0
        row["image"], row["width"], row["height"] = rel, w1, h1
        if "bbox" in row:
            row["bbox"] = [round(v * k, 1) for v in row["bbox"]]
        if "screen_per_pixel" in row:  # new-action rows: screen = origin + pixel * screen_per_pixel must keep holding on the resized image
            row["screen_per_pixel"] = round(row["screen_per_pixel"] / k, 6)
    if "steps" in row:
        k_all = None
        for s in row["steps"]:
            r = info.get(s.get("screenshot"))
            if r is None:
                return None
            rel, w0, h0, w1, h1 = r
            k = w1 / w0
            k_all = k
            s["screenshot"], s["width"], s["height"] = rel, w1, h1
            if k != 1.0:
                scale_actions(s.get("actions", []), k)
                if isinstance(s.get("action"), dict):
                    s["action"] = s["actions"][0] if s.get("actions") else s["action"]
        if k_all is not None and "screen_width" in row:
            row["screen_width"], row["screen_height"] = row["steps"][0]["width"], row["steps"][0]["height"]
    if isinstance(row.get("images"), list):
        new = []
        for p in row["images"]:
            r = info.get(p)
            if r is None:
                return None
            new.append(r[0])
        row["images"] = new
    return row


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--rows", type=Path, required=True)
    ap.add_argument("--name", required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--max-side", type=int, default=1536)
    ap.add_argument("--quality", type=int, default=85)
    ap.add_argument("--shard", default="0/1")
    ap.add_argument("--procs", type=int, default=4)
    a = ap.parse_args()
    si, sn = (int(v) for v in a.shard.split("/"))
    a.out.mkdir(parents=True, exist_ok=True)
    _CFG.update(root=a.root, out=a.out, side=a.max_side, q=a.quality)
    rows = [json.loads(l) for l in open(a.rows) if l.strip()]
    rows = [r for r in rows if in_shard(r["id"], (si, sn))]
    uniq = sorted({p for r in rows for p in row_images(r)})
    print(f"{a.name}: {len(rows)} rows, {len(uniq)} images, shard {a.shard}", flush=True)
    info: dict = {}
    with Pool(a.procs, initializer=init, initargs=(a.root, a.out, a.max_side, a.quality)) as pool:
        for i, (rel, res) in enumerate(pool.imap_unordered(work, uniq, chunksize=16), 1):
            info[rel] = res
            if i % 5000 == 0:
                print(f"{i}/{len(uniq)} images", flush=True)
                ram_guard()
    kept, dropped = 0, Counter()
    with open(a.out / f"{a.name}.jsonl", "w") as f:
        for r in rows:
            r2 = rewrite(r, info)
            if r2 is None:
                dropped["image_unreadable"] += 1
                continue
            f.write(json.dumps(r2, ensure_ascii=False) + "\n")
            kept += 1
    nbytes = sum(p.stat().st_size for p in (a.out / "images").rglob("*.jpg")) if (a.out / "images").exists() else 0
    meta = {"name": a.name, "shard": a.shard, "rows": kept, "dropped": dict(dropped), "images": sum(1 for v in info.values() if v), "image_bytes": nbytes,
            "max_side": a.max_side, "quality": a.quality}
    json.dump(meta, open(a.out / f"{a.name}.pack.json", "w"), indent=1)
    print(json.dumps(meta))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Screen2AX-Task (macOS) -> unified grounding JSONL. Images are decoded from parquet to PNG on disk.

Input : <root>/raw/screen2ax_task/data/*.parquet (image, x1,y1,x2,y2 pixels, image_width/height, command, visual_description)
Output: <root>/processed/grounding/screen2ax_task.jsonl, images in <root>/x/screen2ax_task/images
Screen2AX-Tree and -Element hold AX hierarchies and detector labels; they are not instruction-grounded,
so they are left to the AX-tree experiments and not converted here.
"""
from __future__ import annotations

import argparse
import hashlib
import io
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, JsonlWriter, LeakGuard, grounding_row, phash_hex, write_card  # noqa: E402

LICENSE = "Apache-2.0"


def main() -> None:
    import pyarrow.parquet as pq
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--allow-no-eval-hashes", action="store_true")
    a = ap.parse_args()
    root = a.root.expanduser()
    guard = LeakGuard(root, allow_missing=a.allow_no_eval_hashes)
    imgdir = root / "x/screen2ax_task/images"
    imgdir.mkdir(parents=True, exist_ok=True)
    out = JsonlWriter(root / "processed/grounding/screen2ax_task.jsonl")
    drop: Counter = Counter()
    seen = 0
    for f in sorted((root / "raw/screen2ax_task/data").glob("*.parquet")):
        for batch in pq.ParquetFile(f).iter_batches(batch_size=64):
            for r in batch.to_pylist():
                if a.limit and seen >= a.limit:
                    break
                seen += 1
                raw = r["image"]["bytes"]
                digest = hashlib.sha256(raw).hexdigest()[:20]
                im = Image.open(io.BytesIO(raw)).convert("RGB")
                ph = phash_hex(im)
                leak = guard.leaks(ph)
                if leak:
                    drop[f"leak_{leak}"] += 1
                    continue
                path = imgdir / f"{digest}.png"
                if not path.exists():
                    im.save(path)
                w, h = im.size
                row = grounding_row(
                    id=f"screen2ax_task:{digest}:{seen}", image=f"x/screen2ax_task/images/{digest}.png", width=w, height=h,
                    instruction=r["command"], bbox_px=[float(r["x1"]), float(r["y1"]), float(r["x2"]), float(r["y2"])],
                    platform="macos", app="", source="screen2ax_task", license=LICENSE,
                    split="val" if int(digest[:8], 16) % 100 < 3 else "train", text=r.get("visual_description") or "", phash=ph)
                if row is None:
                    drop["bad_row"] += 1
                    continue
                out.write(row)
    out.close()
    write_card(root / "processed/grounding/screen2ax_task.card.json", "Screen2AX-Task grounding", out.stats,
               {"rows": out.n, "dropped": dict(drop), "license": LICENSE, "leak_checked_images": guard.checked})
    print(f"screen2ax_task: {out.n} rows, dropped {dict(drop)}")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Hand-check sheets: sample rows of a grounding-v2 rows file and render the target box on a crop of its screenshot.

  python3 -I gx_overlay.py --rows R.jsonl --image-root DIR --out SHEETDIR [--n 48] [--seed 1] [--by inst_type]
Each cell shows a 480x320 crop around the box (box in red, whole-screen thumbnail corner not drawn) and the instruction below it,
12 cells per sheet (4 x 3), numbered so a reviewer can list the bad ones. The sample file (ids in order) is written next to the sheets.
"""
from __future__ import annotations

import argparse
import json
import random
import textwrap
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

CW, CH, CAP = 480, 320, 70


def cell(row: dict, root: Path, k: int) -> Image.Image:
    im = Image.open(root / row["image"]).convert("RGB")
    x0, y0, x1, y1 = row["bbox"]
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    left = int(min(max(cx - CW / 2, 0), max(im.width - CW, 0)))
    top = int(min(max(cy - CH / 2, 0), max(im.height - CH, 0)))
    crop = im.crop((left, top, left + CW, top + CH))
    c = Image.new("RGB", (CW, CH + CAP), "white")
    c.paste(crop, (0, 0))
    d = ImageDraw.Draw(c)
    d.rectangle((x0 - left - 1, y0 - top - 1, x1 - left + 1, y1 - top + 1), outline=(255, 0, 0), width=2)
    d.rectangle((0, 0, 40, 20), fill=(255, 255, 0))
    d.text((4, 4), f"#{k}", fill=(0, 0, 0))
    f = ImageFont.load_default()
    cap = f"[{row.get('inst_type','')}|{row.get('size_bucket','')}] " + row["instruction"]
    d.multiline_text((4, CH + 4), "\n".join(textwrap.wrap(cap, 74)[:4]), fill=(0, 0, 0), font=f)
    return c


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", type=Path, required=True)
    ap.add_argument("--image-root", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--n", type=int, default=48)
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    rows = [json.loads(l) for l in open(a.rows)]
    rng = random.Random(a.seed)
    sample = rng.sample(rows, min(a.n, len(rows)))
    a.out.mkdir(parents=True, exist_ok=True)
    with open(a.out / "sample_ids.txt", "w") as f:
        for i, r in enumerate(sample):
            f.write(f"{i}\t{r['id']}\t{r.get('inst_type','')}\t{r.get('size_bucket','')}\t{r['instruction'][:100]}\n")
    for s in range(0, len(sample), 12):
        sheet = Image.new("RGB", (4 * CW, 3 * (CH + CAP)), "white")
        for j, r in enumerate(sample[s:s + 12]):
            sheet.paste(cell(r, a.image_root, s + j), ((j % 4) * CW, (j // 4) * (CH + CAP)))
        sheet.save(a.out / f"sheet_{s // 12}.png")
    print(f"{len(sample)} cells, {(len(sample) + 11) // 12} sheets in {a.out}")


if __name__ == "__main__":
    main()

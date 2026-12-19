#!/usr/bin/env python3
"""Render misses for the label audit: ground-truth box (green), first pass (red cross), zoom pass (blue cross), caption on top.

  render_miss.py --rows test500.jsonl --images test/ --passes passes_test.jsonl --out outdir --n 60 --seed 1
Writes outdir/NN.png and outdir/index.json (NN -> row id) so a reviewer can fill in a verdict per file.
"""
import argparse, json, random
from pathlib import Path
from PIL import Image, ImageDraw


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", required=True); ap.add_argument("--images", required=True); ap.add_argument("--passes", required=True)
    ap.add_argument("--out", required=True); ap.add_argument("--n", type=int, default=60); ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--maxw", type=int, default=1100)
    a = ap.parse_args()
    rows = {}
    for l in open(a.rows):
        r = json.loads(l); rows[r["id"]] = r
    P = {}
    for l in open(a.passes):
        p = json.loads(l); P.setdefault(p["id"], {})[p["pass"]] = p
    miss = []
    for i, r in rows.items():
        p1 = P.get(i, {}).get("p1")
        if p1 and p1.get("pt"):
            x, y = p1["pt"]; b = r["bbox"]
            if not (b[0] <= x <= b[2] and b[1] <= y <= b[3]):
                miss.append(i)
    random.Random(a.seed).shuffle(miss)
    out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
    index = {}
    for n, i in enumerate(miss[: a.n], 1):
        r = rows[i]; img = Image.open(Path(a.images) / r["image"]).convert("RGB")
        s = min(1.0, a.maxw / img.width); im = img.resize((round(img.width * s), round(img.height * s)))
        d = ImageDraw.Draw(im)
        b = [v * s for v in r["bbox"]]
        d.rectangle(b, outline=(0, 200, 0), width=3)
        for k, col in (("p1", (255, 0, 0)), ("z2", (0, 90, 255))):
            pt = P[i].get(k, {}).get("pt")
            if pt:
                x, y = pt[0] * s, pt[1] * s
                d.line([x - 10, y, x + 10, y], fill=col, width=3); d.line([x, y - 10, x, y + 10], fill=col, width=3)
        cap = Image.new("RGB", (im.width, 46), (255, 255, 255)); cd = ImageDraw.Draw(cap)
        cd.text((4, 2), f"#{n:02d} instruction: {r['instruction']}", fill=(0, 0, 0))
        cd.text((4, 16), f"label text: {r.get('text')}  role: {r.get('role')}  app: {r.get('app')}", fill=(0, 0, 0))
        cd.text((4, 30), "green = label box, red = pass 1, blue = zoom 1/2", fill=(80, 80, 80))
        full = Image.new("RGB", (im.width, im.height + 46)); full.paste(cap, (0, 0)); full.paste(im, (0, 46))
        full.save(out / f"{n:02d}.png"); index[f"{n:02d}"] = i
    json.dump(index, open(out / "index.json", "w"), indent=1)
    print(len(miss), "misses,", len(index), "rendered")


main()

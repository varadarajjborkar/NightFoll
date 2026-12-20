"""Make tiny synthetic data to prove the pipeline end to end (no licensing questions, no downloads).

    python scripts/make_smoke_data.py --out ~/nightfoll-data/datasets/smoke --n-ground 400 --n-plan 600

Ground: fake app windows (title bar, sidebar, labelled buttons) with the target button box known by construction.
Plan: the deterministic NightFoll command generator.
"""

import argparse
import json
import os
import random
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from PIL import Image, ImageDraw  # noqa: E402

from nf_train import nf_commands  # noqa: E402
from nf_train.common import write_jsonl  # noqa: E402

LABELS = ["Save", "Cancel", "Open", "Close", "Share", "Delete", "Search", "Settings", "Next", "Back", "Send", "Print", "Export", "Import", "Help", "Undo", "Redo", "Copy"]
COLORS = [(60, 120, 220), (220, 90, 60), (70, 170, 110), (150, 110, 200), (230, 170, 40), (90, 90, 100)]


def make_image(rng: random.Random, path: str, i: int) -> dict:
    w, h = rng.choice([(1280, 720), (1440, 810), (1024, 768), (1600, 900)])
    bg = rng.choice([(245, 245, 247), (30, 30, 34), (255, 255, 255)])
    img = Image.new("RGB", (w, h), bg)
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, w, 36], fill=(200, 200, 205) if bg[0] > 100 else (60, 60, 66))
    for k in range(3):
        d.ellipse([12 + 22 * k, 11, 26 + 22 * k, 25], fill=[(255, 95, 86), (255, 189, 46), (39, 201, 63)][k])
    d.rectangle([0, 36, 180, h], fill=(225, 225, 230) if bg[0] > 100 else (45, 45, 50))
    labels = rng.sample(LABELS, 6)
    boxes = []
    for k, lab in enumerate(labels):
        bw, bh = rng.randint(90, 170), rng.randint(32, 52)
        for _ in range(50):
            x0, y0 = rng.randint(200, w - bw - 20), rng.randint(60, h - bh - 20)
            if all(x0 + bw + 10 < b[0] or b[2] + 10 < x0 or y0 + bh + 10 < b[1] or b[3] + 10 < y0 for b in boxes):
                break
        boxes.append([x0, y0, x0 + bw, y0 + bh])
        d.rounded_rectangle(boxes[-1], radius=8, fill=COLORS[k % len(COLORS)])
        d.text((x0 + 12, y0 + bh // 2 - 5), lab, fill=(255, 255, 255))
    t = rng.randrange(6)
    return {"id": f"smoke-{i}", "image": path, "width": w, "height": h, "instruction": f"the {labels[t]} button", "bbox": boxes[t],
            "platform": rng.choice(["macos", "windows"]), "app": f"fake{i % 25}", "source": "synthetic-smoke"}, img


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--n-ground", type=int, default=400)
    ap.add_argument("--n-plan", type=int, default=600)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    out = os.path.expanduser(a.out)
    os.makedirs(os.path.join(out, "img"), exist_ok=True)
    rng = random.Random(a.seed)
    rows = []
    for i in range(a.n_ground):
        rel = f"img/{i}.jpg"
        row, img = make_image(rng, rel, i)
        img.save(os.path.join(out, rel), quality=88)
        rows.append(row)
    write_jsonl(os.path.join(out, "ground.jsonl"), rows)
    ex = nf_commands.generate(a.n_plan, a.seed)
    write_jsonl(os.path.join(out, "nightfoll.jsonl"), [nf_commands.to_row(e, i) for i, e in enumerate(ex)])
    print(json.dumps({"ground": len(rows), "plan": len(ex), "out": out}))


if __name__ == "__main__":
    main()

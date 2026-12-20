"""Unified grounding JSONL for ScreenSpot-v2 and ScreenSpot-Pro from the raw downloads (eval only, never trained on).

    python scripts/make_screenspot_eval.py --v2-ann RAW/screenspot_v2 --v2-img IMG_DIR --pro RAW/screenspot_pro --out OUT_DIR --box-root /workspace/eval

Writes OUT_DIR/ss_v2.jsonl and ss_pro.jsonl. Image paths point under --box-root/{ss_v2,ss_pro} (copy the image folders there). Boxes are pixel boxes of the
original image (width, height recorded), so eval_ground scales them like any other row.
"""

from __future__ import annotations

import argparse
import json
import os

from PIL import Image


def size(path: str, cache: dict) -> tuple[int, int]:
    if path not in cache:
        with Image.open(path) as im:
            cache[path] = im.size
    return cache[path]


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--v2-ann", required=True)
    ap.add_argument("--v2-img", required=True)
    ap.add_argument("--pro", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--box-root", default="/workspace/eval")
    a = ap.parse_args(argv)
    os.makedirs(a.out, exist_ok=True)
    cache: dict = {}
    n2 = 0
    with open(os.path.join(a.out, "ss_v2.jsonl"), "w") as f:
        for part in ("desktop", "mobile", "web"):
            for i, r in enumerate(json.load(open(f"{a.v2_ann}/screenspot_{part}_v2.json"))):
                w, h = size(f"{a.v2_img}/{r['img_filename']}", cache)
                x, y, bw, bh = r["bbox"]
                f.write(json.dumps({"id": f"ssv2:{part}:{i}", "image": f"{a.box_root}/ss_v2/{r['img_filename']}", "width": w, "height": h, "instruction": r["instruction"],
                                    "bbox": [x, y, x + bw, y + bh], "platform": r.get("data_source", part), "app": r.get("data_type", ""), "source": f"screenspot_v2_{part}", "split": "test"}) + "\n")
                n2 += 1
    npro = 0
    with open(os.path.join(a.out, "ss_pro.jsonl"), "w") as f:
        for fn in sorted(os.listdir(f"{a.pro}/annotations")):
            for r in json.load(open(f"{a.pro}/annotations/{fn}")):
                w, h = r.get("img_size") or size(f"{a.pro}/images/{r['img_filename']}", cache)
                f.write(json.dumps({"id": f"sspro:{r['id']}", "image": f"{a.box_root}/ss_pro/{r['img_filename']}", "width": w, "height": h, "instruction": r["instruction"],
                                    "bbox": r["bbox"], "platform": r.get("platform", ""), "app": r.get("application", ""), "source": "screenspot_pro", "split": "test"}) + "\n")
                npro += 1
    print(json.dumps({"ss_v2": n2, "ss_pro": npro}))
    return {"ss_v2": n2, "ss_pro": npro}


if __name__ == "__main__":
    main()

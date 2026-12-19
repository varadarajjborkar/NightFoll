#!/usr/bin/env python3
"""GUI-Drag (osunlp/GUI-Drag-dataset, Apache-2.0 on the Hub; the GitHub repo states no licence) -> ui_drag rows for text selection.

data.json holds multi-turn conversations over one screenshot; a drag is a `left_click` at the start followed by
`left_click_drag` to the end (pixel coordinates of the screen size named in the system prompt). Images are read from images.zip
(8.9 GB) by HTTP range requests, only for the chosen records. Drag end points are the middle of the left edge of the first word and the
middle of the right edge of the last word (paper), so tight text-selection geometry is kept. The instruction is the human turn text.
Splits are by source image folder and screenshot id, never by example. platform "unknown" (web pages and paper-style documents).
"""
from __future__ import annotations

import argparse
import io
import json
import random
import re
import zipfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402
from common import DEFAULT_ROOT  # noqa: E402

REPO = "osunlp/GUI-Drag-dataset"
CALL = re.compile(r"<tool_call>\s*(\{.*?\})\s*</tool_call>", re.S)


def drags(conv: list[dict]) -> list[tuple[str, tuple[float, float], tuple[float, float]]]:
    """[(instruction, start, end)] from the human/gpt turns of one record."""
    out, instr = [], ""
    for turn in conv:
        if turn["from"] == "human":
            instr = turn["value"].replace("<image>", "").strip()
        elif turn["from"] == "gpt":
            start = None
            for m in CALL.finditer(turn["value"]):
                try:
                    c = json.loads(m.group(1))["arguments"]
                except (ValueError, KeyError):
                    continue
                act, co = c.get("action"), c.get("coordinate")
                if act == "left_click" and co and len(co) == 2:
                    start = (float(co[0]), float(co[1]))
                elif act == "left_click_drag" and co and len(co) == 2 and start:
                    out.append((instr, start, (float(co[0]), float(co[1]))))
                    start = None
    return out


def main() -> None:
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--max-images", type=int, default=12000)
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    root = a.root.expanduser()
    rnd = random.Random(a.seed)
    raw = root / "raw/guidrag"
    raw.mkdir(parents=True, exist_ok=True)
    jp = raw / "data.json"
    if not jp.exists():
        jp.write_bytes(H.get_bytes(H.resolve(REPO, "data.json")))
    recs = json.load(open(jp))
    print("records", len(recs), flush=True)
    sysre = re.compile(r"resolution is (\d+)x(\d+)")
    by_img: dict[str, list] = {}
    for r in recs:
        if not r.get("images"):
            continue
        by_img.setdefault(r["images"][0], []).append(r)
    names = sorted(by_img)
    rnd.shuffle(names)
    names = names[:a.max_images]
    zurl = H.resolve(REPO, "images.zip")
    zf = zipfile.ZipFile(H.HttpFile(zurl))
    index = {i.filename.lstrip("./"): i for i in zf.infolist()}
    w = NaWriter(root / "processed/newaction/guidrag_na.jsonl")
    drop: Counter = Counter()
    xdir = root / "x/guidrag"

    def load(name):
        key = name.lstrip("./")
        info = index.get(key)
        if info is None:
            return name, None
        for attempt in range(3):
            try:
                z = zipfile.ZipFile(H.HttpFile(zurl))
                return name, z.read(info)
            except Exception as e:  # network or zip error on one image must not end the job
                print("load failed", name, attempt, type(e).__name__, flush=True)
        return name, b""

    with ThreadPoolExecutor(8) as ex:
        for name, data in ex.map(load, names):
            if data is None:
                drop["image_not_in_zip"] += 1
                continue
            if not data:
                drop["image_fetch_failed"] += 1
                continue
            try:
                img = Image.open(io.BytesIO(data)).convert("RGB")
            except Exception:
                drop["image_unreadable"] += 1
                continue
            p = xdir / (Path(name).parent.name + "_" + Path(name).stem + ".jpg")
            p.parent.mkdir(parents=True, exist_ok=True)
            img.save(p, "JPEG", quality=90)
            W, Hh = img.size
            folder = name.lstrip("./").split("/")[0]
            for r in by_img[name]:
                m = sysre.search(r["conversations"][0]["value"])
                kx = ky = 1.0
                if m and (int(m.group(1)), int(m.group(2))) != (W, Hh):
                    kx, ky = W / int(m.group(1)), Hh / int(m.group(2))
                    drop["scaled_to_image_size"] += 1
                for j, (instr, s, e) in enumerate(drags(r["conversations"])):
                    sx, sy, ex_, ey = s[0] * kx, s[1] * ky, e[0] * kx, e[1] * ky
                    if not (0 <= sx <= W and 0 <= ex_ <= W and 0 <= sy <= Hh and 0 <= ey <= Hh):
                        drop["outside_image"] += 1
                        continue
                    if (sx - ex_) ** 2 + (sy - ey) ** 2 < 16:
                        drop["too_short"] += 1
                        continue
                    w.write({"id": f"guidrag:{Path(name).stem}:{j}:{abs(hash(instr)) % 10**6}", "source": "guidrag", "license": "Apache-2.0",
                             "license_note": "Hub card Apache-2.0, GitHub repo states none", "experimental": False, "platform": "unknown", "app": "",
                             "domain": folder, "task": "", "instruction": instr, "image": str(p.relative_to(root)), "image_job": "nadrag",
                             "width": W, "height": Hh, "origin_x": 0, "origin_y": 0, "screen_per_pixel": 1.0, "coord_space": "image",
                             "tool": "ui_drag", "args": {"from_x": round(sx, 1), "from_y": round(sy, 1), "to_x": round(ex_, 1), "to_y": round(ey, 1)},
                             "tags": ["text_select"], "flags": ["no_path", "no_duration", "word_edge_endpoints"],
                             "split": split_of("guidrag:" + Path(name).stem, 0.03), "traj": Path(name).stem, "step": j, "extra": {}})
    w.close()
    card = {"title": "GUI-Drag new-action rows (subset)", "license": "Apache-2.0 (Hub card)", **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/guidrag_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("domain", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

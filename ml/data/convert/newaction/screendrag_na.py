#!/usr/bin/env python3
"""ScreenDrag test split (h-siyuan/ScreenDrag, licence UNSTATED, ungated) -> ui_drag rows with a recorded press-to-release path.

Used only to calibrate path shape: rows are experimental=true and must never be mixed into a training set without the licence being clarified.
Per episode (test/raw/<category>/episode_NNNNN/trajectory.json) every frame carries an action `[btn, x, y]` and the screenshot at that step; btn 1.0
is the pressed state, 0.0 the release. One row per episode: start = first pressed point, end = release point, path = the points in between
(thinned to at most 200), image = frame_000 (the screenshot before the drag starts). Coordinates are in image pixels. The dataset states fps 1 and
no real timestamps, and several categories (captcha) move in equal steps, so no duration is set and linear paths are flagged `path_linear`.
Split by episode (10 percent val). 505 episodes in 5 categories.
"""
from __future__ import annotations

import argparse
import io
import json
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402

REPO = "h-siyuan/ScreenDrag"


def episodes() -> list[tuple[str, str]]:
    out = []
    for cat in ("captcha", "desktop", "handwriting", "powerpoint", "premiere"):
        for e in H.api(f"datasets/{REPO}/tree/main/test/raw/{cat}?limit=1000"):
            if e["type"] == "directory":
                out.append((cat, e["path"].rsplit("/", 1)[1]))
    return out


def main() -> None:
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    a = ap.parse_args()
    root = a.root
    w = NaWriter(root / "processed/newaction/screendrag_na.jsonl")
    drop: Counter = Counter()
    eps = episodes()
    print("episodes", len(eps), flush=True)

    def load(ce):
        cat, ep = ce
        base = f"test/raw/{cat}/{ep}"
        try:
            tr = json.loads(H.get_bytes(H.resolve(REPO, f"{base}/trajectory.json")))
            png = H.get_bytes(H.resolve(REPO, f"{base}/{tr['frames'][0]['image']}"))
            return ce, tr, png
        except Exception as e:  # one bad episode must not end the job
            print("load failed", ce, type(e).__name__, flush=True)
            return ce, None, None

    xdir = root / "x/screendrag"
    with ThreadPoolExecutor(8) as ex:
        for (cat, ep), tr, png in ex.map(load, eps):
            if tr is None:
                drop["episode_fetch_failed"] += 1
                continue
            pts = []
            for f in tr["frames"]:
                btn, x, y = json.loads(f["action"])
                pts.append((btn, x, y))
            held = [p for p in pts if p[0] >= 0.5]
            if len(held) < 2:
                drop["too_few_pressed_points"] += 1
                continue
            im = Image.open(io.BytesIO(png)).convert("RGB")
            end = pts[-1] if pts[-1][0] < 0.5 else held[-1]
            xy = [(p[1], p[2]) for p in held]
            xy.append((end[1], end[2]))
            if not all(0 <= x <= im.size[0] and 0 <= y <= im.size[1] for x, y in xy):
                drop["outside_image"] += 1
                continue
            s, e = xy[0], xy[-1]
            mid = xy[1:-1]
            if len(mid) > 200:
                step = len(mid) / 200
                mid = [mid[int(i * step)] for i in range(200)]
            if ((e[0] - s[0]) ** 2 + (e[1] - s[1]) ** 2) ** 0.5 < 20:
                drop["drag_under_20px"] += 1
                continue
            dx, dy = e[0] - s[0], e[1] - s[1]
            n = dx * dx + dy * dy
            dev = max((abs((x - s[0]) * dy - (y - s[1]) * dx) / n ** 0.5 for x, y in xy), default=0.0)
            flags = ["no_duration", "path_from_dataset", "licence_unstated"] + (["path_linear"] if dev < 1.5 else [])
            p = xdir / f"{cat}_{ep}.jpg"
            p.parent.mkdir(parents=True, exist_ok=True)
            im.save(p, "JPEG", quality=90)
            w.write({"id": f"screendrag:{cat}:{ep}", "source": "screendrag", "license": "unstated", "license_note": "h-siyuan/ScreenDrag has no licence field",
                     "experimental": True, "platform": "unknown", "app": "", "domain": cat, "task": "", "instruction": tr.get("instruction", ""),
                     "image": str(p.relative_to(root)), "image_job": "nascreendrag", "width": im.size[0], "height": im.size[1], "origin_x": 0, "origin_y": 0,
                     "screen_per_pixel": 1.0, "coord_space": "image", "tool": "ui_drag",
                     "args": {"from_x": round(s[0], 1), "from_y": round(s[1], 1), "to_x": round(e[0], 1), "to_y": round(e[1], 1),
                              "path": [{"x": round(x, 1), "y": round(y, 1)} for x, y in mid]},
                     "tags": ["screendrag_test_split"], "flags": flags, "split": split_of("screendrag:" + cat + ep, 0.1),
                     "traj": f"{cat}/{ep}", "step": 0, "extra": {"frames": len(tr["frames"])}})
    w.close()
    card = {"title": "ScreenDrag test split path rows (experimental, licence unstated)", "license": "unstated", **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/screendrag_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("domain", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

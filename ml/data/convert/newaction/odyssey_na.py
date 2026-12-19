#!/usr/bin/env python3
"""GUI-Odyssey (OpenGVLab/GUI-Odyssey, CC BY 4.0, ungated), a SMALL mobile mix: LONG_PRESS -> ui_click with hold_ms, SCROLL swipes -> ui_drag with the recorded path.

Mobile gestures are kept only as a minority sample with platform "android" and the tag `mobile_swipe` / `mobile_long_press` so a trainer can down-weight or drop
them (mobile swipes confuse desktop drag semantics, see the report). all_anno.json lists episodes whose `steps` is a stringified list; points are 0 to 1000 normalised.
LONG_PRESS has no duration in the source: hold_ms is imputed at 800 ms (flag hold_imputed), so its value carries no information, only the intent. SCROLL has the
full gesture `ps` (about 40 points): start, end and path are kept, no duration (flag no_duration). All LONG_PRESS rows are kept, SCROLL is sampled (--max-scroll).
Screenshots are fetched file by file (screenshots/data_<k>/<name>.png, directory looked up once). Split by episode.
"""
from __future__ import annotations

import argparse
import ast
import io
import json
import random
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402

REPO = "OpenGVLab/GUI-Odyssey"
HOLD_MS = 800


def dir_index() -> dict[str, str]:
    idx: dict[str, str] = {}
    for k in range(100):
        for e in H.api_paged(f"datasets/{REPO}/tree/main/screenshots/data_{k}?limit=1000"):
            if e["type"] == "file":
                idx[e["path"].rsplit("/", 1)[1]] = e["path"]
    return idx


def main() -> None:
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--max-scroll", type=int, default=1500)
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    root = a.root
    rnd = random.Random(a.seed)
    w = NaWriter(root / "processed/newaction/odyssey_na.jsonl")
    drop: Counter = Counter()
    eps = json.loads(H.get_bytes(H.resolve(REPO, "all_anno.json")))
    longp, scroll = [], []
    for ep in eps:
        for s in ast.literal_eval(ep["steps"]):
            if s["action"] == "LONG_PRESS":
                longp.append((ep, s))
            elif s["action"] == "SCROLL":
                scroll.append((ep, s))
    rnd.shuffle(scroll)
    scroll = scroll[:a.max_scroll]
    print("long press", len(longp), "scroll sample", len(scroll), flush=True)
    idx = dir_index()
    print("indexed screenshots", len(idx), flush=True)
    items = longp + scroll

    def load(it):
        ep, s = it
        path = idx.get(s["screenshot"])
        if not path:
            return it, None
        try:
            return it, H.get_bytes(H.resolve(REPO, path))
        except Exception as e:
            print("load failed", s["screenshot"], type(e).__name__, flush=True)
            return it, None

    xdir = root / "x/odyssey"
    with ThreadPoolExecutor(8) as ex:
        for (ep, s), png in ex.map(load, items):
            if png is None:
                drop["image_missing"] += 1
                continue
            im = Image.open(io.BytesIO(png)).convert("RGB")
            W, Hh = im.size
            sx, sy = W / 1000, Hh / 1000
            p = xdir / (Path(s["screenshot"]).stem + ".jpg")
            p.parent.mkdir(parents=True, exist_ok=True)
            im.save(p, "JPEG", quality=90)
            base = {"source": "odyssey", "license": "CC-BY-4.0", "license_note": "OpenGVLab/GUI-Odyssey", "experimental": False, "platform": "android",
                    "app": ", ".join(ast.literal_eval(ep["app"])) if ep["app"].startswith("[") else ep["app"], "domain": ep["category"], "task": ep["task"],
                    "instruction": ep["instruction"], "image": str(p.relative_to(root)), "image_job": "naodyssey", "width": W, "height": Hh, "origin_x": 0,
                    "origin_y": 0, "screen_per_pixel": 1.0, "coord_space": "image", "split": split_of("odyssey:" + ep["episode_id"], 0.03),
                    "traj": ep["episode_id"], "step": s["step"], "extra": {"device": ep["device_name"]}}
            if s["action"] == "LONG_PRESS":
                x, y = s["info"][0]
                w.write({**base, "id": f"odyssey:{ep['episode_id']}:{s['step']}", "tool": "ui_click",
                         "args": {"x": round(x * sx, 1), "y": round(y * sy, 1), "hold_ms": HOLD_MS}, "tags": ["mobile_long_press"],
                         "flags": ["hold_imputed", "mobile"]})
            else:
                pts = [tuple(q) for q in ast.literal_eval(s["ps"])] if s.get("ps") else []
                (x0, y0), (x1, y1) = s["info"]
                if ((x1 - x0) ** 2 + (y1 - y0) ** 2) ** 0.5 < 20:
                    drop["swipe_under_20"] += 1
                    continue
                mid = pts[1:-1][:200] if len(pts) > 2 else []
                w.write({**base, "id": f"odyssey:{ep['episode_id']}:{s['step']}", "tool": "ui_drag",
                         "args": {"from_x": round(x0 * sx, 1), "from_y": round(y0 * sy, 1), "to_x": round(x1 * sx, 1), "to_y": round(y1 * sy, 1),
                                  "path": [{"x": round(x * sx, 1), "y": round(y * sy, 1)} for x, y in mid]},
                         "tags": ["mobile_swipe"], "flags": ["no_duration", "path_from_dataset", "mobile"]})
    w.close()
    card = {"title": "GUI-Odyssey small mobile mix", "license": "CC-BY-4.0", **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/odyssey_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("tool", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

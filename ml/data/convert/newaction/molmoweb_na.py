#!/usr/bin/env python3
"""MolmoWeb (allenai/MolmoWeb-HumanSkills ODC-BY 1.0, allenai/MolmoWeb-HumanTrajs) -> ui_scroll at a point and ui_drag rows (web, human collected).

Parquet shards (about 8.6 GB, 50 trajectories per row group) are read over HTTP range requests, one row group at a time, and the
`trajectory` column is scanned first; images are read only for row groups that hold a wanted step and only the wanted screenshots are kept.
  scroll_at(x, y, delta_x, delta_y)  -> ui_scroll {x, y, dx, dy}   deltas are browser pixels (positive down and right, same as the spec);
                                         a magnitude under 50 would read as lines in the spec, so those steps are dropped; amounts are rounded
  mouse_drag_and_drop(from, to)      -> ui_drag
Coordinates are viewport pixels of the screenshot (image_w x image_h); screen_per_pixel 1, coord_space "viewport", platform "web".
Splits are by trajectory sample id.
"""
from __future__ import annotations

import argparse
import io
import json
import re
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402

NUM = r"(-?\d+(?:\.\d+)?)"
SCROLL = re.compile(rf"scroll_at\(x={NUM}, y={NUM}, delta_x={NUM}, delta_y={NUM}\)")
DRAG = re.compile(rf"mouse_drag_and_drop\(from_x={NUM}, from_y={NUM}, to_x={NUM}, to_y={NUM}\)")


def main() -> None:
    import pyarrow.parquet as pq
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--plan", default="allenai/MolmoWeb-HumanSkills:0-3,allenai/MolmoWeb-HumanTrajs:0-1", help="repo:first-last train shard numbers")
    ap.add_argument("--max-rows", type=int, default=14000)
    a = ap.parse_args()
    root = a.root
    w = NaWriter(root / "processed/newaction/molmoweb_na.jsonl")
    drop: Counter = Counter()
    xdir = root / "x/molmoweb"
    for item in a.plan.split(","):
        repo, rng = item.split(":")
        lo, hi = (-1, -1) if rng == "preview" else (int(v) for v in rng.split("-"))
        short = repo.split("-")[-1].lower()
        for sh in (range(lo, hi + 1) if lo >= 0 else [-1]):
            fn = "data/preview-00000.parquet" if sh < 0 else f"data/train-{sh:05d}.parquet"
            pf = pq.ParquetFile(H.HttpFile(H.resolve(repo, fn), block=4 << 20))
            for g in range(pf.metadata.num_row_groups):
                if w.n >= a.max_rows:
                    break
                meta = pf.read_row_group(g, columns=["sample_id", "instruction", "trajectory"]).to_pylist()
                want = []
                for i, r in enumerate(meta):
                    for k, v in json.loads(r["trajectory"]).items():
                        s = v["action"]["action_str"]
                        if s.startswith(("scroll_at(", "mouse_drag_and_drop(")):
                            want.append((i, k, v, s))
                if not want:
                    continue
                imgs = pf.read_row_group(g, columns=["images", "image_paths"] if "image_paths" in pf.schema_arrow.names else ["images"]).to_pylist()
                for i, k, v, s in want:
                    r = meta[i]
                    row_imgs = imgs[i]["images"]
                    paths = imgs[i].get("image_paths") or [x.get("path") for x in row_imgs]
                    try:
                        data = row_imgs[paths.index(v["screenshot"])]["bytes"]
                    except (ValueError, KeyError, TypeError):
                        drop["image_missing"] += 1
                        continue
                    flags = []
                    m = SCROLL.match(s)
                    if m:
                        x, y, dx, dy = (float(t) for t in m.groups())
                        if (dx and abs(dx) < 50) or (dy and abs(dy) < 50) or not (dx or dy):
                            drop["scroll_under_50px"] += 1
                            continue
                        args = {"x": round(x, 1), "y": round(y, 1)}
                        if dy:
                            args["dy"] = round(dy)
                        if dx:
                            args["dx"] = round(dx)
                        tool, flags = "ui_scroll", ["amount_in_pixels"]
                    else:
                        m = DRAG.match(s)
                        if not m:
                            drop["unparsed"] += 1
                            continue
                        x0, y0, x1, y1 = (float(t) for t in m.groups())
                        if ((x1 - x0) ** 2 + (y1 - y0) ** 2) ** 0.5 < 4:
                            drop["drag_too_short"] += 1
                            continue
                        tool, args, flags = "ui_drag", {"from_x": round(x0, 1), "from_y": round(y0, 1), "to_x": round(x1, 1), "to_y": round(y1, 1)}, ["no_path", "no_duration"]
                    p = xdir / short / f"{r['sample_id']}_{k}.jpg"
                    p.parent.mkdir(parents=True, exist_ok=True)
                    Image.open(io.BytesIO(data)).convert("RGB").save(p, "JPEG", quality=90)
                    w.write({"id": f"molmoweb:{short}:{r['sample_id']}:{k}", "source": "molmoweb", "license": "ODC-BY-1.0", "license_note": repo,
                             "experimental": False, "platform": "web", "app": "", "domain": short, "task": r["instruction"],
                             "instruction": v["action"].get("action_description", ""), "thought": (v["action"].get("action_output") or {}).get("thought", ""),
                             "image": str(p.relative_to(root)), "image_job": "namolmo", "width": v["image_w"], "height": v["image_h"],
                             "origin_x": 0, "origin_y": 0, "screen_per_pixel": 1.0, "coord_space": "viewport", "tool": tool, "args": args,
                             "tags": [], "flags": flags, "split": split_of("molmoweb:" + r["sample_id"], 0.03), "traj": r["sample_id"], "step": int(k), "extra": {}})
            print(repo, sh, w.n, flush=True)
    w.close()
    card = {"title": "MolmoWeb new-action rows (subset)", "license": "ODC-BY-1.0", **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/molmoweb_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("tool", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

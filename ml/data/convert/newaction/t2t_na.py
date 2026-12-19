#!/usr/bin/env python3
"""T2T-v1 (PrentisAI/t2t-v1, restricted research-only, images gated, annotations public) -> ui_drag, ui_move, ui_scroll rows.

RESTRICTED: the licence bars redistribution and requires deletion within 30 days of notice. Run only where a token may live (the Vast box),
keep the output private (never in a public Kaggle dataset or kernel output) and carry the licence in every row (`restricted: true`).

Annotations (public): anno/navigation/{desktop,web}__mr.jsonl give, per step, an <action> sentence and one tool call over a
1000 x 1000 normalised frame. Images live in the gated navigation parquet shards (columns image{bytes,path}, width, height, conversations,
task, trajectory_id, video_id, step). The job reads the first --shards-<platform> shards of each platform from stats/shard_index.tsv,
keeps rows whose single call is mouse_move, left_click_drag or scroll with a coordinate, and writes the frame as the step image.
Mapping: normalised point * frame size = pixel; screen_per_pixel 1 (tutorial video frames, OS unknown, coord_space "image");
scroll clicks follow pyautogui (negative = down), so dy = -round(clicks) (fractions are rounded, a zero after rounding is dropped);
hscroll is skipped. Splits are by source video.
"""
from __future__ import annotations

import argparse
import csv
import io
import json
import os
import re
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402

REPO = "PrentisAI/t2t-v1"
ANNO = "PrentisAI/t2t-v1-annotations"
CALL = re.compile(r"<tool_call>\s*(\{.*?\})\s*</tool_call>", re.S)
ACT = re.compile(r"<action>(.*?)</action>", re.S)
LICENSE = "T2T-v1 restricted research-only: no redistribution, delete within 30 days of notice"


def wanted(gpt: str):
    calls = CALL.findall(gpt)
    if len(calls) != 1:
        return None
    try:
        a = json.loads(calls[0])["arguments"]
    except (ValueError, KeyError):
        return None
    if a.get("action") in ("mouse_move", "left_click_drag", "scroll") and a.get("coordinate"):
        return a
    return None


def convert(a: dict, W: int, Hh: int):
    px = lambda c: (round(c[0] / 1000 * W, 1), round(c[1] / 1000 * Hh, 1))  # noqa: E731
    act = a["action"]
    if act == "mouse_move":
        x, y = px(a["coordinate"])
        return "ui_move", {"x": x, "y": y}, ["no_hold_time", "hover_label_by_annotator"]
    if act == "left_click_drag":
        if not a.get("coordinate2"):
            return None
        (x0, y0), (x1, y1) = px(a["coordinate"]), px(a["coordinate2"])
        if ((x1 - x0) ** 2 + (y1 - y0) ** 2) ** 0.5 < 4:
            return None
        return "ui_drag", {"from_x": x0, "from_y": y0, "to_x": x1, "to_y": y1}, ["no_path", "no_duration"]
    n = -round(float(a.get("clicks", 0)))
    if n == 0:
        return None
    x, y = px(a["coordinate"])
    return "ui_scroll", {"x": x, "y": y, "dy": max(-49, min(49, n))}, ["amount_in_wheel_clicks", "amount_rounded"]


def main() -> None:
    import pyarrow.parquet as pq
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--shards-desktop", type=int, default=28)
    ap.add_argument("--shards-web", type=int, default=14)
    ap.add_argument("--max-per-action-web", type=int, default=2500)
    a = ap.parse_args()
    root = a.root
    root.mkdir(parents=True, exist_ok=True)
    idx = H.get_bytes(H.resolve(ANNO, "stats/shard_index.tsv")).decode().splitlines()
    shards: dict[str, list[str]] = {"desktop": [], "web": []}
    for r in csv.DictReader(idx, delimiter="\t"):
        if r["task"] == "navigation_desktop__mr":
            shards["desktop"].append(r["shard"])
        elif r["task"] == "navigation_web__mr":
            shards["web"].append(r["shard"])
    w = NaWriter(root / "processed/newaction/t2t_na.jsonl")
    drop: Counter = Counter()
    per: Counter = Counter()
    xdir = root / "x/t2t"
    for plat, lim in (("desktop", a.shards_desktop), ("web", a.shards_web)):
        for sh in sorted(shards[plat])[:lim]:
            local = root / "raw/t2t" / Path(sh).name
            local.parent.mkdir(parents=True, exist_ok=True)
            if not local.exists():
                with H.open_url(H.resolve(REPO, sh), timeout=900) as r, open(str(local) + ".part", "wb") as f:
                    while True:
                        b = r.read(1 << 24)
                        if not b:
                            break
                        f.write(b)
                os.replace(str(local) + ".part", local)
            pf = pq.ParquetFile(local)
            for g in range(pf.metadata.num_row_groups):
                t = pf.read_row_group(g).to_pylist()
                for row in t:
                    gpt = json.loads(row["conversations"])[-1]["value"]
                    act = wanted(gpt)
                    if act is None:
                        continue
                    conv = convert(act, row["width"], row["height"])
                    if conv is None:
                        drop["bad_geometry_or_zero"] += 1
                        continue
                    tool, args, flags = conv
                    if plat == "web" and per[(plat, tool)] >= a.max_per_action_web:
                        drop["web_cap"] += 1
                        continue
                    per[(plat, tool)] += 1
                    p = xdir / row["video_id"] / f"{row['trajectory_id'].replace('/', '_')}_{row['step']}.jpg"
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_bytes(row["image"]["bytes"])
                    m = ACT.search(gpt)
                    w.write({"id": f"t2t:{row['trajectory_id']}:{row['step']}", "source": "t2t", "license": LICENSE, "license_note": "https://huggingface.co/datasets/PrentisAI/t2t-v1/blob/main/LICENSE",
                             "experimental": True, "restricted": True, "platform": plat if plat == "web" else "desktop", "app": "", "domain": plat,
                             "task": row["task"], "instruction": (m.group(1).strip() if m else ""), "image": str(p.relative_to(root)),
                             "image_job": "nat2t", "width": row["width"], "height": row["height"], "origin_x": 0, "origin_y": 0,
                             "screen_per_pixel": 1.0, "coord_space": "image", "tool": tool, "args": args, "tags": [], "flags": flags,
                             "split": split_of("t2t:" + row["video_id"], 0.03), "traj": row["trajectory_id"], "step": row["step"], "extra": {}})
            local.unlink()  # keep the disk small: the images we need are written out
            print(plat, sh, w.n, flush=True)
    w.close()
    card = {"title": "T2T-v1 new-action rows", "license": LICENSE, "restricted": True, **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/t2t_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("tool", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

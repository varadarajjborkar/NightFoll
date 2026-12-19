#!/usr/bin/env python3
"""GUIAct web-multi (yiye2023/GUIAct, Apache-2.0 on the Hub, CC BY 4.0 on GitHub, ungated) -> ui_move (hover) and ui_drag (select_text) rows, web.

web-multi_{train,test}_data.json hold one record per step (image_id, image_size, question, actions_label); the screenshots are one base64 string
per row in web-multi_{train,test}_images.parquet (single 6 GB row group, so the file is downloaded once and read in batches).
hover: `point.absolute` in image pixels. Only hovers whose point lies inside the recorded element box are kept (1,376 of 2,142 in train), the rest
are off target by the source's own box. select_text: `dual_point` from and to, pixels, a text selection; start to end distance under 20 px
is dropped. Neither action records a duration or path. Split: by record (one browsing episode), the official test files are split=test.
No post-hover screenshot is attached (the next step is a separate row), so hover rows are flagged hover_unverified.
"""
from __future__ import annotations

import argparse
import base64
import io
import json
import random
import re
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402

REPO = "yiye2023/GUIAct"
NUM = re.compile(r"-?\d+(?:\.\d+)?")


def nums(s: str) -> list[float]:
    return [float(x) for x in NUM.findall(s)]


def main() -> None:
    import pyarrow.parquet as pq
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--max-select-images", type=int, default=6000, help="cap on images that carry select_text only; every hover image is kept")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--parts", default="test,train")
    a = ap.parse_args()
    root = a.root
    rnd = random.Random(a.seed)
    w = NaWriter(root / "processed/newaction/guiact_na.jsonl")
    drop: Counter = Counter()
    xdir = root / "x/guiact"
    for part in a.parts.split(","):
        jp = root / f"raw/guiact/web-multi_{part}_data.json"
        jp.parent.mkdir(parents=True, exist_ok=True)
        if not jp.exists():
            jp.write_bytes(H.get_bytes(H.resolve(REPO, f"web-multi_{part}_data.json")))
        recs = json.load(open(jp))
        want: dict[str, list] = {}
        sel_only: list[str] = []
        for r in recs:
            acts = [x for x in r["actions_label"] if x["name"] in ("hover", "select_text")]
            if not acts:
                continue
            want[r["image_id"]] = [r, acts]
            if all(x["name"] == "select_text" for x in acts):
                sel_only.append(r["image_id"])
        if part == "train":
            rnd.shuffle(sel_only)
            for k in sel_only[a.max_select_images:]:
                del want[k]
                drop["select_image_over_cap"] += 1
        print(part, "records", len(recs), "wanted images", len(want), flush=True)
        pqp = root / f"raw/guiact/web-multi_{part}_images.parquet"
        H.download(H.resolve(REPO, f"web-multi_{part}_images.parquet"), pqp)
        pf = pq.ParquetFile(pqp)
        done = 0
        for batch in pf.iter_batches(batch_size=16, columns=["__index_level_0__", "base64"]):
            for row in batch.to_pylist():
                if row["__index_level_0__"] not in want:
                    continue
                r, acts = want.pop(row["__index_level_0__"])
                try:
                    im = Image.open(io.BytesIO(base64.b64decode(row["base64"]))).convert("RGB")
                except Exception:
                    drop["image_unreadable"] += 1
                    continue
                W0, H0 = r["image_size"]["width"], r["image_size"]["height"]
                kx, ky = im.size[0] / W0, im.size[1] / H0
                if abs(kx - 1) > 0.01 or abs(ky - 1) > 0.01:
                    drop["scaled_to_image_size"] += 1
                p = xdir / f"{r['image_id']}.jpg"
                p.parent.mkdir(parents=True, exist_ok=True)
                im.save(p, "JPEG", quality=90)
                episode = r["image_id"].rsplit("_step_", 1)[0]
                split = "test" if part == "test" else split_of("guiact:" + episode, 0.03)
                for j, ac in enumerate(acts):
                    if ac["name"] == "hover":
                        x, y = nums(ac["point"]["absolute"])
                        bx = nums(ac["element"]["absolute"])
                        if not (bx[0] <= x <= bx[2] and bx[1] <= y <= bx[3]):
                            drop["hover_point_off_element"] += 1
                            continue
                        tool, args = "ui_move", {"x": round(x * kx, 1), "y": round(y * ky, 1)}
                        flags, tags = ["no_hold_time", "hover_unverified"], ["hover"]
                    else:
                        f = nums(ac["dual_point"]["absolute"]["from"])
                        t = nums(ac["dual_point"]["absolute"]["to"])
                        args = {"from_x": round(f[0] * kx, 1), "from_y": round(f[1] * ky, 1), "to_x": round(t[0] * kx, 1), "to_y": round(t[1] * ky, 1)}
                        if not (0 <= args["from_x"] <= im.size[0] and 0 <= args["to_x"] <= im.size[0] and 0 <= args["from_y"] <= im.size[1] and 0 <= args["to_y"] <= im.size[1]):
                            drop["outside_image"] += 1
                            continue
                        if ((args["to_x"] - args["from_x"]) ** 2 + (args["to_y"] - args["from_y"]) ** 2) ** 0.5 < 20:
                            drop["select_under_20px"] += 1
                            continue
                        tool, flags, tags = "ui_drag", ["no_path", "no_duration"], ["text_select"]
                    w.write({"id": f"guiact:{r['image_id']}:{j}", "source": "guiact", "license": "Apache-2.0",
                             "license_note": "Hub card Apache-2.0, GitHub repo CC BY 4.0", "experimental": False, "platform": "web", "app": "",
                             "domain": "web-multi", "task": r["question"], "instruction": r["question"], "image": str(p.relative_to(root)),
                             "image_job": "naguiact", "width": im.size[0], "height": im.size[1], "origin_x": 0, "origin_y": 0, "screen_per_pixel": 1.0,
                             "coord_space": "viewport", "tool": tool, "args": args, "tags": tags, "flags": flags, "split": split,
                             "traj": episode, "step": int(r["image_id"].rsplit("_step_", 1)[1]), "extra": {}})
                done += 1
                if done % 1000 == 0:
                    print(part, done, w.n, flush=True)
            if not want:
                break
        drop["image_not_in_parquet"] += len(want)
        pqp.unlink()
    w.close()
    card = {"title": "GUIAct web-multi new-action rows (subset)", "license": "Apache-2.0 (Hub card)", **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/guiact_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("tool", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

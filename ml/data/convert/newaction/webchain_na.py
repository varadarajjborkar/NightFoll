#!/usr/bin/env python3
"""WebChain seed_sft (webagentlab/webchain, CC BY 4.0, ungated) -> ui_move (hover) and ui_drag rows, web.

Per part: metadata/actions.parquet lists every action (original_action_type hover and drag, included_in_sft, 0-1000 normalised points in
seed_parameters_json), metadata/windows.parquet gives each window's first SFT turn and its SFT shard, and the shard rows (uid, images, inputs)
hold the viewport screenshots in turn order. Only row groups that contain a wanted window are read (4 rows, about 60 MB each).
Quality filters: hover points on the very edge of the viewport (x or y within 2 percent of 0 or 1000) are dropped (the source clips the
centre of oversized elements there), drags shorter than 20 viewport px are dropped. WebChain folds hover into `click` in its own mapping
and records no dwell, so ui_move rows carry no hold_ms. Titles are partly Chinese (about 40 percent of hover titles). The step instruction
is the recorded action title. Splits by trace.
"""
from __future__ import annotations

import argparse
import io
import json
from collections import Counter, defaultdict
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402

REPO = "webagentlab/webchain"


def main() -> None:
    import pyarrow.parquet as pq
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--parts", default="0-11")
    a = ap.parse_args()
    lo, hi = (int(v) for v in a.parts.split("-"))
    root = a.root
    w = NaWriter(root / "processed/newaction/webchain_na.jsonl")
    drop: Counter = Counter()
    xdir = root / "x/webchain"
    for part in range(lo, hi + 1):
        base = f"data/seed_sft/parts/part_{part:02d}"
        acts = pq.ParquetFile(H.HttpFile(H.resolve(REPO, f"{base}/metadata/actions.parquet"))).read(
            columns=["trace_uid", "original_action_type", "included_in_sft", "seed_parameters_json", "title", "window_uid", "sft_turn_index",
                     "image_width", "image_height", "host", "source_step_id"]).to_pylist()
        wins = {r["window_uid"]: r for r in pq.ParquetFile(H.HttpFile(H.resolve(REPO, f"{base}/metadata/windows.parquet"))).read(
            columns=["window_uid", "start_sft_turn_index", "output_sft_shard"]).to_pylist()}
        need: dict[str, list] = defaultdict(list)  # shard -> [(window_uid, idx, action row, tool, args, flags)]
        for r in acts:
            if r["original_action_type"] not in ("hover", "drag") or not r["included_in_sft"] or not r["window_uid"] or r["window_uid"] not in wins:
                continue
            W, Hh = r["image_width"], r["image_height"]
            try:
                p = json.loads(r["seed_parameters_json"])
            except (TypeError, ValueError):
                drop["bad_params"] += 1
                continue
            if r["original_action_type"] == "hover":
                x, y = p["point"]
                if not (20 <= x <= 980 and 20 <= y <= 980):
                    drop["hover_on_viewport_edge"] += 1
                    continue
                tool, args, flags = "ui_move", {"x": round(x / 1000 * W, 1), "y": round(y / 1000 * Hh, 1)}, ["no_hold_time", "hover_unverified", "hover_labelled_click_in_source"]
            else:
                (x0, y0), (x1, y1) = p["start_point"], p["end_point"]
                args = {"from_x": round(x0 / 1000 * W, 1), "from_y": round(y0 / 1000 * Hh, 1), "to_x": round(x1 / 1000 * W, 1), "to_y": round(y1 / 1000 * Hh, 1)}
                if ((args["to_x"] - args["from_x"]) ** 2 + (args["to_y"] - args["from_y"]) ** 2) ** 0.5 < 20:
                    drop["drag_under_20px"] += 1
                    continue
                tool, flags = "ui_drag", ["no_path", "no_duration"]
            wi = wins[r["window_uid"]]
            need[wi["output_sft_shard"]].append((r["window_uid"], r["sft_turn_index"] - wi["start_sft_turn_index"], r, tool, args, flags))
        for shard, items in need.items():
            pf = pq.ParquetFile(H.HttpFile(H.resolve(REPO, f"{base}/sft/{shard}"), block=4 << 20))
            uids = pf.read(columns=["uid"]).column("uid").to_pylist()
            by_uid = defaultdict(list)
            for it in items:
                by_uid[it[0]].append(it)
            owner = []  # row group of every row, from the real row group sizes
            for gi in range(pf.metadata.num_row_groups):
                owner += [gi] * pf.metadata.row_group(gi).num_rows
            groups = sorted({owner[i] for i, u in enumerate(uids) if u in by_uid})
            for g in groups:
                rows = pf.read_row_group(g, columns=["uid", "images"]).to_pylist()
                for row in rows:
                    for (_, idx, r, tool, args, flags) in by_uid.get(row["uid"], []):
                        try:
                            data = row["images"][idx]["bytes"] if isinstance(row["images"][idx], dict) else row["images"][idx]
                        except IndexError:
                            drop["image_index_out_of_range"] += 1
                            continue
                        p = xdir / f"{r['trace_uid'][:16]}_{r['source_step_id']}.jpg"
                        p.parent.mkdir(parents=True, exist_ok=True)
                        im = Image.open(io.BytesIO(data)).convert("RGB")
                        if im.size != (r["image_width"], r["image_height"]):
                            drop["image_size_mismatch"] += 1
                            continue
                        im.save(p, "JPEG", quality=90)
                        w.write({"id": f"webchain:{r['trace_uid'][:16]}:{r['source_step_id']}", "source": "webchain", "license": "CC-BY-4.0",
                                 "license_note": "webagentlab/webchain", "experimental": False, "platform": "web", "app": r["host"] or "", "domain": "web",
                                 "task": "", "instruction": r["title"] or "", "image": str(p.relative_to(root)), "image_job": "nawebchain",
                                 "width": im.size[0], "height": im.size[1], "origin_x": 0, "origin_y": 0, "screen_per_pixel": 1.0,
                                 "coord_space": "viewport", "tool": tool, "args": args, "tags": [], "flags": flags,
                                 "split": split_of("webchain:" + r["trace_uid"], 0.03), "traj": r["trace_uid"], "step": r["sft_turn_index"], "extra": {}})
            print("part", part, shard, w.n, flush=True)
    w.close()
    card = {"title": "WebChain new-action rows (subset)", "license": "CC-BY-4.0", **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/webchain_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("tool", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

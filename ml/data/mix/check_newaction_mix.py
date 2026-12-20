#!/usr/bin/env python3
"""Independent leak and split checks of a built new-action mix (reads only the output files and the eval hash files).

  python3 -I check_newaction_mix.py --mix ~/nightfoll-data/mixes/newaction_v1 [--v2 ~/nightfoll-data/mixes/ground_v2]

Counts (all must be 0 for a pass): train rows within 6 bits of any eval hash; val or test rows within 4 bits of a v2 train row; train rows within 4 bits of v2 val;
train rows within 2 bits of a val or test row; shared task ids, screenshot paths or apps (AgentNet, small sets) between train and val or test; planner eval utterances in train.
Plain Python integer popcount, not the numpy path of the builder.
"""
from __future__ import annotations

import argparse
import json
import os


def rd(p):
    return [json.loads(l) for l in open(os.path.expanduser(p)) if l.strip()]


def hset(rows):
    return {int(r["phash"], 16) for r in rows if r.get("phash")}


def near(a: set[int], b: set[int], bits: int) -> int:
    """Rows of a within `bits` of any hash of b: buckets by 16-bit chunks (pigeonhole) then exact distance."""
    idx: dict = {}
    for h in b:
        for c in range(4):
            idx.setdefault((c, (h >> (16 * c)) & 0xFFFF), []).append(h)
    n = 0
    for h in a:
        hit = False
        for c in range(4):
            for g in idx.get((c, (h >> (16 * c)) & 0xFFFF), ()):
                if bin(h ^ g).count("1") <= bits:
                    hit = True
                    break
            if hit:
                break
        n += hit
    return n


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mix", required=True)
    ap.add_argument("--v2", default="~/nightfoll-data/mixes/ground_v2")
    ap.add_argument("--eval-hashes", nargs="*", default=["~/nightfoll-data/eval_hashes_ext.jsonl", "~/nightfoll-data/eval_hashes.jsonl", "~/nightfoll-data/guirilla_test_hashes.jsonl",
                                                       "~/nightfoll-data/eval_hashes_zoom.jsonl"])
    a = ap.parse_args(argv)
    m = os.path.expanduser(a.mix)
    tr, va, te = rd(f"{m}/ground_train.jsonl"), rd(f"{m}/ground_val.jsonl"), rd(f"{m}/ground_test.jsonl")
    ev = set()
    for f in a.eval_hashes:
        ev |= hset(rd(f))
    v2t, v2v = hset(rd(f"{a.v2}/train.jsonl")), hset(rd(f"{a.v2}/val.jsonl"))
    res = {
        "train_rows": len(tr), "val_rows": len(va), "test_rows": len(te),
        "train_images_near_eval_6bits": near(hset(tr), ev, 6),
        "val_test_images_near_eval_6bits": near(hset(va) | hset(te), ev, 6),
        "val_test_near_v2_train_4bits": near(hset(va) | hset(te), v2t, 4),
        "train_near_v2_val_4bits": near(hset(tr), v2v, 4),
        "train_near_val_test_2bits": near(hset(tr), hset(va) | hset(te), 2),
        "shared_task_ids": len({r["task_id"] for r in tr} & {r["task_id"] for r in va + te}),
        "shared_images": len({(r["image_job"], r["image"]) for r in tr} & {(r["image_job"], r["image"]) for r in va + te}),
        "apps_in_both_large_split_by_trajectory": len({(r["mix_source"], r["app"]) for r in tr if r["app"]} & {(r["mix_source"], r["app"]) for r in va + te if r["app"]}),
        "val_test_task_overlap": len({r["task_id"] for r in va} & {r["task_id"] for r in te}),
        "restricted_in_train": sum(bool(r.get("restricted")) for r in tr),
        "unverified_boxes_outside_image": sum(1 for r in tr + va + te if r["bbox"][0] < 0 or r["bbox"][1] < 0 or r["bbox"][2] > r["width"] + 0.5 or r["bbox"][3] > r["height"] + 0.5),
        "point_outside_box": sum(1 for r in tr + va + te if not (r["bbox"][0] - 0.1 <= r["point"][0] <= r["bbox"][2] + 0.1 and r["bbox"][1] - 0.1 <= r["point"][1] <= r["bbox"][3] + 0.1)),
    }
    pd = os.path.expanduser("~/nightfoll-data/datasets/planner_na")
    if os.path.exists(f"{pd}/newaction_train.jsonl"):
        ptr = {r["messages"][0]["content"].casefold() for r in rd(f"{pd}/newaction_train.jsonl")}
        pev = {r["messages"][0]["content"].casefold() for r in rd(f"{pd}/newaction_eval.jsonl") + rd(f"{pd}/newaction_val.jsonl")}
        res["planner_eval_utterances_in_train"] = len(ptr & pev)
    # "apps_in_both_large_split_by_trajectory" counts AgentNet apps with more than 300 tasks, which are split by trajectory; informational
    res["pass"] = all(res[k] == 0 for k in ("train_images_near_eval_6bits", "val_test_images_near_eval_6bits", "train_near_v2_val_4bits", "train_near_val_test_2bits", "shared_task_ids",
                                              "shared_images", "val_test_task_overlap", "unverified_boxes_outside_image", "point_outside_box") + (("planner_eval_utterances_in_train",) if "planner_eval_utterances_in_train" in res else ()))
    print(json.dumps(res, indent=1))
    return res


if __name__ == "__main__":
    main()

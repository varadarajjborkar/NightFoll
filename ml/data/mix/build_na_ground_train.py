#!/usr/bin/env python3
"""Merge the unseen grounder v2 rows and the new-action grounding rows into the files of one grounder run (rows only, no images are read).

  python3 -I build_na_ground_train.py --v2 ~/nightfoll-data/mixes/ground_v2 --seen ~/nightfoll-data/datasets/ground_v2_box/train.jsonl \
      --na ~/nightfoll-data/mixes/newaction_v1 --out ~/nightfoll-data/datasets/ground_na_v3 [--tier 2] [--v2-max 0] [--drop-v2 gx_screenref_desktop]

Writes OUT/train.jsonl (unseen v2 rows plus new-action rows up to --tier, shuffled), OUT/val_v2.jsonl (v2 val rows), OUT/val_na.jsonl and OUT/test_na.jsonl (held-out
new-action sets), OUT/files_<job>.txt (all images the run needs) and OUT/files_<job>.new.txt (the ones not in the earlier box subset, so the ones to stage), OUT/summary.json.
`image` is "<job>/<relative path>" as in subset_for_box.py, so one data root with a folder per job serves every row. Rows the earlier run already trained on
(the ids of --seen) are left out of the v2 part. Restricted-licence rows (T2T) are counted separately in the summary and carry `restricted: true`.
"""
from __future__ import annotations

import argparse
import json
import os
import random
from collections import Counter, defaultdict

EST_BYTES = 150_000  # mean image size when the image is not on this machine (T2T 144 KB, GUI-Drag 187 KB, box subset 74 KB)


def rd(p):
    return [json.loads(l) for l in open(os.path.expanduser(p)) if l.strip()]


def fix(r):
    rel = r["image"]
    job = r["image_job"]
    return dict(r, image=rel if rel.startswith(job + "/") else f"{job}/{rel}")


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--v2", required=True)
    ap.add_argument("--seen", required=True)
    ap.add_argument("--na", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--tier", type=int, default=2, help="1: fallback tier only, 2: both tiers")
    ap.add_argument("--v2-max", type=int, default=0, help="cap on unseen v2 rows (0 = all), random")
    ap.add_argument("--drop-v2", nargs="*", default=["gx_screenref_desktop"])
    ap.add_argument("--drop-na-source", nargs="*", default=[], help="mix_source names to leave out, for example the restricted t2t")
    ap.add_argument("--n-val-v2", type=int, default=300)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    out = os.path.expanduser(a.out)
    os.makedirs(out, exist_ok=True)
    rng = random.Random(a.seed)
    seen = {json.loads(l)["id"] for l in open(os.path.expanduser(a.seen))}
    seen_files: dict[str, set[str]] = defaultdict(set)
    for r in rd(a.seen):
        seen_files[r["image_job"]].add(r["image"].split("/", 1)[-1])
    v2 = [r for r in rd(os.path.join(a.v2, "train.jsonl")) if r["id"] not in seen and r["mix_source"] not in a.drop_v2]
    rng.shuffle(v2)
    if a.v2_max:
        v2 = v2[: a.v2_max]
    na = [r for r in rd(os.path.join(a.na, "ground_train.jsonl")) if r["tier"] <= a.tier and r["mix_source"] not in a.drop_na_source]
    train = [fix(r) | {"mix_part": "v2"} for r in v2] + [fix(r) | {"mix_part": "newaction"} for r in na]
    rng.shuffle(train)
    val_v2 = [fix(r) | {"mix_part": "v2"} for r in rd(os.path.join(a.v2, "val.jsonl")) if r["mix_source"] not in a.drop_v2]
    rng.shuffle(val_v2)
    val_v2 = val_v2[: a.n_val_v2]
    val_na = [fix(r) | {"mix_part": "newaction"} for r in rd(os.path.join(a.na, "ground_val.jsonl")) if r["mix_source"] not in a.drop_na_source]
    test_na = [fix(r) | {"mix_part": "newaction"} for r in rd(os.path.join(a.na, "ground_test.jsonl")) if r["mix_source"] not in a.drop_na_source]

    def wr(name, rows):
        with open(os.path.join(out, name), "w") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")

    wr("train.jsonl", train)
    wr("val_v2.jsonl", val_v2)
    wr("val_na.jsonl", val_na)
    wr("test_na.jsonl", test_na)
    files: dict[str, set[str]] = defaultdict(set)
    for r in train + val_v2 + val_na + test_na:
        files[r["image_job"]].add(r["image"].split("/", 1)[1])
    new_n = 0
    for job, s in sorted(files.items()):
        with open(os.path.join(out, f"files_{job}.txt"), "w") as f:
            f.write("".join(p + "\n" for p in sorted(s)))
        new = sorted(s - seen_files.get(job, set()))
        new_n += len(new)
        with open(os.path.join(out, f"files_{job}.new.txt"), "w") as f:
            f.write("".join(p + "\n" for p in new))
    s = {"train": len(train), "train_v2": len(v2), "train_newaction": len(na), "val_v2": len(val_v2), "val_na": len(val_na), "test_na": len(test_na),
         "tier": a.tier, "dropped": {"v2_sources": a.drop_v2, "na_sources": a.drop_na_source},
         "train_by_source": dict(Counter(r["mix_source"] for r in train).most_common()), "train_by_platform": dict(Counter(r["platform"] for r in train)),
         "train_newaction_by_action": dict(Counter(r["action"] for r in na)), "train_newaction_by_role": dict(Counter(r["role"] for r in na)),
         "train_restricted_rows": sum(bool(r.get("restricted")) for r in train),
         "images_total": sum(len(v) for v in files.values()), "images_to_stage": new_n, "images_per_job": {j: len(v) for j, v in sorted(files.items())},
         "approx_gb_to_stage": round(new_n * EST_BYTES / 1e9, 2)}
    with open(os.path.join(out, "summary.json"), "w") as f:
        json.dump(s, f, indent=1)
        f.write("\n")
    print(json.dumps({k: v for k, v in s.items() if k not in ("images_per_job",)}, indent=1))
    return s


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Cut a training subset of the grounding mix for a rented box: rows, val rows and per-job image lists for rsync.

The mix rows name an image relative to the kernel output folder of their `image_job`. This script samples N rows at random
(seeded, natural mix, so the per-source shares follow the mix weights), leaves out research-only sources (`--drop`, default
ScreenRef, whose images live on another machine and may not be republished), checks that every image exists, and writes

  OUT/train.jsonl, OUT/val.jsonl   rows with `image` = "<job>/<relative path>" (relative to the data root on the box)
  OUT/files_<job>.txt              relative image paths per job, for `rsync -a --files-from=OUT/files_<job>.txt SRC_JOB/ box:ROOT/<job>/`
  OUT/subset.json                  counts, bytes, the dropped sources and the source folder of every job

Image presence is checked against: a Mac folder (gated sources), a listing of files already on the box (`--box-listing`, lines
"<job> <relative path>", for jobs in BOX_ALIAS) or, for jobs named in `--assume-present`, not at all (their images are fetched afterwards
from the Kaggle kernel outputs by file name; rerun without `--assume-present` once they are on the Mac to drop rows that did not arrive).

  python3 -I ml/data/mix/subset_for_box.py --mix ~/nightfoll-data/mixes/ground_v2 --out ~/nightfoll-data/datasets/ground_v2_box --n-train 6000 --n-val 300 \
      --drop gx_screenref_desktop gx_agentnet_macos gx_agentnet_windows --box-listing boxfiles.txt --assume-present gxgroundcua gxosatlaswin
"""

from __future__ import annotations

import argparse
import glob
import json
import os
import random
from collections import Counter, defaultdict

KAGGLE = os.path.expanduser("~/nightfoll-data/kaggle")
IMAGES = os.path.expanduser("~/nightfoll-data/kaggle_images")  # images fetched by name from kernel outputs: IMAGES/<job>/<job>/images/..
BOX_ALIAS = {"guiset": "guiset", "guirilla": "guirilla", "guirilla_train": "guirilla"}  # job -> job folder name in the box listing
GATED = {"uground": "~/nightfoll-data/gated/uground", "screenref": "~/nightfoll-data/gated/screenref"}


def job_dir(job: str) -> str | None:
    if job in GATED:
        return os.path.expanduser(GATED[job])
    if os.path.isdir(os.path.join(IMAGES, job, job)):
        return os.path.join(IMAGES, job, job)
    hits = glob.glob(os.path.join(KAGGLE, "nfdata_*", job))
    return hits[0] if len(hits) == 1 else None


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mix", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--n-train", type=int, required=True)
    ap.add_argument("--n-val", type=int, default=300)
    ap.add_argument("--drop", nargs="*", default=["gx_screenref_desktop"])
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--box-listing")
    ap.add_argument("--assume-present", nargs="*", default=[])
    a = ap.parse_args(argv)
    on_box: dict[str, set[str]] = defaultdict(set)
    if a.box_listing:
        for line in open(a.box_listing):
            if " " in line:
                j, rel = line.rstrip("\n").split(" ", 1)
                on_box[j].add(rel)
    mix, out = os.path.expanduser(a.mix), os.path.expanduser(a.out)
    os.makedirs(out, exist_ok=True)
    rng = random.Random(a.seed)
    dirs: dict[str, str | None] = {}

    def load(name: str) -> list[dict]:
        rows = []
        with open(os.path.join(mix, name)) as f:
            for line in f:
                r = json.loads(line)
                if r.get("mix_source") in a.drop:
                    continue
                job = r["image_job"]
                if job not in dirs:
                    dirs[job] = job_dir(job)
                if job in BOX_ALIAS:
                    ok = r["image"] in on_box[BOX_ALIAS[job]]
                    dirs.setdefault(job, "box")
                elif job in a.assume_present:
                    ok = True
                else:
                    ok = bool(dirs[job]) and os.path.exists(os.path.join(dirs[job], r["image"]))
                if ok:
                    rows.append(r)
        return rows

    train, val = load("train.jsonl"), load("val.jsonl")
    rng.shuffle(train)
    rng.shuffle(val)
    train, val = train[: a.n_train], val[: a.n_val]
    files: dict[str, set[str]] = defaultdict(set)
    size = 0
    for rows, name in ((train, "train.jsonl"), (val, "val.jsonl")):
        with open(os.path.join(out, name), "w") as f:
            for r in rows:
                job, rel = r["image_job"], r["image"]
                if rel not in files[job]:
                    files[job].add(rel)
                    p = os.path.join(dirs[job] or "", rel)
                    size += os.path.getsize(p) if os.path.exists(p) else 0
                f.write(json.dumps(dict(r, image=f"{job}/{rel}"), sort_keys=True) + "\n")
    for job, rels in files.items():
        with open(os.path.join(out, f"files_{job}.txt"), "w") as f:
            f.write("".join(p + "\n" for p in sorted(rels)))
    info = {"n_train": len(train), "n_val": len(val), "dropped_sources": a.drop, "images": sum(len(v) for v in files.values()), "bytes": size,
            "by_source_train": dict(Counter(r["mix_source"] for r in train)), "by_platform_train": dict(Counter(r["platform"] for r in train)),
            "over_2mp_train": sum(1 for r in train if r.get("megapixels", 0) > 2.0), "job_dirs": {j: d for j, d in dirs.items() if j in files}}
    json.dump(info, open(os.path.join(out, "subset.json"), "w"), indent=1)
    print(json.dumps({k: v for k, v in info.items() if k != "job_dirs"}))


if __name__ == "__main__":
    main()

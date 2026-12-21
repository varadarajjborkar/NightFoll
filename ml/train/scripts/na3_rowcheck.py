#!/usr/bin/env python3
"""Mac side, CPU only: check that every image the grounder rows of a bundle name will exist on the box.

    python3 -I na3_rowcheck.py --bundle ~/nightfoll-data/stage/na3/bundle/inputs_na3.tar --stage ~/nightfoll-data/stage/na3 --plan B [--no-android]

An image is "<job>/<relative path>" (relative to /workspace/gdata_na) or absolute. It is covered when it is a member of a staged tar (B*, X*, S*, mac*, android),
or it is one of the images the v2 run already put on the box (files_<job>.txt without files_<job>.new.txt of the plan folder), or it is an absolute path (dev slice, held-out
evals, which the box already holds or the bundle ships). Prints counts per job and exits 1 when anything is uncovered. Rows are read straight from the bundle tar.
"""
import argparse
import glob
import json
import os
import tarfile
from collections import Counter


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bundle", required=True)
    ap.add_argument("--stage", required=True)
    ap.add_argument("--plan", default="B")
    ap.add_argument("--no-android", action="store_true")
    a = ap.parse_args()
    stage = os.path.expanduser(a.stage)
    members = set()
    for t in glob.glob(os.path.join(stage, "*.tar")):
        n = os.path.basename(t)
        if n == "android.tar" and a.no_android:
            continue
        if n[0] in "XS" and a.plan == "B":
            continue
        with tarfile.open(t) as tar:
            members |= set(tar.getnames())
    folder = os.path.expanduser(f"~/nightfoll-data/datasets/ground_na_v3_{a.plan}")
    seen = set()
    for f in glob.glob(os.path.join(folder, "files_*.txt")):
        name = os.path.basename(f)[6:-4]
        if name.endswith(".new"):
            continue
        job = name
        allf = {l.strip() for l in open(f) if l.strip()}
        new = {l.strip() for l in open(os.path.join(folder, f"files_{job}.new.txt"))} if os.path.exists(os.path.join(folder, f"files_{job}.new.txt")) else set()
        seen |= {f"{job}/{x}" for x in allf - new}
    rows = Counter()
    miss = Counter()
    ex = {}
    with tarfile.open(os.path.expanduser(a.bundle)) as tar:
        for m in tar.getmembers():
            if not (m.name.startswith("gdata_na/") and m.name.endswith(".jsonl")):
                continue
            for line in tar.extractfile(m):
                if not line.strip():
                    continue
                im = json.loads(line)["image"]
                rows[m.name] += 1
                if os.path.isabs(im) or im in members or im in seen:
                    continue
                miss[im.split("/", 1)[0]] += 1
                ex.setdefault(im.split("/", 1)[0], im)
    print("rows", dict(rows))
    print("uncovered images (rows) per job:", dict(miss), ex)
    print("ROWCHECK", "PASS" if not miss else "FAIL")
    return 1 if miss else 0


if __name__ == "__main__":
    raise SystemExit(main())

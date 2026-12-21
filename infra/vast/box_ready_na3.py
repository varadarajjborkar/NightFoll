#!/usr/bin/env python3
"""Box side (stdlib only): check that every image of the grounder run exists, then write READY.

    python3 box_ready_na3.py /workspace/gdata_na [--write]

Reads train.jsonl, val_v2.jsonl, val_na.jsonl, test_na.jsonl (and test_android.jsonl when present) in the data root. A row image is "<job>/<relative path>" (relative to the root) or absolute (the dev slice).
Prints the number of rows, distinct images and missing images per job; with --write and nothing missing, writes ROOT/READY with the counts. Exit 0 = complete, 1 = missing files.
"""
import json
import os
import sys
from collections import Counter

root = sys.argv[1]
files = ["train.jsonl", "val_v2.jsonl", "val_na.jsonl", "test_na.jsonl"]
if os.path.exists(os.path.join(root, "test_android.jsonl")):
    files.append("test_android.jsonl")  # the Android share (absent when the launch used --no-android)
imgs, rows = set(), 0
for f in files:
    p = os.path.join(root, f)
    if not os.path.exists(p):
        print("MISSING FILE", p)
        sys.exit(1)
    for line in open(p):
        if line.strip():
            rows += 1
            imgs.add(json.loads(line)["image"])
miss = Counter()
ex = {}
for im in imgs:
    q = im if os.path.isabs(im) else os.path.join(root, im)
    if not os.path.exists(q):
        j = im.split("/", 1)[0]
        miss[j] += 1
        ex.setdefault(j, im)
print(f"rows {rows} images {len(imgs)} missing {sum(miss.values())}", dict(miss), ex)
if miss:
    sys.exit(1)
if "--write" in sys.argv:
    open(os.path.join(root, "READY"), "w").write(json.dumps({"rows": rows, "images": len(imgs)}) + "\n")
    print("READY written")

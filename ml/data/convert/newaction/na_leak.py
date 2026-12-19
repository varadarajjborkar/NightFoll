#!/usr/bin/env python3
"""Eval-leak filter for new-action rows: drop rows whose screenshot is within 4 bits (phash) of a ScreenSpot-v2, ScreenSpot-Pro,
UI-Vision, AgentNetBench or OSWorld-G image (eval_hashes.jsonl in --root). Rewrites the rows file in place (the unfiltered file is kept
as <rows>.preleak) and writes <rows stem>.leak.json with the counts.

  na_leak.py --root R --rows OUT/x_na.jsonl --image-root OUT                       images next to the rows
  na_leak.py --root R --rows OUT/agentnet_na.jsonl --image-job agentnet0=/path/a0 --image-job agentnet1=/path/a1 ...
"""
from __future__ import annotations

import argparse
import json
import shutil
from collections import Counter
from multiprocessing import Pool
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from common import LeakGuard, phash_file  # noqa: E402


def work(p: str):
    return p, phash_file(Path(p))


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--rows", type=Path, required=True)
    ap.add_argument("--image-root", type=Path)
    ap.add_argument("--image-job", action="append", default=[], help="job=dir, for rows whose image_job names another folder")
    ap.add_argument("--procs", type=int, default=4)
    a = ap.parse_args()
    roots = dict(x.split("=", 1) for x in a.image_job)
    rows = [json.loads(l) for l in open(a.rows) if l.strip()]

    def path_of(r):
        base = Path(roots[r["image_job"]]) if r["image_job"] in roots else a.image_root
        return str(base / r["image"])

    uniq = sorted({path_of(r) for r in rows})
    print(f"{len(rows)} rows, {len(uniq)} images to hash", flush=True)
    guard = LeakGuard(a.root)
    hashes: dict[str, str | None] = {}
    with Pool(a.procs) as pool:
        for i, (p, h) in enumerate(pool.imap_unordered(work, uniq, chunksize=32), 1):
            hashes[p] = h
            if i % 5000 == 0:
                print(f"{i}/{len(uniq)}", flush=True)
    bad: dict[str, str] = {}
    unreadable = 0
    for p, h in hashes.items():
        if h is None:
            unreadable += 1
            continue
        s = guard.leaks(h)
        if s:
            bad[p] = s
    shutil.copy(a.rows, str(a.rows) + ".preleak")
    kept, dropped = 0, Counter()
    with open(a.rows, "w") as f:
        for r in rows:
            p = path_of(r)
            if p in bad:
                dropped[bad[p]] += 1
                continue
            r["phash"] = hashes.get(p) or ""
            f.write(json.dumps(r, ensure_ascii=False, separators=(",", ":")) + "\n")
            kept += 1
    meta = {"rows_in": len(rows), "rows_kept": kept, "images_hashed": len(uniq), "images_unreadable": unreadable,
            "images_leaking": len(bad), "rows_dropped_by_eval_set": dict(dropped)}
    (a.rows.parent / (a.rows.stem + ".leak.json")).write_text(json.dumps(meta, indent=1) + "\n")
    print(json.dumps(meta))


if __name__ == "__main__":
    main()

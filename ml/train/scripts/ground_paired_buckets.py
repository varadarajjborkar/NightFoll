"""Paired McNemar between two grounding result files, overall and by platform, source and target-size bucket.

python scripts/ground_paired_buckets.py --data ss_v2.jsonl --a ssv2_v2final_2mp.json --b ssv2_new.json --a-name v2final --b-name v2new
Size bucket = bbox area over image area: tiny < 0.001, small < 0.01, medium < 0.05, else large (same cut as ml/data/mix/build_ground_mix.py).
Prints one line per group: accuracy of each side, difference b minus a with a 95 percent bootstrap CI (2000 resamples, seed 1), discordant counts, exact McNemar p.
"""
from __future__ import annotations

import argparse
import json
import math
import random


def mcnemar(a: list[int], b: list[int]) -> tuple[int, int, float]:
    n10 = sum(1 for x, y in zip(a, b) if x and not y)
    n01 = sum(1 for x, y in zip(a, b) if y and not x)
    n = n10 + n01
    if n == 0:
        return n10, n01, 1.0
    k = min(n10, n01)
    return n10, n01, min(1.0, 2 * sum(math.comb(n, i) for i in range(k + 1)) / 2**n)


def bucket(r: dict) -> str:
    x0, y0, x1, y1 = r["bbox"]
    a = max(x1 - x0, 0) * max(y1 - y0, 0) / max(r["width"] * r["height"], 1)
    return "tiny" if a < 0.001 else "small" if a < 0.01 else "medium" if a < 0.05 else "large"


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", required=True)
    ap.add_argument("--a", required=True)
    ap.add_argument("--b", required=True)
    ap.add_argument("--a-name", default="A")
    ap.add_argument("--b-name", default="B")
    a = ap.parse_args(argv)
    meta = {}
    for line in open(a.data):
        r = json.loads(line)
        meta[r["id"]] = r
    ra, rb = ({r["id"]: int(bool(r["hit"])) for r in json.load(open(f))["per_row"]} for f in (a.a, a.b))
    ids_all = [i for i in ra if i in rb and i in meta]
    groups = [("all", lambda m: True)]
    for key in ("platform", "source"):
        for v in sorted({meta[i].get(key, "") for i in ids_all}):
            groups.append((f"{key}={v}", lambda m, key=key, v=v: m.get(key, "") == v))
    for v in ("tiny", "small", "medium", "large"):
        groups.append((f"size={v}", lambda m, v=v: bucket(m) == v))
    for name, f in groups:
        ids = [i for i in ids_all if f(meta[i])]
        if not ids:
            continue
        xs, ys = [ra[i] for i in ids], [rb[i] for i in ids]
        n10, n01, p = mcnemar(xs, ys)
        d = [q - w for w, q in zip(xs, ys)]
        rnd = random.Random(1)
        bs = sorted(sum(rnd.choice(d) for _ in d) / len(d) for _ in range(2000))
        print(f"[{name}] n={len(ids)} {a.a_name}={100*sum(xs)/len(ids):.1f} {a.b_name}={100*sum(ys)/len(ids):.1f} diff={100*sum(d)/len(d):+.1f} "
              f"[{100*bs[50]:+.1f},{100*bs[1949]:+.1f}] {a.a_name}-only={n10} {a.b_name}-only={n01} p={p:.4f}")


if __name__ == "__main__":
    main()

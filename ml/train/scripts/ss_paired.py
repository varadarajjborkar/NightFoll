"""Paired McNemar and bootstrap CI between grounding result files, overall and by platform (and source).

python scripts/ss_paired.py --data ss_v2.jsonl --dir work_ground/results --prefix ssv2 --pair base:chosen --pair base:v1
Result files are <dir>/<prefix>_<arm>.json with per_row [{id, hit}]. A pair x:y reports y minus x.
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


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", required=True)
    ap.add_argument("--dir", required=True)
    ap.add_argument("--prefix", required=True)
    ap.add_argument("--pair", action="append", required=True, help="x:y, reports y minus x")
    a = ap.parse_args(argv)
    meta = {}
    for line in open(a.data):
        r = json.loads(line)
        meta[r["id"]] = r
    groups = ["all"] + sorted({m["platform"] for m in meta.values()}) + sorted({m["source"] for m in meta.values()})
    for pair in a.pair:
        x, y = pair.split(":")
        rx, ry = ({r["id"]: int(bool(r["hit"])) for r in json.load(open(f"{a.dir}/{a.prefix}_{k}.json"))["per_row"]} for k in (x, y))
        for g in groups:
            ids = [i for i in rx if i in ry and (g == "all" or meta[i]["platform"] == g or meta[i]["source"] == g)]
            if not ids:
                continue
            xs, ys = [rx[i] for i in ids], [ry[i] for i in ids]
            n10, n01, p = mcnemar(xs, ys)
            d = [q - w for w, q in zip(xs, ys)]
            rnd = random.Random(1)
            bs = sorted(sum(rnd.choice(d) for _ in d) / len(d) for _ in range(2000))
            print(f"{a.prefix} {y} minus {x} [{g}] n={len(ids)} {x}={100*sum(xs)/len(ids):.1f} {y}={100*sum(ys)/len(ids):.1f} "
                  f"diff={100*sum(d)/len(d):+.1f} [{100*bs[50]:+.1f},{100*bs[1949]:+.1f}] {x}-only={n10} {y}-only={n01} p={p:.4f}")


if __name__ == "__main__":
    main()

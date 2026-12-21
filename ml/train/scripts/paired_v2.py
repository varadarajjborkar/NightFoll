"""Paired McNemar (exact) and bootstrap CI of the difference for two ab_eval result files, per set, for exact and wrong_action.

python scripts/paired_v2.py --a W.json --b V2.json --a-name W --b-name V2 [--set sealed --set heldout ...]
Both files are the output of `nf_train.ab_eval run` (sets -> per_row with id, exact, wrong_action). A row counts as a success when the value is at least 1.
Prints means, discordant counts, the exact two-sided McNemar p and the 95 percent bootstrap CI (2000 resamples, seed 1) of mean(b) - mean(a).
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
    ap.add_argument("--a", required=True)
    ap.add_argument("--b", required=True)
    ap.add_argument("--a-name", default="A")
    ap.add_argument("--b-name", default="B")
    ap.add_argument("--set", action="append")
    a = ap.parse_args(argv)
    ra, rb = json.load(open(a.a))["sets"], json.load(open(a.b))["sets"]
    for s in a.set or sorted(set(ra) & set(rb)):
        if s not in ra or s not in rb:
            print(f"{s}: missing in one file")
            continue
        ma = {r["id"]: r for r in ra[s]["per_row"]}
        mb = {r["id"]: r for r in rb[s]["per_row"]}
        ids = sorted(set(ma) & set(mb))
        for key in ("exact", "wrong_action"):
            xa = [int(ma[i][key] >= 1) for i in ids]
            xb = [int(mb[i][key] >= 1) for i in ids]
            n10, n01, p = mcnemar(xa, xb)
            d = [y - x for x, y in zip(xa, xb)]
            rnd = random.Random(1)
            bs = sorted(sum(rnd.choice(d) for _ in d) / len(d) for _ in range(2000))
            print(f"{s} {key}: n={len(ids)} {a.a_name}={100*sum(xa)/len(ids):.1f} {a.b_name}={100*sum(xb)/len(ids):.1f} diff={100*sum(d)/len(d):+.1f} "
                  f"[{100*bs[50]:+.1f},{100*bs[1949]:+.1f}] {a.a_name}-only={n10} {a.b_name}-only={n01} p={p:.4f}")


if __name__ == "__main__":
    main()

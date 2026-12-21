#!/usr/bin/env python3
"""Paired planner comparison on the planner v3 eval set, per source (CPU only, no GPU).

    python3 na3_paired_plan.py --a W=results/na_v3set_W.json --b V3=results/na_v3set_V3.json --data eval_v3.jsonl [--out report.md]

Inputs are `eval_newaction plan` results (score.per_row holds exact and wrong_action per id). The table has, per source (eval_src of the data rows) and overall: n, exact of A and
of B, difference, rows only A got right, rows only B got right, exact two-sided McNemar p, and the wrong-action rate of both. Overall rows are pooled, so read them next to the
per-source lines.
"""
import argparse
import json
from collections import defaultdict
from math import comb


def mcnemar_p(b: int, c: int) -> float:
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    return min(1.0, 2 * sum(comb(n, i) for i in range(k + 1)) / 2 ** n)


def load(spec: str):
    name, _, path = spec.partition("=")
    res = json.load(open(path))
    return name, {r["id"]: r for r in res["score"]["per_row"]}


def main(argv=None) -> str:
    ap = argparse.ArgumentParser()
    ap.add_argument("--a", required=True)
    ap.add_argument("--b", required=True)
    ap.add_argument("--data", required=True)
    ap.add_argument("--out")
    a = ap.parse_args(argv)
    an, A = load(a.a)
    bn, B = load(a.b)
    src = {}
    for line in open(a.data):
        if line.strip():
            r = json.loads(line)
            src[r["id"]] = r.get("eval_src") or r.get("source", "?")
    groups = defaultdict(list)
    for i in A:
        if i in B and i in src:
            groups[src[i]].append(i)
            groups["ALL"].append(i)
    lines = [f"| source | n | {an} exact | {bn} exact | diff | only {an} | only {bn} | McNemar p | wrong action {an} | wrong action {bn} |", "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for k in sorted(groups, key=lambda x: (x == "ALL", x)):
        ids = groups[k]
        n = len(ids)
        ea = sum(A[i]["exact"] for i in ids)
        eb = sum(B[i]["exact"] for i in ids)
        oa = sum(1 for i in ids if A[i]["exact"] and not B[i]["exact"])
        ob = sum(1 for i in ids if B[i]["exact"] and not A[i]["exact"])
        wa = sum(A[i]["wrong_action"] for i in ids) / n
        wb = sum(B[i]["wrong_action"] for i in ids) / n
        lines.append(f"| {k} | {n} | {100*ea/n:.1f} | {100*eb/n:.1f} | {100*(eb-ea)/n:+.1f} | {oa} | {ob} | {mcnemar_p(oa, ob):.3g} | {100*wa:.1f} | {100*wb:.1f} |")
    text = "\n".join(lines) + "\n"
    print(text)
    if a.out:
        open(a.out, "w").write(text)
    return text


if __name__ == "__main__":
    main()

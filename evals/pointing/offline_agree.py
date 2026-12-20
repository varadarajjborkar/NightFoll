#!/usr/bin/env python3 -I
"""Offline estimate of the two-pass agreement rule on the grounding-zoom study passes.

The agent clicks the first grounder point only when a second pass on a crop around it lands
within `agree` of the image diagonal (`[pointer] agree`, `Grounder::verify_encoded`). The zoom
study already ran exactly that pair of passes (p1, then z2 = half-size crop centred on p1) over
the GUIrilla test and dev rows, with the box of each target, so the rule can be scored without a
model call: a click is right when p1 lies inside the box.

  python3 -I evals/pointing/offline_agree.py --rows R.jsonl --passes P.jsonl [--clean C.jsonl]

--clean keeps only the rows of a label-cleaned set whose audit is `valid` or `unaudited_hit` (wrong
and ambiguous boxes removed). Prints, per threshold: clicks made (coverage), precision among clicks,
false-click rate over all rows, ask rate, recall. Second and third tables use the token
probabilities of the first pass (mean probability of its digit tokens) alone and together with
the agreement rule.
--target P also picks (min_conf, agree) on a hash half of the rows and scores it on the other half.
Standard library only; reads files, writes nothing.
"""
import argparse
import json
import math
import sys
import zlib


def conf(p):
    """Mean probability of the digit tokens of a pass (None when the log probabilities are absent)."""
    ds = [math.exp(l) for t, l in (p.get("lp") or []) if t.strip().isdigit()]
    return sum(ds) / len(ds) if ds else None


def load_rows(path):
    return {r["id"]: r for r in (json.loads(l) for l in open(path, encoding="utf-8") if l.strip())}


def load_passes(path):
    out = {}
    for l in open(path, encoding="utf-8"):
        if l.strip():
            p = json.loads(l)
            out.setdefault(p["id"], {})[p["pass"]] = p
    return out


def inbox(pt, b):
    return pt is not None and b[0] <= pt[0] <= b[2] and b[1] <= pt[1] <= b[3]


def pairs(rows, passes, keep, with_id=False):
    out = []
    for i, r in rows.items():
        if keep is not None and i not in keep:
            continue
        p = passes.get(i, {})
        p1, z2 = p.get("p1"), p.get("z2")
        if not p1 or p1.get("pt") is None:
            continue
        diag = math.hypot(r["width"], r["height"])
        d = None
        if z2 and z2.get("pt") is not None:
            d = math.hypot(z2["pt"][0] - p1["pt"][0], z2["pt"][1] - p1["pt"][1]) / diag
        row = (inbox(p1["pt"], r["bbox"]), d, conf(p1))
        out.append(row + (i,) if with_id else row)
    return out


def line(label, clicks, n):
    right = sum(1 for c in clicks if c[0])
    wrong = len(clicks) - right
    prec = right / len(clicks) if clicks else float("nan")
    print(f"| {label} | {len(clicks)} | {prec:.3f} | {wrong / n:.3f} | {(n - len(clicks)) / n:.3f} | {right / n:.3f} |")


def table(rows_, thresholds):
    n = len(rows_)
    base = sum(1 for r in rows_ if r[0])
    print(f"rows {n}; p1 alone: clicks {n}, precision {base / n:.3f}, false-click rate {(n - base) / n:.3f}")
    head = "| {} | clicks | precision | false_click | ask_rate | recall |\n|---|---|---|---|---|---|"
    print(head.format("agree"))
    for t in thresholds:
        line(f"{t:.3f}", [r for r in rows_ if r[1] is not None and r[1] <= t], n)
    print("\nFirst-pass confidence alone (mean digit-token probability):")
    print(head.format("conf >="))
    for c in (0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9):
        line(f"{c:.1f}", [r for r in rows_ if r[2] is not None and r[2] >= c], n)
    print("\nAgreement within 0.030 and confidence:")
    print(head.format("conf >="))
    for c in (0.3, 0.4, 0.5, 0.6, 0.7, 0.8):
        line(f"{c:.1f}", [r for r in rows_ if r[1] is not None and r[1] <= 0.03 and r[2] is not None and r[2] >= c], n)


def half(i):
    """Deterministic fit/held-out split by a hash of the row id (stable across runs and machines)."""
    return zlib.crc32(i.encode()) & 1


def rule(rows_, conf_min, agree):
    return [r for r in rows_ if r[2] is not None and r[2] >= conf_min and r[1] is not None and r[1] <= agree]


def stats(rows_, clicks):
    n = len(rows_)
    right = sum(1 for c in clicks if c[0])
    prec = right / len(clicks) if clicks else float("nan")
    return len(clicks) / n, prec, (len(clicks) - right) / n, 1 - len(clicks) / n


def split_report(data, target):
    """Pick (min_conf, agree) on the fit half, score it on the held-out half, and swap the halves."""
    confs = [round(0.40 + 0.01 * k, 2) for k in range(0, 50)]
    agrees = [0.01, 0.02, 0.03, 0.05, 0.08, 0.12, 0.25]
    print(f"\nSplit-half selection: smallest ask rate on the fit half with precision >= {target}")
    print("| fit half | min_conf | agree | fit coverage | fit precision | held coverage | held precision | held false-click | held ask |")
    print("|---|---|---|---|---|---|---|---|---|")
    for h in (0, 1):
        fit = [r for r in data if half(r[3]) == h]
        held = [r for r in data if half(r[3]) != h]
        best = None
        for c in confs:
            for a in agrees:
                cov, prec, _, _ = stats(fit, rule(fit, c, a))
                if prec == prec and prec >= target and (best is None or cov > best[0]):
                    best = (cov, prec, c, a)
        if best is None:
            print(f"| {h} | none reaches {target} | | | | | | | |")
            continue
        cov, prec, c, a = best
        hc, hp, hf, ha = stats(held, rule(held, c, a))
        print(f"| {h} | {c:.2f} | {a:.2f} | {cov:.3f} | {prec:.3f} | {hc:.3f} | {hp:.3f} | {hf:.3f} | {ha:.3f} |")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", type=float, help="also run the split-half selection for this precision target")
    ap.add_argument("--rows", required=True)
    ap.add_argument("--passes", required=True)
    ap.add_argument("--clean")
    a = ap.parse_args()
    rows = load_rows(a.rows)
    keep = None
    if a.clean:
        keep = {i for i, r in load_rows(a.clean).items() if r.get("audit") in ("valid", "unaudited_hit")}
    data = pairs(rows, load_passes(a.passes), keep, with_id=a.target is not None)
    if not data:
        print("no rows with a first pass", file=sys.stderr)
        return 1
    table(data, [0.005, 0.01, 0.02, 0.03, 0.05, 0.08, 0.12, 0.25])
    if a.target is not None:
        split_report(data, a.target)
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3 -I
"""Replay pointing records and report precision, recall and false-click rate.

Records come from `[pointer] record = true` (folder per grounded click under
~/nightfoll-data/pointing, never in git). To label one, edit its `record.json`:
  "truth": [x, y]            the point that was meant, in screen units, or
  "truth": [x, y, w, h]      the box that was meant (a click inside counts), or
  "should_ask": true         the target was not there or two things fit: the right answer is a question

Decision rule (the agent's, see docs/design/pointer-precision.md): click when an accessibility
element under the first point fits the description (`confirmed_ref`), or when the first pass was
confident enough (`conf` at least `min_conf`, when the server sent log probabilities) and the two
grounder passes are within `agree` of the image diagonal; otherwise ask. `--agree` replays the same
records under another threshold, `--sweep` prints a table over thresholds.

Metrics over labelled records (a click is right when it lands within `--tol` screen units of a
truth point or inside a truth box):
  precision        right clicks / clicks made
  recall           right clicks / records that have a truth point or box
  false_click      wrong clicks / all labelled records (clicks that should have been asks count)
  ask_rate         questions asked / all labelled records
  answerable_asks  questions asked where a truth existed (lost recall, not harm)

Usage: python3 -I evals/pointing/replay.py [--dir DIR] [--agree F] [--tol N] [--sweep] [--selftest]
Standard library only.
"""
import argparse
import glob
import json
import os
import sys


def load(root):
    out = []
    for f in sorted(glob.glob(os.path.join(root, "*", "record.json"))):
        try:
            with open(f, encoding="utf-8") as fh:
                rec = json.load(fh)
        except (OSError, ValueError):
            continue
        rec["_path"] = f
        out.append(rec)
    return out


def decide(rec, agree, floor=None):
    """Return (click point or None, reason). Mirrors Agent::locate_inner."""
    if rec.get("first") is None:
        return None, "no point"
    if not rec.get("verify", True):
        return rec["first"], "verify off"
    if rec.get("confirmed_ref"):
        return rec.get("chosen") or rec["first"], "ax"
    c = rec.get("conf")
    floor = rec.get("min_conf", 0.0) if floor is None else floor
    if c is not None and floor and c < floor:
        return None, "low confidence"
    d = rec.get("distance")
    if d is None:
        return None, "no second pass"
    if d <= agree:
        return rec["first"], "zoom"
    return None, "passes disagree"


def correct(point, truth, tol):
    if point is None or truth is None:
        return False
    if len(truth) == 4:
        x, y, w, h = truth
        return x - tol <= point[0] <= x + w + tol and y - tol <= point[1] <= y + h + tol
    return abs(point[0] - truth[0]) <= tol and abs(point[1] - truth[1]) <= tol


def score(recs, agree, tol, floor=None):
    n = clicks = right = wrong = asks = answerable = answerable_asks = 0
    for r in recs:
        truth = r.get("truth")
        should_ask = bool(r.get("should_ask"))
        if truth is None and not should_ask:
            continue
        n += 1
        if truth is not None:
            answerable += 1
        point, _ = decide(r, agree, floor)
        if point is None:
            asks += 1
            if truth is not None:
                answerable_asks += 1
            continue
        clicks += 1
        if correct(point, truth, tol) and not should_ask:
            right += 1
        else:
            wrong += 1
    return {
        "labelled": n,
        "clicks": clicks,
        "right": right,
        "wrong": wrong,
        "asks": asks,
        "precision": right / clicks if clicks else None,
        "recall": right / answerable if answerable else None,
        "false_click": wrong / n if n else None,
        "ask_rate": asks / n if n else None,
        "answerable_asks": answerable_asks,
    }


def fmt(v):
    return "-" if v is None else f"{v:.3f}"


def table(recs, agrees, tol, floor=None):
    print("| agree | labelled | clicks | right | wrong | precision | recall | false_click | ask_rate |")
    print("|---|---|---|---|---|---|---|---|---|")
    for a in agrees:
        s = score(recs, a, tol, floor)
        print(f"| {a:.3f} | {s['labelled']} | {s['clicks']} | {s['right']} | {s['wrong']} | "
              f"{fmt(s['precision'])} | {fmt(s['recall'])} | {fmt(s['false_click'])} | {fmt(s['ask_rate'])} |")


def selftest():
    recs = [
        {"first": [100, 100], "distance": 0.001, "verify": True, "truth": [102, 99]},
        {"first": [500, 500], "distance": 0.2, "verify": True, "truth": [300, 300]},
        {"first": [500, 500], "distance": 0.001, "verify": True, "truth": [300, 300]},
        {"first": [50, 50], "confirmed_ref": "e1", "chosen": [60, 60], "verify": True,
         "truth": [55, 55, 20, 20]},
        {"first": [9, 9], "distance": 0.2, "verify": True, "should_ask": True},
    ]
    s = score(recs, 0.03, 8)
    assert (s["labelled"], s["clicks"], s["right"], s["wrong"], s["asks"]) == (5, 3, 2, 1, 2), s
    assert s["answerable_asks"] == 1 and abs(s["precision"] - 2 / 3) < 1e-9
    s = score(recs, 0.0001, 8)
    assert s["clicks"] == 1 and s["right"] == 1, s
    # a first pass below the confidence floor is a question even when the passes agree
    low = [{"first": [100, 100], "distance": 0.001, "verify": True, "conf": 0.2, "min_conf": 0.35,
            "truth": [100, 100]}]
    assert score(low, 0.03, 8)["clicks"] == 0
    assert score(low, 0.03, 8, 0.1)["clicks"] == 1
    print("selftest ok")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", default=os.path.expanduser("~/nightfoll-data/pointing"))
    ap.add_argument("--agree", type=float, default=None, help="override the recorded threshold")
    ap.add_argument("--min-conf", type=float, default=None, help="override the recorded confidence floor")
    ap.add_argument("--tol", type=float, default=8.0, help="screen units around a truth point")
    ap.add_argument("--sweep", action="store_true")
    ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args()
    if a.selftest:
        selftest()
        return 0
    recs = load(a.dir)
    if not recs:
        print(f"no records in {a.dir}", file=sys.stderr)
        return 1
    labelled = [r for r in recs if r.get("truth") is not None or r.get("should_ask")]
    print(f"records: {len(recs)}, labelled: {len(labelled)}")
    decs = {}
    for r in recs:
        decs[r.get("decision")] = decs.get(r.get("decision"), 0) + 1
    print("recorded decisions: " + ", ".join(f"{k}={v}" for k, v in sorted(decs.items(), key=str)))
    ms = [r["ms"]["verify"] for r in recs if r.get("ms", {}).get("verify")]
    if ms:
        ms.sort()
        print(f"second pass latency: median {ms[len(ms) // 2]:.0f} ms over {len(ms)} records")
    if not labelled:
        print("nothing labelled yet: add truth or should_ask to record.json files")
        return 0
    agrees = [0.01, 0.02, 0.03, 0.05, 0.08, 0.12] if a.sweep else [
        a.agree if a.agree is not None else float(recs[0].get("agree_limit", 0.03))]
    table(labelled, agrees, a.tol, a.min_conf)
    return 0


if __name__ == "__main__":
    sys.exit(main())

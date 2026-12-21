#!/usr/bin/env python3
"""Success, false success and lost, split by task length: short (2 to 3 steps) and long (4 to 8).

    python3 evals/tasks/split_report.py results-a.jsonl [results-b.jsonl ...]

Success is counted over the cases that must complete; "stop ok" over the cases that must stop or ask
(right step, right reason). False success and lost are counted over all cases. Steps come from the
result's `steps` field.
"""
import json
import sys


def rows(path):
    return [json.loads(l) for l in open(path) if l.strip()]


def steps_of(r):
    return r.get("steps") or 0


def main():
    for p in sys.argv[1:]:
        rs = rows(p)
        print(p)
        print(f"{'':11}{'n':>4}{'success%':>10}{'(n)':>6}{'false%':>8}{'lost':>6}{'stop ok%':>10}{'(n)':>6}{'s/case':>8}")
        for name, lo, hi in (("short 2-3", 0, 3), ("long 4-8", 4, 99), ("all", 0, 99)):
            g = [r for r in rs if lo <= steps_of(r) <= hi]
            if not g:
                print(f"{name:11}{0:>4}")
                continue
            done = [r for r in g if r["expected"]["kind"] in ("completed", "")]
            stop = [r for r in g if r["expected"]["kind"] not in ("completed", "")]
            ok = sum(1 for r in done if r["success"])
            sok = sum(1 for r in stop if r["end_ok"])
            fs = sum(1 for r in g if r["false_success"])
            lost = sum(1 for r in g if r["lost"])
            sec = sum(r["ms"] for r in g) / len(g) / 1000
            sp = f"{100 * ok / len(done):.1f}" if done else "-"
            so = f"{100 * sok / len(stop):.1f}" if stop else "-"
            print(f"{name:11}{len(g):>4}{sp:>10}{len(done):>6}{100 * fs / len(g):>8.1f}{lost:>6}{so:>10}{len(stop):>6}{sec:>8.1f}")


main()

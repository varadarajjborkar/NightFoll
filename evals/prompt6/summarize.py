"""Summarise result files of run_eval.py: totals, per kind, per split, and the cases that reach the planner.

  python3 -I evals/prompt6/summarize.py base-v3=base-v3.jsonl v6A=v6A.jsonl ...
"""

import collections
import json
import sys


def load(p):
    return {r["id"]: r for r in map(json.loads, open(p))}


def cell(rows):
    c = collections.Counter(r["res"] for r in rows)
    return f"{c['correct']:3}/{len(rows):<3} wrong {c['wrong']:2} asked {c['asked']:2}"


def main():
    runs = [(a.split("=")[0], load(a.split("=")[1])) for a in sys.argv[1:]]
    kinds = sorted({r["kind"] for _, d in runs for r in d.values()})
    print(f"{'variant':<10} {'ALL':<26} " + " ".join(f"{k[:10]:<26}" for k in kinds))
    for name, d in runs:
        rows = list(d.values())
        print(f"{name:<10} {cell(rows):<26} " + " ".join(f"{cell([r for r in rows if r['kind'] == k]):<26}" for k in kinds))
    print()
    for sp in ("dev", "test"):
        print(f"split {sp}: " + "; ".join(f"{n} {cell([r for r in d.values() if r['split'] == sp])}" for n, d in runs))
    ids = [i for i in runs[0][1] if any(d.get(i, {}).get("route") == "planner" for _, d in runs)]
    print(f"\ncases that reach the planner in some run: {len(ids)}")
    for n, d in runs:
        print(f"  {n:<10} {cell([d[i] for i in ids if i in d])}  mean prompt tokens "
              f"{sum((d[i].get('prompt_tokens') or 0) for i in ids if i in d) // max(1, len(ids))}")


main()

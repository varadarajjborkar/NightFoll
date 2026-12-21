#!/usr/bin/env python3
"""Print the multi-step task table.

    python3 evals/tasks/report.py                    # generate cases, run them, print the tables
    python3 evals/tasks/report.py --results out.jsonl  # tables from saved result lines
    python3 evals/tasks/report.py --worst 12           # also list the worst failures

Metrics (reported apart, never merged):
  success      completed, and the mock world shows every expected effect, nothing lost
  false_ok     said done, but the world disagrees (an expected effect is missing or a forbidden
               one happened): the number the user must be able to trust
  lost         a step skipped, merged, repeated or done out of order (split count, event order,
               a send or a typing twice)
  stop_right   cases that must stop (or ask, or be cancelled) that did so at the right step with
               the right reason
  over_ask     asked a question when the task was clear
Targets on the "works" behaviour: success >= 90 %, lost = 0, false_ok <= 1 %.
Run on the mock world with the scripted planner stand-in: floors for the logic, not rates on a
real machine.
"""
import argparse
import collections
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def run_cases(n, seed):
    cases = HERE / "cases.jsonl"
    out = HERE / "results.jsonl"
    subprocess.run([sys.executable, str(HERE / "make_cases.py"), "--n", str(n), "--seed", str(seed), "--out", str(cases)],
                   check=True, stdout=subprocess.DEVNULL)
    subprocess.run(["nice", "-n", "10", "cargo", "run", "-q", "-p", "nf-chains", "--example", "task_eval", "--",
                    str(cases), str(out)], cwd=ROOT / "agent", check=True)
    return out


def pct(a, b):
    return "    -" if b == 0 else f"{100.0 * a / b:5.1f}"


def stats(rows):
    n = len(rows)
    exp_done = [r for r in rows if r["expected"]["kind"] in ("completed", "")]
    exp_stop = [r for r in rows if r["expected"]["kind"] not in ("completed", "")]
    return {
        "n": n,
        "success": pct(sum(r["success"] for r in exp_done), len(exp_done)),
        "false": pct(sum(r["false_success"] for r in rows), n),
        "lost": sum(r["lost"] for r in rows),
        "n_stop": len(exp_stop),
        "stop_right": pct(sum(r["end_ok"] and r["world_ok"] for r in exp_stop), len(exp_stop)),
        "over_ask": sum(r["over_asked"] for r in rows),
        "retry": f"{sum(r['attempts'] - r['steps'] for r in rows) / n:5.2f}" if n else "  -",
    }


def table(title, groups):
    print(f"\n{title}")
    head = f"{'':24}{'n':>5}{'success%':>10}{'false%':>8}{'lost':>6}{'n_stop':>8}{'stop_ok%':>10}{'over_ask':>9}{'extra_runs':>11}"
    print(head)
    for k in sorted(groups):
        s = stats(groups[k])
        print(f"{k:24}{s['n']:>5}{s['success']:>10}{s['false']:>8}{s['lost']:>6}{s['n_stop']:>8}{s['stop_right']:>10}{s['over_ask']:>9}{s['retry']:>11}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--results")
    ap.add_argument("--n", type=int, default=700)
    ap.add_argument("--seed", type=int, default=20261221)
    ap.add_argument("--worst", type=int, default=0)
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    path = pathlib.Path(a.results) if a.results else run_cases(a.n, a.seed)
    rows = [json.loads(l) for l in path.read_text().splitlines() if l.strip()]
    if a.json:
        print(json.dumps(stats(rows)))
        return
    by_tag, by_tpl, by_pert = collections.defaultdict(list), collections.defaultdict(list), collections.defaultdict(list)
    for r in rows:
        by_tag[r["tag"]].append(r)
        by_tpl[r["template"]].append(r)
        for p in r.get("pert") or ["plain"]:
            by_pert[p].append(r)
    table("by machine behaviour (the step that misbehaves)", by_tag)
    table("by template", by_tpl)
    table("by perturbation of the request", by_pert)
    works = by_tag.get("works", [])
    s = stats(works)
    allr = stats(rows)
    print(f"\nall cases: n={allr['n']} success={allr['success']}% false={allr['false']}% lost={allr['lost']} stop_ok={allr['stop_right']}% over_ask={allr['over_ask']}")
    ok = (float(s["success"]) >= 90 if s["success"].strip() != "-" else False) and s["lost"] == 0 and float(s["false"]) <= 1
    print(f"works behaviour: success={s['success']}% lost={s['lost']} false={s['false']}%  targets (90 / 0 / 1): {'MET' if ok else 'NOT MET'}")
    if a.worst:
        bad = [r for r in rows if not (r["success"] or r["end_ok"] and r["world_ok"] and not r["lost"])]
        print(f"\n{len(bad)} cases that went wrong; first {a.worst}:")
        for r in bad[:a.worst]:
            print(f"- {r['id']} [{r['template']}/{r['tag']}] {r['utterance']!r}\n    end={r['end']}@{r['end_at']} expected={r['expected']} missing={r['missing']} forbidden={r['forbidden']} lost={r['lost']} split_ok={r['split_ok']}\n    said={r['said']}")


if __name__ == "__main__":
    main()

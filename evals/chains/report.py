#!/usr/bin/env python3
"""Print the per-action table of the unit-action eval.

    python3 evals/chains/report.py            # generate cases, run the simulator, print the table
    python3 evals/chains/report.py --json     # same, machine-readable
    python3 evals/chains/report.py --results run.jsonl   # table from saved result lines

Columns (success and false-action rates are reported separately, never merged):
  n_ok    cases where the action really happened in the simulated machine
  success share of those the unit reported done (positive evidence read back)
  unknown share of those it could not tell (screen unreadable): a miss, never a success
  blocked share of those it wrongly called failed
  n_bad   cases where it did not happen (no effect, wrong target, unreadable, unsafe dialog)
  false   share of those it still reported done: the false-action rate
  retry   mean runs per case
  recov   dialogs dismissed by the allow-listed recovery
Simulated machine only: these are floors for the logic, not real-Mac rates.
"""
import argparse
import collections
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def run_cases():
    subprocess.run([sys.executable, str(HERE / "make_cases.py")], check=True, stdout=subprocess.DEVNULL)
    cmd = ["nice", "-n", "10", "cargo", "run", "-q", "-p", "nf-chains", "--example", "unit_eval", "--",
           str(HERE / "unit_cases.jsonl")]
    out = subprocess.run(cmd, cwd=ROOT / "agent", check=True, capture_output=True, text=True).stdout
    return [json.loads(line) for line in out.splitlines() if line.strip()]


def run_gate():
    subprocess.run([sys.executable, str(HERE / "make_gate_cases.py")], check=True, stdout=subprocess.DEVNULL)
    cmd = ["nice", "-n", "10", "cargo", "run", "-q", "-p", "nf-chains", "--example", "gate_eval", "--",
           str(HERE / "gate_cases.jsonl")]
    out = subprocess.run(cmd, cwd=ROOT / "agent", check=True, capture_output=True, text=True).stdout
    return [json.loads(line) for line in out.splitlines() if line.strip()]


def suite_rows():
    """Real commands from the command suite (dev and train splits) and the live demo regression."""
    rows = []
    for line in (ROOT / "evals/commands/suite.v1.jsonl").read_text().splitlines():
        r = json.loads(line)
        if r["expect"] == "call" and r["split"] != "test":
            rows.append({"text": r["text"], "label": "command"})
    for line in (ROOT / "evals/live/demo_regression.jsonl").read_text().splitlines():
        r = json.loads(line)
        if any(e not in ("ignored", "reply") for e in r["expect"]):
            rows.append({"text": r["text"], "label": "command"})
    return rows


def gate_suite():
    import tempfile
    rows = suite_rows()
    with tempfile.NamedTemporaryFile("w", suffix=".jsonl", delete=False) as f:
        f.write("".join(json.dumps(r) + "\n" for r in rows))
    cmd = ["nice", "-n", "10", "cargo", "run", "-q", "-p", "nf-chains", "--example", "gate_eval", "--", f.name]
    out = subprocess.run(cmd, cwd=ROOT / "agent", check=True, capture_output=True, text=True).stdout
    res = [json.loads(line) for line in out.splitlines() if line.strip()]
    bad = [r for r in res if r["pred"] == "remark"]
    print(f"  real commands called remarks (dropped!) {len(bad):>4}/{len(res):<4} {pct(len(bad), len(res))}%   (command suite + demo regression)")
    for r in bad[:12]:
        print("    dropped:", r.get("text"))


def gate_table(rows):
    cmd = [r for r in rows if r["label"] == "command"]
    rem = [r for r in rows if r["label"] == "remark"]
    q = [r for r in rows if r["label"] == "question"]
    hit = sum(r["pred"] == "command" for r in cmd)
    print()
    print("command gate (rules only, no log-prob)")
    print(f"  commands passed on       {hit:>3}/{len(cmd):<3} {pct(hit, len(cmd))}%   (a miss does nothing: recoverable)")
    bad = sum(r["pred"] == "command" for r in rem)
    print(f"  remarks acted on (false action) {bad:>3}/{len(rem):<3} {pct(bad, len(rem))}%")
    stopped = sum(r["pred"] == "remark" for r in q)
    print(f"  questions dropped        {stopped:>3}/{len(q):<3} {pct(stopped, len(q))}%")
    gate_suite()


def pct(a, b):
    return "   - " if b == 0 else f"{100.0 * a / b:5.1f}"


def table(rows):
    by = collections.OrderedDict()
    for r in rows:
        by.setdefault(r["kind"], []).append(r)
    stats = []
    for kind, rs in by.items():
        ok = [r for r in rs if r["effect"]]
        bad = [r for r in rs if not r["effect"]]
        stats.append({
            "kind": kind,
            "n_ok": len(ok),
            "success": sum(r["verdict"] == "done" for r in ok),
            "unknown": sum(r["verdict"] == "unknown" for r in ok),
            "blocked": sum(r["verdict"] in ("blocked", "handback") for r in ok),
            "n_bad": len(bad),
            "false": sum(r["verdict"] == "done" for r in bad),
            "attempts": sum(r["attempts"] for r in rs) / len(rs),
            "recovered": sum(r["recovered"] for r in rs),
        })
    return stats


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--results")
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    if a.results:
        rows = [json.loads(line) for line in pathlib.Path(a.results).read_text().splitlines() if line.strip()]
    else:
        rows = run_cases()
    stats = table(rows)
    gate_rows = None if a.results else run_gate()
    if a.json:
        print(json.dumps(stats, indent=1))
        return
    print(f"{'action':<15}{'n_ok':>5}{'success%':>9}{'unknown%':>9}{'blocked%':>9}{'n_bad':>6}{'false%':>8}{'retry':>7}{'recov':>6}")
    tot = collections.Counter()
    for s in stats:
        print(f"{s['kind']:<15}{s['n_ok']:>5}{pct(s['success'], s['n_ok']):>9}{pct(s['unknown'], s['n_ok']):>9}"
              f"{pct(s['blocked'], s['n_ok']):>9}{s['n_bad']:>6}{pct(s['false'], s['n_bad']):>8}"
              f"{s['attempts']:>7.2f}{s['recovered']:>6}")
        for k in ("n_ok", "success", "unknown", "blocked", "n_bad", "false", "recovered"):
            tot[k] += s[k]
    print(f"{'ALL':<15}{tot['n_ok']:>5}{pct(tot['success'], tot['n_ok']):>9}{pct(tot['unknown'], tot['n_ok']):>9}"
          f"{pct(tot['blocked'], tot['n_ok']):>9}{tot['n_bad']:>6}{pct(tot['false'], tot['n_bad']):>8}{'':>7}{tot['recovered']:>6}")
    if gate_rows:
        gate_table(gate_rows)


if __name__ == "__main__":
    main()

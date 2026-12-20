"""Score how well the agent understands OS terms on cases.jsonl (mock executor, real planner).

Each case runs as its own request (`nightfoll-agent --mock --platform P --yes --json run`), so
nothing touches the machine; the planner is the model host of the agent config. A case passes
when the route or first tool is one of `expect` and every key of `args` matches the first call
of that tool ("*x*" means contains x, case-insensitive). Usage:

  python3 -I evals/os_terms/run_os_terms.py --os-knowledge on  --out on.jsonl
  python3 -I evals/os_terms/run_os_terms.py --os-knowledge off --out off.jsonl
  python3 -I evals/os_terms/run_os_terms.py --os-knowledge on --no-fastpath   # planner only
  python3 -I evals/os_terms/run_os_terms.py --fast-only                       # no model needed

`--fast-only` points the planner at a closed port, so only rows the fast path answers pass or
fail on the tool; the rest are counted as "needs planner". Use it for a model-free check.
"""

import argparse
import fnmatch
import json
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def match(want, got):
    if isinstance(want, str) and "*" in want:
        return isinstance(got, str) and fnmatch.fnmatch(got.lower(), want.lower())
    return want == got


def outcome(rep):
    route = rep.get("route")
    calls = rep.get("calls") or []
    if route in ("reply", "error", "refused", "cancelled", "ignored") and not calls:
        return route, calls
    return (calls[0]["tool"] if calls else route), calls


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--agent", default=str(ROOT / "agent/target/release/nightfoll-agent"))
    ap.add_argument("--cases", default=str(HERE / "cases.jsonl"))
    ap.add_argument("--os-knowledge", choices=["on", "off"], default="off")
    ap.add_argument("--no-fastpath", action="store_true", help="always use the planner")
    ap.add_argument("--fast-only", action="store_true", help="no model: planner URL is a closed port")
    ap.add_argument("--platform", choices=["macos", "windows"], help="only this platform")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--out", default="")
    a = ap.parse_args()
    rows = [json.loads(line) for line in open(a.cases) if line.strip()]
    if a.platform:
        rows = [r for r in rows if r["platform"] == a.platform]
    if a.limit:
        rows = rows[: a.limit]
    results = []
    for c in rows:
        cmd = [a.agent, "--mock", "--platform", c["platform"], "--mock-state",
               str(HERE / f"mock_{c['platform']}.json"), "--yes", "--json",
               f"--os-knowledge={'true' if a.os_knowledge == 'on' else 'false'}"]
        if a.no_fastpath:
            cmd.append("--no-fastpath")
        if a.fast_only:
            cmd += ["--planner-url", "http://127.0.0.1:9"]
        cmd += ["run", "--text", c["text"]]
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=120)
        rep = {}
        for line in p.stdout.splitlines():
            try:
                rep = json.loads(line)
            except ValueError:
                continue
        got, calls = outcome(rep)
        planner_used = rep.get("route") != "fast"
        needs_planner = a.fast_only and planner_used
        ok = got in c["expect"]
        if ok and c["args"]:
            first = next((x for x in calls if x["tool"] in c["expect"]), None)
            ok = first is not None and all(match(v, first["args"].get(k)) for k, v in c["args"].items())
        results.append({**{k: c[k] for k in ("id", "platform", "kind", "text", "term")}, "ok": ok and not needs_planner,
                        "skipped": needs_planner, "got": got, "route": rep.get("route"),
                        "planner": planner_used, "calls": [(x["tool"], x["args"]) for x in calls],
                        "reply": rep.get("reply"), "ms": round(rep.get("total_ms", 0))})
        r = results[-1]
        mark = "SKIP" if r["skipped"] else ("PASS" if r["ok"] else "FAIL")
        print(f"{mark} {c['platform'][:3]} {c['kind']:<7} {c['text'][:48]:<48} -> {got}" + ("" if r["ok"] or r["skipped"] else f"  {r['calls']} {r['reply']}"))
    scored = [r for r in results if not r["skipped"]]
    n = len(scored)
    print(f"\n{sum(r['ok'] for r in scored)}/{n} passed" + (f" ({len(results) - n} need the planner)" if a.fast_only else ""))
    for key in ("platform", "kind"):
        by = {}
        for r in scored:
            by.setdefault(r[key], [0, 0])
            by[r[key]][0] += r["ok"]
            by[r[key]][1] += 1
        print("  " + key + ": " + ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in sorted(by.items())))
    fast = [r for r in scored if not r["planner"]]
    print(f"  answered by the fast path: {len(fast)}; by the planner: {n - len(fast)}")
    if a.out:
        with open(a.out, "w") as f:
            for r in results:
                f.write(json.dumps(r) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

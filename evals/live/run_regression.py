"""Score the live NightFoll stack on demo_regression.jsonl.

Each case runs as its own request (`nightfoll-agent --mock --yes --json run`), so the mock executor
is used and nothing touches the machine; the planner and grounder are the real model hosts from the
agent config. A case passes when the route or first tool is one of `expect` and every key in `args`
matches the first call with that tool ("*x*" means contains x, case-insensitive). With
"anywhere": true the expected tool may be at any step of the plan. A case's own "state" is the
mock machine it starts on (turning Wi-Fi off needs a machine with Wi-Fi on). Usage:
  python3 -I evals/live/run_regression.py [--agent PATH] [--out results.jsonl]
"""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def match(want, got):
    if isinstance(want, list):
        return isinstance(got, list) and len(want) == len(got) and all(match(w, g) for w, g in zip(want, got))
    if isinstance(want, str) and want.startswith("*") and want.endswith("*"):
        return isinstance(got, str) and want[1:-1].lower() in got.lower()
    return want == got


def key(c):
    """One name for a key that has two: "esc" is Escape and "enter" is Return on both systems."""
    return "+".join({"esc": "escape", "enter": "return"}.get(k, k) for k in str(c).lower().split("+"))


def same_arg(k, want, got):
    return match(want, got) or (k == "chord" and isinstance(want, str) and got is not None and key(want) == key(got))


def outcome(rep):
    """Return (got, calls); got is a string even when the run printed no report."""
    route = rep.get("route")
    calls = rep.get("calls") or []
    if route == "ignored":
        return "ignored", calls
    if route in ("reply", "error", "refused", "cancelled") and not calls:
        return route, calls
    return (calls[0]["tool"] if calls else route) or "none", calls


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--agent", default=str(ROOT / "agent/target/release/nightfoll-agent"))
    ap.add_argument("--cases", default=str(HERE / "demo_regression.jsonl"))
    ap.add_argument("--out", default="")
    ap.add_argument("--mock-state", default="", help="MockState JSON for the mock machine (a screen to read)")
    a = ap.parse_args()
    rows = [json.loads(line) for line in open(a.cases) if line.strip()]
    passed, results = 0, []
    for c in rows:
        with tempfile.NamedTemporaryFile("w", suffix=".json") as f:
            state = a.mock_state
            if c.get("state"):
                base = json.loads(Path(state).read_text()) if state else {}
                json.dump({**base, **c["state"]}, f)
                f.flush()
                state = f.name
            extra = ["--mock-state", state] if state else []
            p = subprocess.run([a.agent, "--mock", *extra, "--yes", "--json", "run", "--text", c["text"]],
                               capture_output=True, text=True, timeout=120)
        rep = {}
        for line in p.stdout.splitlines():
            try:
                rep = json.loads(line)
            except ValueError:
                continue
        got, calls = outcome(rep)
        ok = got in c["expect"]
        # "anywhere": a multi-step plan passes when an expected tool appears at any step
        # ("focus Chrome, open reddit in Chrome, quit Safari" is right in any order).
        if not ok and c.get("anywhere"):
            ok = any(x["tool"] in c["expect"] for x in calls)
        if ok and c["args"]:
            first = next((x for x in calls if x["tool"] in c["expect"]), None)
            ok = first is not None and all(same_arg(k, v, first["args"].get(k)) for k, v in c["args"].items())
        passed += ok
        r = {"source": c["source"], "text": c["text"], "ok": ok, "got": got,
             "calls": [(x["tool"], x["args"]) for x in calls], "reply": rep.get("reply"),
             "ms": round(rep.get("total_ms", 0))}
        results.append(r)
        mark = "PASS" if ok else "FAIL"
        print(f"{mark} {str(got):<26} {c['text'][:60]}" + ("" if ok else f"  calls={r['calls']} reply={r['reply']}"))
    by = {}
    for r in results:
        by.setdefault(r["source"], [0, 0])
        by[r["source"]][0] += r["ok"]
        by[r["source"]][1] += 1
    print(f"\n{passed}/{len(rows)} passed; " + ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in by.items()))
    if a.out:
        with open(a.out, "w") as f:
            for r in results:
                f.write(json.dumps(r) + "\n")
    return 0 if passed == len(rows) else 1


if __name__ == "__main__":
    sys.exit(main())

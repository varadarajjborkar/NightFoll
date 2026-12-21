"""Planner score on the live demo regression cases (evals/live/demo_regression.jsonl), offline on the box, planner only.

The live run (evals/live/run_regression.py) drives the whole agent; this module feeds the same utterances to the planner adapter with the macOS system prompt and the
full tool catalogue and applies the same pass rule to the model's first tool call: the tool is in `expect` and every key of `args` matches ("*x*" = contains x,
case-insensitive, other values equal; with "anywhere" the tool may be at any step). `reply` in `expect` means a text answer (no tool call) also passes; a case that
expects only `ignored` (fillers the agent drops before the planner) passes when the planner makes no tool call. Fillers are reported apart from the 42 actionable cases.

    python -m nf_train.eval_regress run --base LoyalAI/Underdog-Poodle-4B --adapter A --cases demo_regression.jsonl --out W.json
    python -m nf_train.eval_regress compare --arm W=W.json --arm V2=V2.json --arm V3=V3.json --out regress_compare.md
"""

from __future__ import annotations

import argparse
import json
import os
import random
from typing import Any

from .toolcalls import parse_tool_calls


def _match(want: Any, got: Any) -> bool:
    if isinstance(want, str) and want.startswith("*") and want.endswith("*"):
        return isinstance(got, str) and want[1:-1].lower() in got.lower()
    return want == got


def score_case(output: str, case: dict[str, Any]) -> dict[str, Any]:
    calls = parse_tool_calls(output)
    expect = case["expect"]
    tools = [e for e in expect if e not in ("ignored", "reply")]
    args = case.get("args") or {}
    names = [c.name for c in calls]
    if not calls:
        ok = "reply" in expect or "ignored" in expect
        return {"pass": ok, "first": None, "calls": 0}
    pool = calls if case.get("anywhere") else calls[:1]
    ok = any(c.name in tools and all(_match(v, c.arguments.get(k)) for k, v in args.items()) for c in pool)
    return {"pass": ok, "first": names[0], "calls": len(calls)}


def case_rows(cases: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return [{"id": f"regress-{i:02d}", "source": "nightfoll-regress", "split": "test", "platform": "macos", "context": {}, "tools": "nightfoll",
             "messages": [{"role": "user", "content": c["text"]}], "target": {"kind": "calls", "calls": []}} for i, c in enumerate(cases)]


def run(a) -> None:
    from .common import set_seed
    from .data_plan import render_sft
    from .generate import generate_batch, load_for_eval

    cases = [json.loads(line) for line in open(os.path.expanduser(a.cases)) if line.strip()]
    rows = case_rows(cases)
    set_seed(0)
    model, proc = load_for_eval(a.base, a.adapter, a.dtype)
    tok = proc.tokenizer if hasattr(proc, "tokenizer") else proc
    per = []
    for i in range(0, len(rows), a.batch_size):
        chunk = rows[i:i + a.batch_size]
        prompts = [render_sft(tok, r, random.Random(f"0:{r['id']}"), 1.0)[0] for r in chunk]
        outs = generate_batch(model, proc, prompts, None, 160)
        for r, o, c in zip(chunk, outs, cases[i:i + a.batch_size]):
            per.append({"id": r["id"], "text": c["text"], "expect": c["expect"], "filler": c["expect"] == ["ignored"], **score_case(o, c), "output": o[:400]})
    act = [p for p in per if not p["filler"]]
    res = {"base": a.base, "adapter": a.adapter, "n": len(per), "actionable_n": len(act), "actionable_pass": sum(p["pass"] for p in act),
           "filler_n": len(per) - len(act), "filler_pass": sum(p["pass"] for p in per if p["filler"]), "per_row": per}
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    json.dump(res, open(a.out, "w"), indent=1)
    print(json.dumps({k: v for k, v in res.items() if k != "per_row"}))


def compare(a) -> None:
    arms = {n: json.load(open(p)) for n, p in (s.split("=", 1) for s in a.arm)}
    names = list(arms)
    lines = ["# Live regression cases, planner only", "", "| arm | actionable pass | filler (no call) pass |", "|---|---|---|"]
    for n, r in arms.items():
        lines.append(f"| {n} | {r['actionable_pass']}/{r['actionable_n']} | {r['filler_pass']}/{r['filler_n']} |")
    base = arms[names[0]]["per_row"]
    lines += ["", "Cases where the arms differ (P = pass, - = fail):", "", "| case | " + " | ".join(names) + " |", "|---|" + "---|" * len(names)]
    for i, row in enumerate(base):
        marks = [("P" if arms[n]["per_row"][i]["pass"] else "-") for n in names]
        if len(set(marks)) > 1:
            lines.append(f"| {row['text'][:70]} | " + " | ".join(marks) + " |")
    open(a.out, "w").write("\n".join(lines) + "\n")
    print("\n".join(lines))


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--base", required=True)
    r.add_argument("--adapter")
    r.add_argument("--cases", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--dtype", default="bfloat16")
    r.add_argument("--batch-size", type=int, default=8)
    c = sub.add_parser("compare")
    c.add_argument("--arm", action="append", required=True, help="NAME=result.json, first is the reference")
    c.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    run(a) if a.cmd == "run" else compare(a)


if __name__ == "__main__":
    main()

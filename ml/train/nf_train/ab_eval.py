"""A/B evaluation of planner arms (0 untouched Poodle-4B, A public data + templates, B arm A + teacher data).

    # score one arm on every unseen set (writes ARM.json with per-row scores)
    python -m nf_train.ab_eval run --arm A --base LoyalAI/Underdog-Poodle-4B --adapter runs/armA/adapter \
        --set sealed=ab/sealed_test.jsonl --set heldout=ab/heldout_phrasing.jsonl --set dev=ab/dev.jsonl --out ab_results/A.json
    # compare, write the table and the decision
    python -m nf_train.ab_eval compare --a ab_results/A.json --b ab_results/B.json [--zero ab_results/0.json] --out ab_results/decision.md

Metrics per set (95 percent bootstrap CIs over rows, 2000 resamples, fixed seed): exact match, tool accuracy (right tool names in
order, over call rows), argument accuracy (exact given the right tools), clarify rate, no-tool rate, wrong-action rate (acting when
the right behaviour was not to act, or calling something else). Exact match is also broken down by tool family (`domain`).

Decision rule (fixed in advance): choose B only if on the sealed test B's exact-match CI lies strictly above A's (no overlap) AND B's
wrong-action rate is not higher than A's. Otherwise choose A, the simpler recipe. The held-out phrasing set (written without the
teacher) is reported next to it; a B win on sealed that does not hold there is flagged as a possible style effect.
"""

from __future__ import annotations

import argparse
import json
import os
import random
from collections import defaultdict
from typing import Any

B_RESAMPLES = 2000


def _mean(xs: list[float]) -> float:
    return sum(xs) / len(xs) if xs else float("nan")


def bootstrap_ci(xs: list[float], seed: int = 0, n: int = B_RESAMPLES) -> tuple[float, float]:
    if not xs:
        return (float("nan"), float("nan"))
    rng = random.Random(seed)
    m = len(xs)
    means = sorted(sum(xs[rng.randrange(m)] for _ in range(m)) / m for _ in range(n))
    return means[int(0.025 * n)], means[int(0.975 * n) - 1]


def metric_lists(per_row: list[dict[str, Any]]) -> dict[str, list[float]]:
    calls = [r for r in per_row if r["kind"] == "calls"]
    return {
        "exact": [r["exact"] for r in per_row],
        "tool_acc": [r["name_ok"] for r in calls],
        "arg_acc": [r["exact"] for r in calls if r["name_ok"] >= 1],
        "clarify_ok": [r["exact"] for r in per_row if r["kind"] == "clarify"],
        "no_tool_ok": [r["exact"] for r in per_row if r["kind"] == "no_tool"],
        "wrong_action": [r["wrong_action"] for r in per_row],
    }


def summarize_set(per_row: list[dict[str, Any]], seed: int = 0) -> dict[str, Any]:
    out: dict[str, Any] = {"n": len(per_row)}
    for k, xs in metric_lists(per_row).items():
        lo, hi = bootstrap_ci(xs, seed)
        out[k] = {"value": _mean(xs), "ci95": [lo, hi], "n": len(xs)}
    fam: dict[str, list[float]] = defaultdict(list)
    for r in per_row:
        fam[r["domain"]].append(r["exact"])
    out["by_family"] = {k: {"exact": _mean(v), "n": len(v)} for k, v in sorted(fam.items())}
    return out


def paired_diff_ci(a_rows: list[dict], b_rows: list[dict], key: str = "exact", seed: int = 1) -> tuple[float, float, float]:
    """Paired bootstrap of mean(B) - mean(A) over rows present in both arms."""
    am = {r["id"]: r[key] for r in a_rows}
    d = [r[key] - am[r["id"]] for r in b_rows if r["id"] in am]
    lo, hi = bootstrap_ci(d, seed)
    return _mean(d), lo, hi


def decide(res_a: dict[str, Any], res_b: dict[str, Any]) -> dict[str, Any]:
    """Apply the fixed rule to results of the form {'sets': {name: {'per_row': [...], 'summary': {...}}}}."""
    sa, sb = res_a["sets"]["sealed"]["summary"], res_b["sets"]["sealed"]["summary"]
    exact_a, exact_b = sa["exact"], sb["exact"]
    separated = exact_b["ci95"][0] > exact_a["ci95"][1]
    wrong_ok = sb["wrong_action"]["value"] <= sa["wrong_action"]["value"]
    pick = "B" if (separated and wrong_ok) else "A"
    diff = paired_diff_ci(res_a["sets"]["sealed"]["per_row"], res_b["sets"]["sealed"]["per_row"])
    note = ""
    if "heldout" in res_a["sets"] and "heldout" in res_b["sets"]:
        ha, hb = res_a["sets"]["heldout"]["summary"]["exact"], res_b["sets"]["heldout"]["summary"]["exact"]
        if pick == "B" and hb["value"] < ha["value"]:
            note = "B wins sealed but not on the held-out phrasing set: possible style effect, review before shipping"
    return {"pick": pick, "ci_separated": bool(separated), "wrong_action_not_higher": bool(wrong_ok),
            "sealed_exact": {"A": exact_a["value"], "B": exact_b["value"]},
            "sealed_paired_diff_B_minus_A": {"mean": diff[0], "ci95": [diff[1], diff[2]]}, "note": note}


def run_arm(arm: str, base: str, adapter: str | None, sets: dict[str, str], out: str, limit: int = 0, batch_size: int = 8, dtype: str = "bfloat16") -> dict[str, Any]:
    from .common import read_jsonl, set_seed
    from .eval_plan import evaluate
    from .generate import load_for_eval

    set_seed(0)
    model, proc = load_for_eval(base, adapter, dtype)
    res: dict[str, Any] = {"arm": arm, "base": base, "adapter": adapter, "sets": {}}
    for name, path in sets.items():
        rows = list(read_jsonl(os.path.expanduser(path)))
        rows = rows[:limit] if limit else rows
        r = evaluate(model, proc, rows, batch_size=batch_size, full_tools_prob=1.0)
        res["sets"][name] = {"per_row": r["per_row"], "summary": summarize_set(r["per_row"]), "failures": r["failures"][:10]}
        print(name, json.dumps({k: res["sets"][name]["summary"][k]["value"] for k in ("exact", "tool_acc", "wrong_action")}))
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with open(out, "w") as f:
        json.dump(res, f)
    return res


def rescore(res: dict[str, Any], sets: dict[str, str]) -> dict[str, Any]:
    """Re-score saved per-row outputs (results written since `output` was stored in per_row) with the current scorer; no generation."""
    from .common import read_jsonl
    from .rewards import score_planner
    from .toolcalls import tool_index

    idx = tool_index()
    out = dict(res)
    out["sets"] = {}
    for name, st in res["sets"].items():
        gold = {r["id"]: r for r in read_jsonl(os.path.expanduser(sets[name]))}
        per_row = []
        for r in st["per_row"]:
            if "output" not in r:
                raise ValueError(f"{name}/{r['id']}: no saved output; this result predates output saving and must be regenerated")
            per_row.append({**r, **score_planner(r["output"], gold[r["id"]]["target"], idx)})
        out["sets"][name] = {**st, "per_row": per_row, "summary": summarize_set(per_row)}
    return out


def _fmt(m: dict[str, Any]) -> str:
    return f"{100 * m['value']:.1f} [{100 * m['ci95'][0]:.1f}, {100 * m['ci95'][1]:.1f}]" if m["n"] else "n/a"


def report(arms: dict[str, dict[str, Any]], decision: dict[str, Any]) -> str:
    lines = ["# Planner A/B result", "", f"Decision: **{decision['pick']}**  (rule: B only if its sealed exact-match CI lies above A's and wrong-action is not higher)", ""]
    lines += [f"- sealed exact: A {100 * decision['sealed_exact']['A']:.1f}, B {100 * decision['sealed_exact']['B']:.1f}; paired B minus A "
              f"{100 * decision['sealed_paired_diff_B_minus_A']['mean']:.1f} [{100 * decision['sealed_paired_diff_B_minus_A']['ci95'][0]:.1f}, "
              f"{100 * decision['sealed_paired_diff_B_minus_A']['ci95'][1]:.1f}]",
              f"- CI separated: {decision['ci_separated']}; wrong-action not higher: {decision['wrong_action_not_higher']}"]
    if decision["note"]:
        lines.append(f"- NOTE: {decision['note']}")
    for setname in next(iter(arms.values()))["sets"]:
        lines += ["", f"## {setname}", "", "| arm | n | exact | tool acc | arg acc | clarify | no-tool | wrong action |", "|---|---|---|---|---|---|---|---|"]
        for arm, res in arms.items():
            s = res["sets"][setname]["summary"]
            lines.append(f"| {arm} | {s['n']} | " + " | ".join(_fmt(s[k]) for k in ("exact", "tool_acc", "arg_acc", "clarify_ok", "no_tool_ok", "wrong_action")) + " |")
        fams = sorted({f for res in arms.values() for f in res["sets"][setname]["summary"]["by_family"]})
        lines += ["", "| tool family | n | " + " | ".join(arms) + " |", "|---|---|" + "---|" * len(arms)]
        for f in fams:
            n = max(res["sets"][setname]["summary"]["by_family"].get(f, {"n": 0})["n"] for res in arms.values())
            cells = [f"{100 * res['sets'][setname]['summary']['by_family'][f]['exact']:.0f}" if f in res["sets"][setname]["summary"]["by_family"] else "-" for res in arms.values()]
            lines.append(f"| {f} | {n} | " + " | ".join(cells) + " |")
    return "\n".join(lines) + "\n"


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--arm", required=True)
    r.add_argument("--base", required=True)
    r.add_argument("--adapter")
    r.add_argument("--set", action="append", required=True, help="name=path.jsonl, repeat")
    r.add_argument("--out", required=True)
    r.add_argument("--limit", type=int, default=0)
    r.add_argument("--dtype", default="bfloat16", choices=["bfloat16", "float16", "float32"])
    r.add_argument("--batch-size", type=int, default=8)
    c = sub.add_parser("compare")
    c.add_argument("--a", required=True)
    c.add_argument("--b", required=True)
    c.add_argument("--zero")
    c.add_argument("--out", required=True)
    q = sub.add_parser("rescore", help="re-score a results json whose per_row rows carry `output`")
    q.add_argument("--results", required=True)
    q.add_argument("--set", action="append", required=True, help="name=path.jsonl, repeat")
    q.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    if a.cmd == "rescore":
        res = rescore(json.load(open(a.results)), dict(s.split("=", 1) for s in a.set))
        with open(a.out, "w") as f:
            json.dump(res, f)
        for n, st in res["sets"].items():
            print(n, json.dumps({k: st["summary"][k]["value"] for k in ("exact", "tool_acc", "wrong_action")}))
        return
    if a.cmd == "run":
        run_arm(a.arm, a.base, a.adapter, dict(s.split("=", 1) for s in a.set), a.out, a.limit, a.batch_size, a.dtype)
        return
    res = {"A": json.load(open(a.a)), "B": json.load(open(a.b))}
    if a.zero:
        res = {"0": json.load(open(a.zero)), **res}
    d = decide(res["A"], res["B"])
    text = report(res, d)
    with open(a.out, "w") as f:
        f.write(text)
    with open(os.path.splitext(a.out)[0] + ".json", "w") as f:
        json.dump(d, f, indent=1)
    print(text)


if __name__ == "__main__":
    main()

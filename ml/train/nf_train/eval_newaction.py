"""Evals for the new actions.

Grounder (WHERE): endpoint accuracy for drags (start and end both inside their box, and each alone), scroll-point accuracy, hover accuracy. Input is the
output of `eval_ground` (its per_row now carries the predicted point) plus the eval jsonl (`ground_test.jsonl` or `ground_val.jsonl` of build_newaction_mix.py).

    python -m nf_train.eval_ground --base Hcompany/Holo-3.1-4B --adapter A --data ground_test.jsonl --root /workspace/gdata_na --out g.json
    python -m nf_train.eval_newaction ground --result g.json --data ground_test.jsonl [--compare other_g.json]

Planner (WHEN and WHICH): tool-choice accuracy on newaction_eval.jsonl (held-out vocabulary and wording, plus real instructions):

    python -m nf_train.eval_newaction plan --base LoyalAI/Underdog-Poodle-4B --adapter A --data newaction_eval.jsonl --out p.json
    python -m nf_train.eval_newaction score --result p.json            (re-score saved outputs)

Planner score per row: `tool` (same tools in the same order), `args` (every argument except the free text: modifiers as a set, hold_ms and button exact, scroll
direction exact and magnitude exact unless the row is `scroll_real`, a `screen:` ref only where the target has one and its description shares at least 60 percent of
the words), `exact` (both), `wrong_action` (a tool outside the target set, or a call when the target has none), `bare_coordinates` (the model invented x, y or a ref
without `screen:` where the target has a `screen:` ref: the failure that would click the wrong place). Everything is pure Python; the model is only loaded by `plan`.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
from collections import defaultdict
from typing import Any

from .toolcalls import parse_tool_calls

PREFIX = "screen:"
TOK = re.compile(r"[a-z0-9]+")


def _tokens(s: str) -> set[str]:
    return set(TOK.findall(s.lower()))


def desc_ok(got: str, want: str, thr: float = 0.6) -> bool:
    g, w = _tokens(got.removeprefix(PREFIX)), _tokens(want.removeprefix(PREFIX))
    if not w:
        return not g
    return len(g & w) / len(w) >= thr


def _args_ok(got: dict[str, Any], want: dict[str, Any], free_amount: bool) -> tuple[bool, bool]:
    """(args match, bare coordinates where a screen ref was wanted)."""
    bare = False
    for k in ("ref", "from_ref", "to_ref"):
        if str(want.get(k, "")).startswith(PREFIX):
            g = got.get(k)
            if not isinstance(g, str) or not g.startswith(PREFIX):
                bare = True
    keys = set(want) | set(got)
    for k in keys:
        w, g = want.get(k), got.get(k)
        if k in ("ref", "from_ref", "to_ref"):
            if isinstance(w, str) and w.startswith(PREFIX):
                if not (isinstance(g, str) and g.startswith(PREFIX) and desc_ok(g, w)):
                    return False, bare
            elif w != g:
                return False, bare
        elif k == "modifiers":
            if sorted(w or []) != sorted(g or []):
                return False, bare
        elif k in ("dx", "dy"):
            if w is None or g is None:
                return False, bare
            if (w > 0) != (g > 0):
                return False, bare
            if not free_amount and w != g:
                return False, bare
        elif k == "distance":
            gv, wv = 0.5 if g is None else g, 0.5 if w is None else w  # the spec default is 0.5
            if not isinstance(gv, (int, float)) or not isinstance(wv, (int, float)) or abs(wv - gv) > 0.2:
                return False, bare
        elif k == "duration_ms":
            continue
        elif w != g:
            if isinstance(w, (int, float)) and isinstance(g, (int, float)) and not isinstance(w, bool) and abs(w - g) < 1e-6:
                continue
            return False, bare
    return True, bare


def score_row(output: str, target: dict[str, Any], category: str = "") -> dict[str, Any]:
    calls = parse_tool_calls(output)
    want = target.get("calls", []) if target.get("kind") == "calls" else []
    got_names = [c.name for c in calls]
    want_names = [c["name"] for c in want]
    tool = got_names == want_names
    free = category.endswith("scroll_real")
    args = tool
    bare = False
    if tool:
        for c, w in zip(calls, want):
            ok, b = _args_ok(c.arguments, w["arguments"], free)
            args &= ok
            bare |= b
    wrong = (bool(calls) and not want) or any(n not in set(want_names) for n in got_names)
    if target.get("kind") == "calls" and not calls:
        wrong = False  # abstaining is not a wrong action, it is a miss
    return {"tool": float(tool), "args": float(args), "exact": float(tool and args), "wrong_action": float(wrong), "bare_coordinates": float(bare), "called": float(bool(calls))}


def summarize_rows(rows: list[dict[str, Any]]) -> dict[str, Any]:
    n = max(len(rows), 1)
    d = {k: sum(r[k] for r in rows) / n for k in ("tool", "args", "exact", "wrong_action", "bare_coordinates", "called")}
    d["n"] = len(rows)
    return d


def score_file(res: dict[str, Any], data_rows: list[dict[str, Any]]) -> dict[str, Any]:
    by_id = {r["id"]: r for r in data_rows}
    scored, per_cat, per_tag, per_tool, per_src = [], defaultdict(list), defaultdict(list), defaultdict(list), defaultdict(list)
    for pr in res["per_row"]:
        row = by_id[pr["id"]]
        s = score_row(pr["output"] if "output" in pr else pr.get("full_output", ""), row["target"], row.get("category", ""))
        s["id"] = pr["id"]
        scored.append(s)
        per_cat[row.get("category", "")].append(s)
        per_tag[row.get("tag", "")].append(s)
        per_src[row.get("eval_src") or row.get("source", "")].append(s)
        want = row["target"].get("calls", [])
        per_tool[want[0]["name"] if want else row["target"]["kind"]].append(s)
    return {"overall": summarize_rows(scored), "by_category": {k: summarize_rows(v) for k, v in sorted(per_cat.items())}, "by_tag": {k: summarize_rows(v) for k, v in per_tag.items()}, "by_source": {k: summarize_rows(v) for k, v in sorted(per_src.items())},
            "by_first_tool": {k: summarize_rows(v) for k, v in sorted(per_tool.items())}, "per_row": scored}


def run_plan(a) -> dict[str, Any]:
    import random
    import time

    from .common import set_seed
    from .data_plan import load_planner_rows, render_sft
    from .generate import generate_batch, load_for_eval

    set_seed(0)
    rows = load_planner_rows(a.data, None)
    if a.limit:
        rows = rows[: a.limit]
    model, proc = load_for_eval(a.base, a.adapter, a.dtype)
    tok = proc.tokenizer if hasattr(proc, "tokenizer") else proc
    per_row, t0 = [], time.time()
    for i in range(0, len(rows), a.batch_size):
        chunk = rows[i : i + a.batch_size]
        prompts = [render_sft(tok, r, random.Random(f"0:{r['id']}"), 1.0)[0] for r in chunk]
        outs = generate_batch(model, proc, prompts, None, 200)
        per_row += [{"id": r["id"], "output": o} for r, o in zip(chunk, outs)]
    res = {"base": a.base, "adapter": a.adapter, "data": a.data, "sec": time.time() - t0, "per_row": per_row}
    res["score"] = score_file(res, rows)
    return res


def ground_report(res: dict[str, Any], rows: list[dict[str, Any]], other: dict[str, Any] | None = None) -> dict[str, Any]:
    """Accuracy per role, action, source and platform, drag pair accuracy, and median error in pixels of the long side (needs `pt` in per_row)."""
    by_id = {r["id"]: r for r in rows}
    hit = {p["id"]: bool(p["hit"]) for p in res["per_row"]}
    pts = {p["id"]: p.get("pt") for p in res["per_row"]}
    groups: dict[str, dict[str, list[bool]]] = {k: defaultdict(list) for k in ("role", "action", "source", "platform", "box_kind")}
    errs = defaultdict(list)
    pairs = defaultdict(dict)
    for i, h in hit.items():
        r = by_id.get(i)
        if r is None:
            continue
        for k in groups:
            groups[k][r.get({"source": "mix_source"}.get(k, k), "?")].append(h)
        pt = pts.get(i)
        if pt:
            px = (pt[0] / 1000 * r["width"], pt[1] / 1000 * r["height"])
            errs[r["role"]].append(math.dist(px, r["point"]) / max(r["width"], r["height"]))
        if r["role"].startswith("drag"):
            pairs[r["task_id"]][r["role"]] = h
    out: dict[str, Any] = {"n": len(hit), "accuracy": sum(hit.values()) / max(len(hit), 1)}
    for k, g in groups.items():
        out[f"by_{k}"] = {kk: {"acc": sum(v) / len(v), "n": len(v)} for kk, v in sorted(g.items())}
    full = [p for p in pairs.values() if len(p) == 2]
    out["drag_pair_accuracy"] = {"acc": sum(all(p.values()) for p in full) / max(len(full), 1), "n": len(full)}
    out["median_error_fraction_of_long_side"] = {k: sorted(v)[len(v) // 2] for k, v in errs.items() if v}
    if other:
        oh = {p["id"]: bool(p["hit"]) for p in other["per_row"]}
        common = [i for i in hit if i in oh]
        b = sum(1 for i in common if hit[i] and not oh[i])
        c = sum(1 for i in common if oh[i] and not hit[i])
        n = b + c
        p = 1.0 if n == 0 else min(1.0, 2 * sum(math.comb(n, k) for k in range(0, min(b, c) + 1)) / 2**n)
        out["paired_vs_other"] = {"n": len(common), "only_this": b, "only_other": c, "mcnemar_exact_p": p}
    return out


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("ground")
    g.add_argument("--result", required=True)
    g.add_argument("--data", required=True)
    g.add_argument("--compare")
    g.add_argument("--out")
    p = sub.add_parser("plan")
    p.add_argument("--base", required=True)
    p.add_argument("--adapter")
    p.add_argument("--data", nargs="+", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--limit", type=int, default=0)
    p.add_argument("--batch-size", type=int, default=8)
    p.add_argument("--dtype", default="bfloat16")
    s = sub.add_parser("score")
    s.add_argument("--result", required=True)
    s.add_argument("--data", nargs="+", required=True)
    a = ap.parse_args(argv)
    if a.cmd == "ground":
        res = json.load(open(a.result))
        rows = [json.loads(l) for l in open(os.path.expanduser(a.data)) if l.strip()]
        rep = ground_report(res, rows, json.load(open(a.compare)) if a.compare else None)
    elif a.cmd == "plan":
        rep = run_plan(a)
    else:
        from .data_plan import load_planner_rows

        res = json.load(open(a.result))
        rep = score_file(res, load_planner_rows(a.data, None))
    text = json.dumps(rep, indent=1)
    out = getattr(a, "out", None)
    if out:
        with open(out, "w") as f:
            f.write(text)
    print(json.dumps({k: v for k, v in rep.items() if k in ("n", "accuracy", "drag_pair_accuracy", "overall", "by_role", "by_action", "paired_vs_other")}, indent=1))
    return rep


if __name__ == "__main__":
    main()

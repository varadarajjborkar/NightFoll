"""Planner eval: exact tool-call match, wrong-action rate, clarify/decline behaviour on a unified planner JSONL.

    python -m nf_train.eval_plan --base LoyalAI/Underdog-Poodle-4B [--adapter runs/plan_sft/adapter] --data val.jsonl --out results.json
"""

from __future__ import annotations

import argparse
import json
import random
import time
from collections import defaultdict

from .common import set_seed
from .data_plan import load_planner_rows, render_sft
from .generate import generate_batch, load_for_eval
from .rewards import score_planner, summarize
from .toolcalls import parse_tool_calls, tool_index


def evaluate(model, proc, rows: list[dict], batch_size: int = 8, max_new_tokens: int = 160, full_tools_prob: float = 1.0, seed: int = 0) -> dict:
    tok = proc.tokenizer if hasattr(proc, "tokenizer") else proc
    idx = tool_index()
    scores, per_cat, per_src, samples, per_row = [], defaultdict(list), defaultdict(list), [], []
    t0 = time.time()
    for i in range(0, len(rows), batch_size):
        chunk = rows[i : i + batch_size]
        prompts = [render_sft(tok, r, random.Random(f"{seed}:{r['id']}"), full_tools_prob)[0] for r in chunk]
        outs = generate_batch(model, proc, prompts, None, max_new_tokens)
        for r, o in zip(chunk, outs):
            s = score_planner(o, r["target"], idx)
            scores.append(s)
            per_row.append({"id": r["id"], "kind": r["target"]["kind"], "domain": r.get("domain") or r.get("category") or r["target"]["kind"], **s, "output": o[:600]})
            per_cat[r.get("category") or r["target"]["kind"]].append(s)
            per_src[r["source"]].append(s)
            if s["exact"] < 1 and len(samples) < 25:
                samples.append({"id": r["id"], "utterance": r["messages"][-1]["content"][:200], "target": r["target"], "output": o[:300]})
    res = {"n": len(scores), **summarize(scores), "sec_per_sample": (time.time() - t0) / max(1, len(scores)),
           "by_category": {k: {**summarize(v), "n": len(v)} for k, v in per_cat.items()},
           "by_source": {k: {**summarize(v), "n": len(v)} for k, v in per_src.items()}, "failures": samples, "per_row": per_row}
    return res


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--adapter")
    ap.add_argument("--data", nargs="+", required=True)
    ap.add_argument("--split", default="val")
    ap.add_argument("--out", required=True)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--batch-size", type=int, default=8)
    ap.add_argument("--full-tools-prob", type=float, default=1.0, help="1.0 evaluates with the full 50-tool catalogue, as in serving")
    ap.add_argument("--dtype", default="bfloat16")
    a = ap.parse_args(argv)
    set_seed(0)
    rows = load_planner_rows(a.data, a.split)
    if a.limit:
        rows = rows[: a.limit]
    model, proc = load_for_eval(a.base, a.adapter, a.dtype)
    res = evaluate(model, proc, rows, a.batch_size, full_tools_prob=a.full_tools_prob)
    res.update({"base": a.base, "adapter": a.adapter})
    with open(a.out, "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: v for k, v in res.items() if k in ("n", "exact", "wrong_action", "valid", "sec_per_sample")}, indent=1))
    return res


if __name__ == "__main__":
    main()

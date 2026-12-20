"""Zero-shot planner bake-off: run an untrained candidate with the NightFoll prompt (v3), full tool schema and parser on the sealed, held-out and pointer
sets, then the forgetting probe, in one model load. Results are comparable to ab_eval results (same scorer, same row prompts).

    python -m nf_train.bakeoff run --name holo31_9b --base /workspace/bake/models/Holo-3.1-9B --quant none --out work_bakeoff/holo31_9b.json \
        --set sealed=.../sealed_test.jsonl --set heldout=.../heldout_phrasing.jsonl --set pointer=.../dev_pointer.jsonl
    python -m nf_train.bakeoff compare --w work_rescore/W.json --zero work_rescore/N.json --out work_bakeoff/bakeoff.md work_bakeoff/*.json
"""

from __future__ import annotations

import argparse
import json
import os
import time
from typing import Any

from .ab_eval import summarize_set
from .forgetting import load_any, mcnemar_exact, run_probe, summarize_probe


def run(name: str, base: str, quant: str, sets: dict[str, str], out: str, batch_size: int = 8, limit: int = 0, probe: bool = True) -> dict[str, Any]:
    import torch

    from .common import read_jsonl, set_seed
    from .eval_plan import evaluate

    set_seed(0)
    t0 = time.time()
    model, proc = load_any(base, None, "bfloat16", quant)
    res: dict[str, Any] = {"name": name, "base": base, "quant": quant, "load_s": time.time() - t0, "sets": {}}
    for sname, path in sets.items():
        rows = list(read_jsonl(os.path.expanduser(path)))
        rows = rows[:limit] if limit else rows
        r = evaluate(model, proc, rows, batch_size=batch_size, full_tools_prob=1.0)
        res["sets"][sname] = {"per_row": r["per_row"], "summary": summarize_set(r["per_row"]), "sec_per_sample": r["sec_per_sample"], "failures": r["failures"][:10]}
        s = res["sets"][sname]["summary"]
        print(sname, json.dumps({k: s[k]["value"] for k in ("exact", "tool_acc", "wrong_action")}), "s/row", round(r["sec_per_sample"], 2), flush=True)
        os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
        json.dump(res, open(out, "w"))
    if probe:
        pr = run_probe(model, proc, bs=max(2, batch_size))
        res["probe"] = pr
        res["probe_summary"] = summarize_probe(pr)
        print("probe", json.dumps(res["probe_summary"]), flush=True)
    res["peak_gb"] = torch.cuda.max_memory_allocated() / 1e9 if torch.cuda.is_available() else 0
    json.dump(res, open(out, "w"))
    return res


def _exact(per_row):
    return {r["id"]: int(r["exact"] >= 1) for r in per_row}


def compare(w: dict, zero: dict, cands: list[dict]) -> str:
    lines = ["| model | quant | set | n | exact | tool acc | wrong action | valid | s/row | vs W (paired, points; p) | vs 0 (paired, points; p) |", "|---|---|---|---|---|---|---|---|---|---|---|"]

    def f(m):
        return f"{100 * m['value']:.1f}"

    def pair(a, b):
        ea, eb = _exact(a), _exact(b)
        ids = sorted(set(ea) & set(eb))
        x, y = [ea[i] for i in ids], [eb[i] for i in ids]
        n10, n01, p = mcnemar_exact(y, x)
        return f"{100 * (sum(x) - sum(y)) / max(1, len(ids)):+.1f}; p={p:.3f}"

    for c in cands:
        for sname, st in c["sets"].items():
            sm = st["summary"]
            wp = w["sets"].get(sname, {}).get("per_row")
            zp = zero["sets"].get(sname, {}).get("per_row")
            lines.append(f"| {c['name']} | {c['quant']} | {sname} | {sm['exact']['n']} | {f(sm['exact'])} | {f(sm['tool_acc'])} | {f(sm['wrong_action'])} | {100 * sum(r['valid'] for r in st['per_row']) / max(1, len(st['per_row'])):.1f} | {st['sec_per_sample']:.2f} | "
                         f"{pair(st['per_row'], wp) if wp else 'n/a'} | {pair(st['per_row'], zp) if zp else 'n/a'} |")
    return "\n".join(lines) + "\n"


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--name", required=True)
    r.add_argument("--base", required=True)
    r.add_argument("--quant", default="none", choices=["none", "nf4"])
    r.add_argument("--set", action="append", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--batch-size", type=int, default=8)
    r.add_argument("--limit", type=int, default=0)
    r.add_argument("--no-probe", action="store_true")
    c = sub.add_parser("compare")
    c.add_argument("--w", required=True)
    c.add_argument("--zero", required=True)
    c.add_argument("--out", required=True)
    c.add_argument("cands", nargs="+")
    a = ap.parse_args(argv)
    if a.cmd == "run":
        return run(a.name, a.base, a.quant, dict(s.split("=", 1) for s in a.set), a.out, a.batch_size, a.limit, not a.no_probe)
    txt = compare(json.load(open(a.w)), json.load(open(a.zero)), [json.load(open(p)) for p in a.cands])
    open(a.out, "w").write(txt)
    print(txt)


if __name__ == "__main__":
    main()

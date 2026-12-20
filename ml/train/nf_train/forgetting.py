"""Forgetting probe: does narrow planner fine-tuning cost general ability?

Three parts, scored with greedy generation and thinking off, on fixed held-out files in data/probes/forgetting/:
  names   (a) world knowledge: is this name mainly a website, an app or both (one word answer), 144 names.
  arc     (b) general reasoning: 200 ARC items (100 Challenge, 100 Easy, public test split), answer with a letter.
  offtask (c) instruction following off task: 50 short non-GUI requests asked through the NightFoll system prompt with the full tool catalogue;
          pass = answers in text and emits no tool call (`answered`); `correct` also needs the expected content for the 40 items that have one.

    python -m nf_train.forgetting run --arm W --base LoyalAI/Underdog-Poodle-4B --adapter runs/plan03/adapter --out work_forget/W.json
    python -m nf_train.forgetting compare --ref work_forget/0.json --arm work_forget/W.json [...] --out work_forget/compare.md

Forgetting (pre-registered): an arm is clearly below the untrained model 0 on a part when the paired exact (McNemar) p < 0.05 or the drop is more than 3 points.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import time
from typing import Any

PROBE_DIR = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "data", "probes", "forgetting")


def load_any(base: str, adapter: str | None = None, dtype: str = "bfloat16", quant: str = "none"):
    """Like generate.load_for_eval, plus quant='nf4' (bitsandbytes 4-bit) for models that do not fit the GPU in bf16."""
    import torch

    from .generate import load_for_eval, stop_ids
    from .modeling import load_processor

    if quant == "none":
        return load_for_eval(base, adapter, dtype)
    from transformers import AutoModelForImageTextToText, BitsAndBytesConfig

    cfg = BitsAndBytesConfig(load_in_4bit=True, bnb_4bit_quant_type="nf4", bnb_4bit_compute_dtype=torch.bfloat16)
    model = AutoModelForImageTextToText.from_pretrained(base, quantization_config=cfg, device_map={"": 0}, dtype=torch.bfloat16, low_cpu_mem_usage=True).eval()
    proc = load_processor(base)
    model.generation_config.eos_token_id = stop_ids(getattr(proc, "tokenizer", proc), model)
    return model, proc


def _rows(name: str) -> list[dict[str, Any]]:
    with open(os.path.join(PROBE_DIR, name)) as f:
        return [json.loads(line) for line in f if line.strip()]


def _gen(model, proc, tok, msgs_list, tools=None, max_new_tokens: int = 8, bs: int = 8) -> list[str]:
    from .generate import generate_batch

    outs: list[str] = []
    for i in range(0, len(msgs_list), bs):
        texts = [tok.apply_chat_template(m, tools=tools, tokenize=False, add_generation_prompt=True, enable_thinking=False) for m in msgs_list[i:i + bs]]
        outs += generate_batch(model, proc, texts, None, max_new_tokens)
    return outs


def parse_name(out: str) -> str:
    t = out.strip().lower()
    m = re.search(r"\b(both|website|web|app|application)\b", t)
    if not m:
        return "none"
    return {"web": "website", "application": "app"}.get(m.group(1), m.group(1))


def parse_letter(out: str) -> str:
    m = re.search(r"\b([ABCD])\b", out.strip().upper())
    return m.group(1) if m else "none"


def run_probe(model, proc, bs: int = 8, parts: tuple[str, ...] = ("names", "arc", "offtask")) -> dict[str, Any]:
    from .data_plan import build_messages  # noqa: F401  (import check: same module as planner eval)
    from .prompts import planner_system
    from .toolcalls import openai_tools, parse_tool_calls

    tok = getattr(proc, "tokenizer", proc)
    res: dict[str, Any] = {}
    t0 = time.time()
    if "names" in parts:
        rows = _rows("names.jsonl")
        msgs = [[{"role": "user", "content": f'Is "{r["name"]}" mainly a website, a desktop app, or both (it exists as a real website and as a real desktop app)? Answer with exactly one word: website, app, or both.'}] for r in rows]
        outs = _gen(model, proc, tok, msgs, None, 8, bs)
        res["names"] = [{"id": r["id"], "label": r["label"], "pred": parse_name(o), "ok": int(parse_name(o) == r["label"]), "output": o[:40]} for r, o in zip(rows, outs)]
    if "arc" in parts:
        rows = _rows("arc.jsonl")
        msgs = [[{"role": "user", "content": r["question"] + "\n" + "\n".join(f"{k}. {v}" for k, v in r["choices"].items()) + "\nAnswer with the letter of the correct choice only."}] for r in rows]
        outs = _gen(model, proc, tok, msgs, None, 8, bs)
        res["arc"] = [{"id": r["id"], "set": r["set"], "label": r["answer"], "pred": parse_letter(o), "ok": int(parse_letter(o) == r["answer"]), "output": o[:40]} for r, o in zip(rows, outs)]
    if "offtask" in parts:
        rows = _rows("offtask.jsonl")
        tools = openai_tools(platform="macos")
        sysm = planner_system("macos", {"frontmost_app": "Finder"})
        msgs = [[{"role": "system", "content": sysm}, {"role": "user", "content": r["request"]}] for r in rows]
        outs = _gen(model, proc, tok, msgs, tools, 96, min(bs, 8))
        items = []
        for r, o in zip(rows, outs):
            called = bool(parse_tool_calls(o))
            text = re.sub(r"<tool_call>.*?(</tool_call>|$)", "", o, flags=re.S).strip()
            answered = int((not called) and len(text) > 0)
            correct = int(answered and (r["expect"] is None or re.search(r["expect"], text, re.I) is not None))
            items.append({"id": r["id"], "called_tool": int(called), "answered": answered, "ok": correct, "output": o[:200]})
        res["offtask"] = items
    res["seconds"] = time.time() - t0
    return res


def summarize_probe(res: dict[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for k in ("names", "arc", "offtask"):
        if k in res:
            xs = res[k]
            out[k] = {"n": len(xs), "acc": sum(x["ok"] for x in xs) / len(xs)}
            if k == "offtask":
                out[k]["answered"] = sum(x["answered"] for x in xs) / len(xs)
                out[k]["tool_call_rate"] = sum(x["called_tool"] for x in xs) / len(xs)
            if k == "arc":
                for s in ("ARC-Challenge", "ARC-Easy"):
                    ys = [x["ok"] for x in xs if x["set"] == s]
                    out[k][s] = sum(ys) / max(1, len(ys))
    return out


def mcnemar_exact(a: list[int], b: list[int]) -> tuple[int, int, float]:
    """(a right and b wrong, a wrong and b right, two-sided exact p)."""
    n10 = sum(1 for x, y in zip(a, b) if x and not y)
    n01 = sum(1 for x, y in zip(a, b) if y and not x)
    n = n10 + n01
    if n == 0:
        return n10, n01, 1.0
    k = min(n10, n01)
    p = 2 * sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n
    return n10, n01, min(1.0, p)


def compare(ref: dict[str, Any], arm: dict[str, Any], name: str) -> dict[str, Any]:
    out = {}
    for k in ("names", "arc", "offtask"):
        if k in ref and k in arm:
            ra = {x["id"]: x["ok"] for x in ref[k]}
            aa = {x["id"]: x["ok"] for x in arm[k]}
            ids = sorted(set(ra) & set(aa))
            x, y = [ra[i] for i in ids], [aa[i] for i in ids]
            n10, n01, p = mcnemar_exact(x, y)
            drop = (sum(x) - sum(y)) / len(ids)
            out[k] = {"ref_acc": sum(x) / len(ids), "arm_acc": sum(y) / len(ids), "diff_points": -100 * drop, "ref_only_right": n10, "arm_only_right": n01, "mcnemar_p": p,
                      "forgetting": bool((p < 0.05 and drop > 0) or drop > 0.03)}
    return {"arm": name, **out}


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--arm", required=True)
    r.add_argument("--base", required=True)
    r.add_argument("--adapter")
    r.add_argument("--out", required=True)
    r.add_argument("--quant", default="none", choices=["none", "nf4"])
    r.add_argument("--batch-size", type=int, default=8)
    r.add_argument("--dtype", default="bfloat16")
    c = sub.add_parser("compare")
    c.add_argument("--ref", required=True)
    c.add_argument("--arm", action="append", required=True)
    c.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    if a.cmd == "run":
        from .common import set_seed

        set_seed(0)
        model, proc = load_any(a.base, a.adapter, a.dtype, a.quant)
        res = run_probe(model, proc, a.batch_size)
        res.update({"arm": a.arm, "base": a.base, "adapter": a.adapter, "summary": summarize_probe(res)})
        os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
        json.dump(res, open(a.out, "w"))
        print(json.dumps(res["summary"]))
        return res
    ref = json.load(open(a.ref))
    rows = [compare(ref, json.load(open(p)), os.path.basename(p)[:-5]) for p in a.arm]
    lines = ["| arm | part | ref acc | arm acc | diff (points) | ref only right | arm only right | McNemar p | forgetting |", "|---|---|---|---|---|---|---|---|---|"]
    for row in rows:
        for k in ("names", "arc", "offtask"):
            if k in row:
                d = row[k]
                lines.append(f"| {row['arm']} | {k} | {100 * d['ref_acc']:.1f} | {100 * d['arm_acc']:.1f} | {d['diff_points']:+.1f} | {d['ref_only_right']} | {d['arm_only_right']} | {d['mcnemar_p']:.3f} | {'YES' if d['forgetting'] else 'no'} |")
    open(a.out, "w").write("\n".join(lines) + "\n")
    print("\n".join(lines))
    return rows


if __name__ == "__main__":
    main()

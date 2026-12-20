"""Difficulty filter for GRPO prompts using vLLM (GPU host).

Samples G completions per prompt from the current policy (base or base+adapter merged), scores them with the
verifiable reward, and writes the ids whose pass rate is strictly between 0 and 1. Prompts the model always
or never solves give zero GRPO advantage and cost full rollout and backward compute, so dropping them is the
cheapest speedup available. Also writes the pass-rate histogram, which is a useful progress signal in itself.

    python -m nf_train.difficulty --task ground --base Hcompany/Holo-3.1-4B --adapter runs/ground_sft/adapter \
        --data ground_train.jsonl --out keep_ids.txt --max-prompts 20000 -g 6
"""

from __future__ import annotations

import argparse
import json
import random
from collections import Counter

from .data_ground import drop_frozen, load_image, load_rows, split_by_app
from .prompts import ground_prompt
from .rewards import ground_click_reward, planner_exact_reward


def merged_dir(base: str, adapter: str | None, out_dir: str, dtype: str = "bfloat16") -> str:
    if not adapter:
        return base
    import torch
    from peft import PeftModel
    from transformers import AutoModelForImageTextToText

    from .modeling import load_processor

    m = AutoModelForImageTextToText.from_pretrained(base, dtype=getattr(torch, dtype), low_cpu_mem_usage=True)
    m = PeftModel.from_pretrained(m, adapter).merge_and_unload()
    m.save_pretrained(out_dir)
    load_processor(base).save_pretrained(out_dir)
    return out_dir


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--task", choices=["ground", "plan"], required=True)
    ap.add_argument("--base", required=True)
    ap.add_argument("--adapter")
    ap.add_argument("--data", nargs="+", required=True)
    ap.add_argument("--root", default="")
    ap.add_argument("--out", required=True)
    ap.add_argument("--max-prompts", type=int, default=20000)
    ap.add_argument("-g", "--generations", type=int, default=6)
    ap.add_argument("--max-pixels", type=int, default=1_003_520)
    ap.add_argument("--gpu-util", type=float, default=0.8)
    ap.add_argument("--tmp", default="/tmp/nf_merged")
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--dtype", default="bfloat16", choices=["bfloat16", "float16", "float32"], help="float16 on T4 (sm75 has no bf16)")
    a = ap.parse_args(argv)
    from vllm import LLM, SamplingParams

    path = merged_dir(a.base, a.adapter, a.tmp, a.dtype)
    llm = LLM(path, dtype=a.dtype, max_model_len=6144, gpu_memory_utilization=a.gpu_util, limit_mm_per_prompt={"image": 1} if a.task == "ground" else {"image": 0}, enable_prefix_caching=False)
    sp = SamplingParams(n=a.generations, temperature=1.0, top_p=0.95, max_tokens=40 if a.task == "ground" else 160)
    rng = random.Random(a.seed)
    ids, hist = [], Counter()
    if a.task == "ground":
        rows = drop_frozen(load_rows(a.data, a.root))
        rows, _ = split_by_app(rows, 0.05, 0)
        rng.shuffle(rows)
        rows = rows[: a.max_prompts]
        for i in range(0, len(rows), 64):
            chunk = rows[i : i + 64]
            reqs = [{"prompt": llm.get_tokenizer().apply_chat_template([{"role": "user", "content": [{"type": "image"}, {"type": "text", "text": ground_prompt(r.instruction)}]}],
                                                                       add_generation_prompt=True, tokenize=False, enable_thinking=False),
                     "multi_modal_data": {"image": load_image(r.image, a.max_pixels)}} for r in chunk]
            for r, o in zip(chunk, llm.generate(reqs, sp)):
                rew = ground_click_reward(completions=[c.text for c in o.outputs], bbox=[r.bbox1000] * len(o.outputs))
                p = sum(rew) / len(rew)
                hist[round(p, 2)] += 1
                if 0 < p < 1:
                    ids.append(r.id)
    else:
        from .data_plan import grpo_rows, load_planner_rows

        tok = llm.get_tokenizer()
        rows = load_planner_rows(a.data, "train")
        rng.shuffle(rows)
        rows = rows[: a.max_prompts]
        for r, g in zip(rows, grpo_rows(tok, rows, a.seed, 0.15)):
            prompt = tok.apply_chat_template(g["prompt"], add_generation_prompt=True, tokenize=False, enable_thinking=False)
            o = llm.generate([prompt], sp, use_tqdm=False)[0]
            rew = planner_exact_reward(completions=[c.text for c in o.outputs], target=[g["target"]] * len(o.outputs))
            p = sum(x >= 1.0 for x in rew) / len(rew)
            hist[round(p, 2)] += 1
            if 0 < p < 1:
                ids.append(r["id"])
    with open(a.out, "w") as f:
        f.write("\n".join(ids) + "\n")
    print(json.dumps({"kept": len(ids), "of": sum(hist.values()), "pass_rate_hist": dict(sorted(hist.items()))}, indent=1))


if __name__ == "__main__":
    main()

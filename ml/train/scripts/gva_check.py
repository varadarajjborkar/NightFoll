"""Gated DeltaNet fast-path check on a CUDA GPU (grouped value heads: num_v_heads > num_k_heads, as in Qwen3.5 / Holo).

    python scripts/gva_check.py --out fla.json                 # uses fla if importable
    python scripts/gva_check.py --out torch.json --hide-fla    # forces transformers' PyTorch reference path
    python scripts/gva_check.py --compare fla.json torch.json  # exit 1 if they disagree

Why: fla 0.4.2 chunk_gated_delta_rule has no grouped-value support (the recurrent state comes back with the q/k head
count), so HF generate dies in cache_utils.update_recurrent_state with "size of tensor a (16) must match b (32)" on
Holo-4B. fla >= 0.5 added grouped value heads. This script builds the tiny random Qwen3.5 model (2 k heads, 4 v heads),
runs fp16 prefill logits, a greedy generate and one training forward/backward, and records them.
"""

import argparse
import json
import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
sys.path.insert(0, os.path.join(HERE, "..", "tests"))


def compare(a: str, b: str) -> int:
    ra, rb = json.load(open(a)), json.load(open(b))
    d = max(abs(x - y) for x, y in zip(ra["prefill_logits"], rb["prefill_logits"]))
    same = ra["tokens"] == rb["tokens"]
    gd = abs(ra["grad_norm"] - rb["grad_norm"]) / max(rb["grad_norm"], 1e-9)
    print(f"prefill logits max abs diff {d:.4f}; greedy tokens equal {same}; grad norm rel diff {gd:.4f}; fla={ra['fla']} vs {rb['fla']}")
    ck = abs(ra["grad_norm_ckpt"] - ra["grad_norm"]) / max(ra["grad_norm"], 1e-9)
    print(f"grad norm with checkpointing vs without (first file) rel diff {ck:.4f}")
    return 0 if (d < 0.1 and same and gd < 0.05 and ck < 0.05) else 1


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out")
    ap.add_argument("--hide-fla", action="store_true")
    ap.add_argument("--compare", nargs=2)
    a = ap.parse_args()
    if a.compare:
        return compare(*a.compare)
    if a.hide_fla:
        stub = tempfile.mkdtemp()
        os.makedirs(f"{stub}/fla")
        open(f"{stub}/fla/__init__.py", "w").write("raise ImportError('fla hidden')\n")
        sys.path.insert(0, stub)
    import torch

    from tiny_model import build_tiny

    built = build_tiny()
    if built is None:
        print("tiny model files unavailable")
        return 2
    model, proc = built
    model = model.to("cuda", torch.float16).eval()
    t = model.config.text_config
    g = torch.Generator().manual_seed(1)
    ids = torch.randint(10, 5000, (2, 150), generator=g).cuda()
    res = {"fla": not a.hide_fla, "k_heads": t.linear_num_key_heads, "v_heads": t.linear_num_value_heads}
    with torch.no_grad():
        res["prefill_logits"] = model(input_ids=ids).logits[0, -1, :64].float().tolist()
        out = model.generate(input_ids=ids, attention_mask=torch.ones_like(ids), max_new_tokens=20, do_sample=False)
    res["tokens"] = out[0, ids.size(1):].tolist()
    model.float().train()
    loss = model(input_ids=ids, labels=ids).loss
    loss.backward()
    res["grad_norm"] = float(torch.sqrt(sum((p.grad.float() ** 2).sum() for p in model.parameters() if p.grad is not None)))
    res["loss"] = float(loss.detach())
    model.zero_grad()
    model.gradient_checkpointing_enable(gradient_checkpointing_kwargs={"use_reentrant": False})
    model(input_ids=ids, labels=ids).loss.backward()  # same gradients with activation checkpointing (fla issue 2074)
    res["grad_norm_ckpt"] = float(torch.sqrt(sum((p.grad.float() ** 2).sum() for p in model.parameters() if p.grad is not None)))
    print(json.dumps({k: v for k, v in res.items() if k != "prefill_logits"}))
    if a.out:
        json.dump(res, open(a.out, "w"))
    return 0


if __name__ == "__main__":
    sys.exit(main())

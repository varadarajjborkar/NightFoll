"""Batched greedy generation with HF transformers for eval runners (GPU, or CPU for tiny test models)."""

from __future__ import annotations

from typing import Any

import torch


def load_for_eval(base: str, adapter: str | None = None, dtype: str = "bfloat16", device: str | None = None):
    """Load base (+ optional LoRA, merged in memory) and processor for generation."""
    from transformers import AutoModelForImageTextToText

    from .modeling import load_processor

    dev = device or ("cuda" if torch.cuda.is_available() else "cpu")
    td = {"bfloat16": torch.bfloat16, "float16": torch.float16, "float32": torch.float32}[dtype]
    model = AutoModelForImageTextToText.from_pretrained(base, dtype=td, attn_implementation="sdpa" if dev == "cuda" else "eager", low_cpu_mem_usage=True)
    if adapter:
        from peft import PeftModel

        model = PeftModel.from_pretrained(model, adapter).merge_and_unload()
    model.to(dev).eval()
    proc = load_processor(base)
    model.generation_config.eos_token_id = stop_ids(getattr(proc, "tokenizer", proc), model)
    return model, proc


def stop_ids(tok, model=None) -> list[int]:
    """End-of-turn ids for generate(): <|im_end|> first. Base repos such as Underdog-Poodle-4B ship no generation_config.json,
    so transformers falls back to config.eos_token_id (<|endoftext|>) and a model that ends its turn with <|im_end|> never stops."""
    ids: list[int] = []
    for t in ("<|im_end|>",):
        i = tok.convert_tokens_to_ids(t)
        if isinstance(i, int) and i >= 0 and i != tok.unk_token_id:
            ids.append(i)
    if tok.eos_token_id is not None:
        ids.append(int(tok.eos_token_id))
    gc = getattr(model, "generation_config", None)
    ge = getattr(gc, "eos_token_id", None)
    ids += [int(x) for x in (ge if isinstance(ge, (list, tuple)) else [ge] if ge is not None else [])]
    return list(dict.fromkeys(ids))


@torch.inference_mode()
def generate_batch(model, proc, texts: list[str], images: list[Any] | None = None, max_new_tokens: int = 32) -> list[str]:
    """Generate completions for already-templated prompt texts (left padded)."""
    tok = getattr(proc, "tokenizer", proc)
    old = tok.padding_side
    tok.padding_side = "left"
    try:
        kw: dict[str, Any] = {"text": texts, "padding": True, "return_tensors": "pt"}
        if images is not None:
            kw["images"] = images
        enc = proc(**kw) if images is not None else tok(texts, padding=True, return_tensors="pt", add_special_tokens=False)
    finally:
        tok.padding_side = old
    enc = {k: v.to(model.device) for k, v in enc.items()}
    out = model.generate(**enc, max_new_tokens=max_new_tokens, do_sample=False, pad_token_id=tok.pad_token_id,
                         eos_token_id=stop_ids(tok, model))
    new = out[:, enc["input_ids"].shape[1]:]
    return tok.batch_decode(new, skip_special_tokens=True)

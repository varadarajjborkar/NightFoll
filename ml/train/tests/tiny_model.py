"""Build a tiny random Qwen3.5-architecture VLM on CPU for plumbing tests.

Uses the real Holo-3.1-0.8B tokenizer, chat template and image processor (small files fetched once
into NF_TINY_CACHE, default ~/nightfoll-data/cache/tiny-holo) so prompt and label construction are
tested against the real thing. Weights are random. Skipped (returns None) when the cache is missing
and the network is unavailable.
"""

from __future__ import annotations

import os
import urllib.request
from pathlib import Path

FILES = [
    "config.json",
    "tokenizer.json",
    "tokenizer_config.json",
    "vocab.json",
    "merges.txt",
    "chat_template.jinja",
    "preprocessor_config.json",
    "video_preprocessor_config.json",
]
CACHE = Path(os.environ.get("NF_TINY_CACHE", Path.home() / "nightfoll-data" / "cache" / "tiny-holo"))


def ensure_files() -> Path | None:
    CACHE.mkdir(parents=True, exist_ok=True)
    for f in FILES:
        p = CACHE / f
        if p.exists():
            continue
        try:
            urllib.request.urlretrieve(f"https://huggingface.co/Hcompany/Holo-3.1-0.8B/resolve/main/{f}", p)
        except Exception:
            return None
    return CACHE


def build_tiny():
    """Return (model, processor) or None."""
    d = ensure_files()
    if d is None:
        return None
    import torch
    from transformers import AutoConfig, AutoModelForImageTextToText, AutoProcessor

    cfg = AutoConfig.from_pretrained(d)
    t = cfg.text_config
    t.hidden_size = 64
    t.intermediate_size = 128
    t.num_hidden_layers = 4
    t.layer_types = ["linear_attention", "linear_attention", "linear_attention", "full_attention"]
    t.num_attention_heads = 4
    t.num_key_value_heads = 2
    t.head_dim = 16
    t.linear_key_head_dim = 16
    t.linear_value_head_dim = 16
    t.linear_num_key_heads = 2
    t.linear_num_value_heads = 4
    v = cfg.vision_config
    v.depth = 2
    v.hidden_size = 64
    v.intermediate_size = 128
    v.num_heads = 4
    v.out_hidden_size = 64
    torch.manual_seed(0)
    model = AutoModelForImageTextToText.from_config(cfg, dtype=torch.float32)
    proc = AutoProcessor.from_pretrained(d)
    return model, proc

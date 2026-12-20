"""Model, processor and LoRA setup for the Qwen3.5-family models (Holo-3.1 and Qwen3.5)."""

from __future__ import annotations

from typing import Any

# Language-model linear layers only: full attention (q,k,v,o), Gated DeltaNet (in_proj_qkv, in_proj_z, out_proj) and MLP.
# The vision tower is frozen (its Linear names qkv/proj/linear_fc* do not match). in_proj_a and in_proj_b are tiny gates, left alone.
LORA_LM_REGEX = r".*language_model.*\.(q_proj|k_proj|v_proj|o_proj|in_proj_qkv|in_proj_z|out_proj|gate_proj|up_proj|down_proj)"
LORA_MERGER_REGEX = r".*visual\.merger\.(linear_fc1|linear_fc2)"


def fast_path_report() -> dict[str, bool]:
    """Which Gated DeltaNet fast kernels are importable. Without them transformers falls back to slow PyTorch."""
    rep = {}
    for mod in ("fla", "causal_conv1d", "kernels"):
        try:
            __import__(mod)
            rep[mod] = True
        except Exception:
            rep[mod] = False
    return rep


def load_processor(name_or_path: str, max_pixels: int | None = None):
    from transformers import AutoProcessor, AutoTokenizer

    try:
        proc = AutoProcessor.from_pretrained(name_or_path)
    except Exception:  # text-only checkpoints without a processor config
        proc = AutoTokenizer.from_pretrained(name_or_path)
    if hasattr(proc, "tokenizer"):
        proc.tokenizer.padding_side = "right"
    else:
        proc.padding_side = "right"
    if max_pixels and hasattr(proc, "image_processor"):
        ip = proc.image_processor
        size = dict(getattr(ip, "size", {}) or {})
        size["longest_edge"] = int(max_pixels)
        try:
            ip.size = size
        except Exception:
            pass
    return proc


def set_stop_ids(model, name_or_path: str) -> None:
    """Make <|im_end|> a stop token in model.generation_config (repos without generation_config.json stop only on <|endoftext|>)."""
    from transformers import AutoTokenizer

    from .generate import stop_ids

    model.generation_config.eos_token_id = stop_ids(AutoTokenizer.from_pretrained(name_or_path), model)


def load_model(name_or_path: str, *, dtype: str = "bfloat16", attn: str = "sdpa", gradient_checkpointing: bool = True,
               ckpt_every_n_layers: int = 1, device_map: Any = None):
    import torch
    from transformers import AutoModelForImageTextToText

    td = {"bfloat16": torch.bfloat16, "float16": torch.float16, "float32": torch.float32}[dtype]
    model = AutoModelForImageTextToText.from_pretrained(name_or_path, dtype=td, attn_implementation=attn, low_cpu_mem_usage=True, device_map=device_map)
    model.config.use_cache = False
    set_stop_ids(model, name_or_path)
    if gradient_checkpointing:
        if hasattr(model, "activation_checkpointing_enable"):  # transformers >= 5.2x; every_n_layers > 1 trades memory for speed
            model.activation_checkpointing_enable(every_n_layers=ckpt_every_n_layers)
        else:  # pragma: no cover
            model.gradient_checkpointing_enable(gradient_checkpointing_kwargs={"use_reentrant": False})
        model.enable_input_require_grads()
    return model


def add_lora(model, *, r: int = 64, alpha: int = 128, dropout: float = 0.05, train_merger: bool = False, extra_regex: str | None = None):
    from peft import LoraConfig, get_peft_model

    regex = LORA_LM_REGEX
    if train_merger:
        regex = f"(?:{LORA_LM_REGEX})|(?:{LORA_MERGER_REGEX})"
    if extra_regex:
        regex = f"(?:{regex})|(?:{extra_regex})"
    cfg = LoraConfig(r=r, lora_alpha=alpha, lora_dropout=dropout, target_modules=regex, bias="none", task_type="CAUSAL_LM")
    peft_model = get_peft_model(model, cfg)
    return peft_model


def count_trainable(model) -> tuple[int, int]:
    tr = sum(p.numel() for p in model.parameters() if p.requires_grad)
    tot = sum(p.numel() for p in model.parameters())
    return tr, tot

"""Merge a LoRA adapter into its base model and save a plain HF checkpoint (bf16) plus processor.

    python export/merge_lora.py --base Hcompany/Holo-3.1-4B --adapter runs/ground_sft/adapter --out merged/nf-ground

Runs on GPU when available (the 4B merge is quick there) or CPU with low_cpu_mem_usage (needs about 12 GB RAM for 4B).
The merged folder is the single source for every other export (GGUF, MLX, FP8, vLLM serving).
"""

import argparse
import os
import sys

import torch

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
from nf_train.modeling import load_processor  # noqa: E402


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--adapter", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--dtype", default="bfloat16")
    a = ap.parse_args()
    from peft import PeftModel
    from transformers import AutoModelForImageTextToText

    dt = {"bfloat16": torch.bfloat16, "float16": torch.float16, "float32": torch.float32}[a.dtype]
    model = AutoModelForImageTextToText.from_pretrained(a.base, dtype=dt, low_cpu_mem_usage=True)
    if torch.cuda.is_available():
        model.to("cuda")
    model = PeftModel.from_pretrained(model, a.adapter).merge_and_unload()
    os.makedirs(a.out, exist_ok=True)
    model.save_pretrained(a.out, safe_serialization=True, max_shard_size="5GB")
    load_processor(a.base).save_pretrained(a.out)
    # keep the original chat template and generation config next to the weights
    print("merged model written to", a.out)


if __name__ == "__main__":
    main()

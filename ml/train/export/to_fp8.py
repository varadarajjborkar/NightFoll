"""FP8 (dynamic, per-channel weights, per-token activations) copy of a merged checkpoint for vLLM on Ada GPUs.

    python export/to_fp8.py --merged merged/nf-plan --out fp8/nf-plan-fp8

Uses llm-compressor (export-gpu extra). The vision tower and lm_head stay in bf16. If conversion fails for the
architecture, vLLM can quantize on load instead: `vllm serve <merged> --quantization fp8`, which needs no export.
"""

import argparse


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--merged", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    from llmcompressor import oneshot
    from llmcompressor.modifiers.quantization import QuantizationModifier
    from transformers import AutoModelForImageTextToText, AutoProcessor
    import torch

    model = AutoModelForImageTextToText.from_pretrained(a.merged, dtype=torch.bfloat16, low_cpu_mem_usage=True)
    recipe = QuantizationModifier(targets="Linear", scheme="FP8_DYNAMIC", ignore=["lm_head", "re:.*visual.*", "re:.*linear_attn.in_proj_[ab]"])
    oneshot(model=model, recipe=recipe)
    model.save_pretrained(a.out, save_compressed=True)
    AutoProcessor.from_pretrained(a.merged).save_pretrained(a.out)
    print("fp8 written to", a.out)


if __name__ == "__main__":
    main()

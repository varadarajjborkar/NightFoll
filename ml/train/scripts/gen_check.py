"""Generation sanity check after an install: the fla 0.5.0 bug produced '!!!!' for Qwen3.5-4B multimodal.

    python scripts/gen_check.py --model Hcompany/Holo-3.1-0.8B [--device cuda]

Exits non-zero if the text is empty or degenerate (mostly one repeated symbol).
"""

import argparse
import os
import sys

import torch

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
from nf_train.generate import generate_batch, load_for_eval  # noqa: E402


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--dtype", default="bfloat16" if torch.cuda.is_available() else "float32")
    a = ap.parse_args()
    model, proc = load_for_eval(a.model, None, a.dtype)
    msgs = [{"role": "user", "content": "List three colors of the rainbow in one short sentence."}]
    prompt = proc.apply_chat_template(msgs, add_generation_prompt=True, tokenize=False, enable_thinking=False)
    outs = generate_batch(model, proc, [prompt] * 4, None, max_new_tokens=40)
    for o in outs:
        print(repr(o))
    bad = [o for o in outs if len(o.strip()) < 5 or max((o.count(c) for c in set(o)), default=0) > 0.6 * len(o)]
    if bad:
        print("DEGENERATE OUTPUT", bad)
        sys.exit(1)
    print("generation ok")


if __name__ == "__main__":
    main()

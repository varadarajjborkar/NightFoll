"""UI-TARS-1.5-7B (ByteDance-Seed, Apache-2.0, Qwen2.5-VL-7B based) as a grounding arm, with the official GROUNDING prompt and coordinate mapping.

Official sources (github.com/bytedance/UI-TARS, codes/ui_tars/prompt.py and README_coordinates.md, read before writing this):
  prompt   GROUNDING_DOUBAO (copied verbatim below, including its trailing quote typo), message layout of data/test_messages_single_image.json:
           one user message with the prompt text, then a second user message with the image.
  output   `Action: click(point='<point>x y</point>')` (also seen: `click(start_box='(x,y)')`); x, y are ABSOLUTE pixels of the model input.
  mapping  the model input is the image resized by smart_resize(h, w, factor 28, min_pixels 100*28*28, max_pixels 16384*28*28); the click on the
           original image is (x / w_bar * W, y / h_bar * H), i.e. a fraction x / w_bar of the width.
We feed the full-size image with the processor set to the same min and max pixels and read the real input size back from image_grid_thw (x14);
rows where that disagrees with smart_resize are counted in `resize_mismatch` and the grid size is used (it is what the model saw).

    python -m nf_train.ui_tars_eval run --model /workspace/bake/models/UI-TARS-1.5-7B --data guirilla_test.jsonl --root DIR --limit 500 --out x.json [--debug 5]
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import time
from typing import Any

IMAGE_FACTOR, MIN_PIXELS, MAX_PIXELS, MAX_RATIO = 28, 100 * 28 * 28, 16384 * 28 * 28, 200

GROUNDING_DOUBAO = """You are a GUI agent. You are given a task and your action history, with screenshots. You need to perform the next action to complete the task. \n\n## Output Format\n\nAction: ...\n\n\n## Action Space\nclick(point='<point>x1 y1</point>'')\n\n## User Instruction
{instruction}"""


def smart_resize(height: int, width: int, factor: int = IMAGE_FACTOR, min_pixels: int = MIN_PIXELS, max_pixels: int = MAX_PIXELS) -> tuple[int, int]:
    """Verbatim logic of ui_tars.action_parser.smart_resize."""
    if max(height, width) / min(height, width) > MAX_RATIO:
        raise ValueError(f"aspect ratio too large: {width}x{height}")
    h_bar = max(factor, round(height / factor) * factor)
    w_bar = max(factor, round(width / factor) * factor)
    if h_bar * w_bar > max_pixels:
        beta = math.sqrt((height * width) / max_pixels)
        h_bar = math.floor(height / beta / factor) * factor
        w_bar = math.floor(width / beta / factor) * factor
    elif h_bar * w_bar < min_pixels:
        beta = math.sqrt(min_pixels / (height * width))
        h_bar = math.ceil(height * beta / factor) * factor
        w_bar = math.ceil(width * beta / factor) * factor
    return h_bar, w_bar


_POINT = re.compile(r"<point>\s*(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)\s*</point>")
_BOX = re.compile(r"start_box\s*=\s*'?\(?\s*(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)")
_PAIR = re.compile(r"click\(\s*(?:\w+\s*=\s*)?'?\(?\s*(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)")


def parse_click(text: str) -> tuple[float, float] | None:
    """(x, y) in model-input pixels from a click action, or None (also None for a non-click action)."""
    if "click" not in text:
        return None
    for rx in (_POINT, _BOX, _PAIR):
        m = rx.search(text)
        if m:
            return float(m.group(1)), float(m.group(2))
    return None


def map_to_norm(pt: tuple[float, float], in_hw: tuple[int, int]) -> tuple[float, float]:
    """Model-input pixels -> [0, 1000] of the screenshot (what the other arms use)."""
    return 1000 * pt[0] / in_hw[1], 1000 * pt[1] / in_hw[0]


def run(a) -> dict[str, Any]:
    import torch
    from PIL import Image
    from transformers import AutoModelForImageTextToText, AutoProcessor

    from .data_ground import load_rows
    from .generate import stop_ids
    from .slot_eval import box_area, select_rows, summarize

    rows = select_rows(load_rows([a.data], a.root), a.limit, a.ids_from)
    t0 = time.time()
    proc = AutoProcessor.from_pretrained(a.model, min_pixels=MIN_PIXELS, max_pixels=MAX_PIXELS)
    ip = proc.image_processor
    ip.min_pixels, ip.max_pixels = MIN_PIXELS, MAX_PIXELS
    ip.size = {"shortest_edge": MIN_PIXELS, "longest_edge": MAX_PIXELS}
    tok = proc.tokenizer
    tok.padding_side = "left"
    model = AutoModelForImageTextToText.from_pretrained(a.model, dtype=torch.bfloat16, device_map="cpu" if a.device == "cpu" else {"": 0}, attn_implementation="sdpa").eval()
    t_load = time.time() - t0
    per, fails, mismatch = [], 0, 0
    t0 = time.time()
    for i in range(0, len(rows), a.batch_size):
        if a.max_seconds and time.time() - t0 > a.max_seconds:
            print(f"[ui_tars] time budget reached after {len(per)} rows", flush=True)
            break
        chunk = rows[i: i + a.batch_size]
        imgs = [Image.open(r.image).convert("RGB") for r in chunk]
        texts = []
        for r in chunk:
            msgs = [{"role": "user", "content": [{"type": "text", "text": GROUNDING_DOUBAO.format(instruction=r.instruction)}]},
                    {"role": "user", "content": [{"type": "image"}]}]
            texts.append(proc.apply_chat_template(msgs, add_generation_prompt=True, tokenize=False))
        enc = proc(text=texts, images=imgs, padding=True, return_tensors="pt")
        grid = enc["image_grid_thw"].tolist()
        enc = {k: v.to(model.device) for k, v in enc.items()}
        with torch.inference_mode():
            out = model.generate(**enc, max_new_tokens=64, do_sample=False, pad_token_id=tok.pad_token_id, eos_token_id=stop_ids(tok, model))
        outs = tok.batch_decode(out[:, enc["input_ids"].shape[1]:], skip_special_tokens=True)
        for r, im, g, o in zip(chunk, imgs, grid, outs):
            W, H = im.size
            in_hw = (g[1] * 14, g[2] * 14)
            try:
                sr = smart_resize(H, W)
            except ValueError:
                sr = None
            if sr != in_hw:
                mismatch += 1
            pt = parse_click(o)
            rec: dict[str, Any] = {"id": r.id, "raw": o[:120], "in_hw": list(in_hw), "area": box_area(r.bbox1000)}
            if pt is None:
                fails += 1
                rec["hit"] = False
            else:
                x, y = map_to_norm(pt, in_hw)
                rec.update(x=round(x, 1), y=round(y, 1), px=list(pt), hit=bool(r.bbox1000[0] <= x <= r.bbox1000[2] and r.bbox1000[1] <= y <= r.bbox1000[3]))
            per.append(rec)
            if a.debug:
                print("DEBUG", r.id, "|", r.instruction, "| W,H", (W, H), "| bbox1000", [round(v, 1) for v in r.bbox1000], "|", {k: rec.get(k) for k in ("raw", "in_hw", "px", "x", "y", "hit")}, "| smart_resize", sr, flush=True)
        if (i // a.batch_size) % 20 == 0:
            print(f"[ui_tars] {len(per)}/{len(rows)} acc {sum(p['hit'] for p in per) / len(per):.3f} fails {fails}", flush=True)
        if a.debug and len(per) >= a.debug:
            break
    n = max(1, len(per))
    extra = {"parse_fail_rate": fails / n, "resize_mismatch": mismatch, "sec_per_sample": (time.time() - t0) / n, "load_s": t_load, "name": a.name, "model": a.model, "data": a.data,
             "prompt": "GROUNDING_DOUBAO", "peak_gb": torch.cuda.max_memory_allocated() / 1e9 if a.device == "cuda" else 0}
    res = summarize(rows[: len(per)], per, extra)
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    json.dump(res, open(a.out, "w"))
    print(json.dumps({k: v for k, v in res.items() if k not in ("per_row", "by_source")}), flush=True)
    return res


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--model", required=True)
    r.add_argument("--name", default="ui_tars_1_5_7b")
    r.add_argument("--data", required=True)
    r.add_argument("--root", default="")
    r.add_argument("--limit", type=int, default=0)
    r.add_argument("--ids-from", default="")
    r.add_argument("--batch-size", type=int, default=4)
    r.add_argument("--max-seconds", type=float, default=0)
    r.add_argument("--device", default="cuda", choices=["cuda", "cpu"], help="cpu only for the mapping smoke test while the GPU is busy")
    r.add_argument("--debug", type=int, default=0, help="print N rows with raw output and mapping, then stop")
    r.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    from .common import set_seed

    set_seed(0)
    return run(a)


if __name__ == "__main__":
    main()

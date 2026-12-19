"""Test-time zoom for the grounder (crop around the first click, ground again, map back).

Stdlib plus Pillow. The prompt, the [0, 1000] output space and the pixel cap match the training and
evaluation code (ml/train/nf_train/prompts.py, preflight.cap_image_pixels), so numbers here are
comparable with the box evals. Only the laptop host (or a loopback server) may be called.
"""
from __future__ import annotations

import base64
import io
import json
import math
import re
import time
import urllib.request

from PIL import Image

LOCALIZER_SCHEMA = (
    "{'properties': {'x': {'description': 'X coordinate as integer in [0, 1000]', 'maximum': 1000, 'minimum': 0, "
    "'title': 'X', 'type': 'integer'}, 'y': {'description': 'Y coordinate as integer in [0, 1000]', 'maximum': 1000, "
    "'minimum': 0, 'title': 'Y', 'type': 'integer'}}, 'required': ['x', 'y'], 'title': 'VisualLocalizerOutput', "
    "'type': 'object'}"
)
MAX_PIXELS = 1_003_520


def ground_prompt(instruction: str) -> str:
    return (
        "Localize an element on the GUI image according to the provided target and output a click position.\n"
        f" * You must output a valid JSON following the format: {LOCALIZER_SCHEMA}\n"
        f" Your target is:\n{instruction}"
    )


def fit_pixels(width: int, height: int, max_pixels: int = MAX_PIXELS, multiple: int = 32) -> tuple[int, int]:
    """Same aspect, area at most max_pixels, sides multiples of `multiple` (never upscales past the source)."""
    scale = min(1.0, math.sqrt(max_pixels / (width * height)))
    w = max(multiple, int(width * scale) // multiple * multiple)
    h = max(multiple, int(height * scale) // multiple * multiple)
    return w, h


def fill_pixels(width: int, height: int, target_pixels: int = MAX_PIXELS, multiple: int = 32) -> tuple[int, int]:
    """Scale (up or down) so the area is close to target_pixels, sides multiples of `multiple`."""
    scale = math.sqrt(target_pixels / (width * height))
    w = max(multiple, int(width * scale) // multiple * multiple)
    h = max(multiple, int(height * scale) // multiple * multiple)
    return w, h


def crop_window(width: int, height: int, cx: float, cy: float, frac: float, min_px: int = 256) -> tuple[int, int, int, int]:
    """Window of frac of each image side (at least min_px, at most the image), centred on (cx, cy) and clamped inside."""
    cw = min(width, max(min_px, round(width * frac)))
    ch = min(height, max(min_px, round(height * frac)))
    x0 = round(min(max(cx - cw / 2, 0), width - cw))
    y0 = round(min(max(cy - ch / 2, 0), height - ch))
    return x0, y0, x0 + cw, y0 + ch


def encode(img: Image.Image, quality: int = 95) -> str:
    buf = io.BytesIO()
    img.convert("RGB").save(buf, "JPEG", quality=quality)
    return base64.b64encode(buf.getvalue()).decode()


def parse_point(text: str) -> tuple[float, float] | None:
    """Point in [0, 1000] space from JSON or any two numbers."""
    m = re.search(r'"x"\s*:\s*(-?\d+(?:\.\d+)?)\s*,\s*"y"\s*:\s*(-?\d+(?:\.\d+)?)', text)
    if not m:
        m = re.search(r"(-?\d+(?:\.\d+)?)\D+?(-?\d+(?:\.\d+)?)", text)
    if not m:
        return None
    return float(m.group(1)), float(m.group(2))


def ask(url: str, model: str, b64: str, instruction: str, timeout: float = 180.0) -> dict:
    body = {
        "model": model, "temperature": 0, "max_tokens": 48, "logprobs": True, "top_logprobs": 1,
        "chat_template_kwargs": {"enable_thinking": False},
        "messages": [{"role": "user", "content": [
            {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64," + b64}},
            {"type": "text", "text": ground_prompt(instruction)}]}],
    }
    req = urllib.request.Request(url + "/v1/chat/completions", json.dumps(body).encode(), {"Content-Type": "application/json"})
    t0 = time.perf_counter()
    with urllib.request.urlopen(req, timeout=timeout) as r:
        d = json.load(r)
    wall = time.perf_counter() - t0
    tm = d.get("timings", {})
    text = d["choices"][0]["message"].get("content") or ""
    lp = [[t["token"], round(t["logprob"], 4)] for t in ((d["choices"][0].get("logprobs") or {}).get("content") or [])]
    return {"text": text, "lp": lp, "wall": wall, "prompt_ms": tm.get("prompt_ms"), "predicted_ms": tm.get("predicted_ms"),
            "prompt_n": tm.get("prompt_n")}


def ground_full(url: str, model: str, img: Image.Image, instruction: str) -> dict:
    """First pass on the whole screenshot. Point is returned in original-image pixels."""
    w, h = fit_pixels(*img.size)
    im = img if (w, h) == img.size else img.resize((w, h), Image.LANCZOS)
    out = ask(url, model, encode(im), instruction)
    return _finish(out, 0, 0, img.size[0], img.size[1])


def ground_crop(url: str, model: str, img: Image.Image, instruction: str, cx: float, cy: float, frac: float,
                min_px: int = 256, upscale: bool = True) -> dict:
    """Crop around (cx, cy) in original pixels, ground again, map the point back to original pixels."""
    W, H = img.size
    x0, y0, x1, y1 = crop_window(W, H, cx, cy, frac, min_px)
    crop = img.crop((x0, y0, x1, y1))
    w, h = fill_pixels(x1 - x0, y1 - y0) if upscale else fit_pixels(x1 - x0, y1 - y0)
    crop = crop.resize((w, h), Image.LANCZOS)
    out = ask(url, model, encode(crop), instruction)
    r = _finish(out, x0, y0, x1 - x0, y1 - y0)
    r["window"] = [x0, y0, x1, y1]
    return r


def _finish(out: dict, ox: float, oy: float, cw: float, ch: float) -> dict:
    p = parse_point(out["text"])
    out["pt"] = None if p is None else [ox + min(max(p[0], 0), 1000) / 1000 * cw, oy + min(max(p[1], 0), 1000) / 1000 * ch]
    return out

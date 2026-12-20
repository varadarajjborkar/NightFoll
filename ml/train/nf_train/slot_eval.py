"""Grounding arms for third-party models, scored on the same unified grounding rows as eval_ground (point in box), plus a paired comparison.

GUI-Decisions (slotread, infinitylogesh/GUI-Decisions-2B and -31B): not generative. The model reads each slot (action, x, y, 256 bins per axis)
as next-token log-probabilities from a fixed assistant template, in one forward pass. We use the repo's official in-process path
(`slotread.local.LocalSlotModel.read` plus the agent task's `decode`). The public repo ignores `data/` in .gitignore, so `slotread.data`
(AGUVIS / Wave-UI loaders, only used for training and their own evals) is missing; `install_data_stub` provides the three constants the reader needs
(ACTIONS in the order of the model's own system prompt, KEYS, SDIR). Nothing is downloaded except Hugging Face weights.

    python -m nf_train.slot_eval run --repo /workspace/bake/gd_repo --model /workspace/bake/models/GUI-Decisions-2B --name gd2b \
        --data /workspace/train/ginput/guirilla/guirilla_test.jsonl --root /workspace/train/ginput/guirilla --limit 500 --out work_bakeoff/gd2b_guirilla.json
    python -m nf_train.slot_eval compare --data A.jsonl [B.jsonl ...] --ref final=result.json --cand gd2b=result.json ... --out table.md

Size buckets are by the target box area as a fraction of the screenshot: tiny < 0.1 percent, small < 1 percent, medium < 5 percent, large otherwise.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
import time
import types
from collections import defaultdict
from typing import Any

BUCKETS = ["tiny", "small", "medium", "large"]
ACTIONS = ["click", "type", "scroll", "swipe", "press", "open", "back", "home", "wait", "answer", "select"]
SDIR = ["up", "down", "left", "right"]


def install_data_stub() -> None:
    """Create the missing `slotread.data` package with only what LocalSlotModel needs for reading a click."""
    if "slotread.data" in sys.modules:
        return
    pkg = types.ModuleType("slotread.data")
    pkg.__path__ = []  # mark as a package
    mods = {}
    for n in ("aguvis", "refcoco", "waveui", "evalsets"):
        m = types.ModuleType(f"slotread.data.{n}")
        sys.modules[f"slotread.data.{n}"] = m
        setattr(pkg, n, m)
        mods[n] = m
    mods["aguvis"].ACTIONS = list(ACTIONS)
    mods["aguvis"].KEYS = [f"key{i}" for i in range(11)]
    mods["aguvis"].SDIR = list(SDIR)
    sys.modules["slotread.data"] = pkg


def bucket(area: float) -> str:
    return "tiny" if area < 0.001 else "small" if area < 0.01 else "medium" if area < 0.05 else "large"


def box_area(b1000: list[float]) -> float:
    return max(0.0, (b1000[2] - b1000[0]) * (b1000[3] - b1000[1])) / 1e6


def select_rows(rows: list, limit: int = 0, ids_from: str = "", seed: int = 0) -> list:
    """The same rows for every model: ids of an earlier result file, else the first `limit` rows."""
    if ids_from:
        by = {r.id: r for r in rows}
        keep = [p["id"] for p in json.load(open(ids_from))["per_row"]]
        return [by[i] for i in keep if i in by]
    if limit:
        return rows[:limit]
    import random

    rows = list(rows)
    random.Random(seed).shuffle(rows)  # full sets: a fixed seeded order, so a time budget cuts the same prefix for every model
    return rows


def load_slot_model(repo: str, model_path: str, quant: str = "none", device: str = "cuda"):
    """LocalSlotModel from a local snapshot. quant='nf4' builds the model with bitsandbytes 4-bit (LocalSlotModel.from_pretrained has no such option)."""
    sys.path.insert(0, repo)
    install_data_stub()
    import torch
    from slotread.client import load_config
    from slotread.local import LocalSlotModel

    if quant == "none":
        return LocalSlotModel.from_pretrained(model_path, device_map="cpu" if device == "cpu" else None)
    from transformers import AutoModelForImageTextToText, AutoProcessor, BitsAndBytesConfig

    cfg = BitsAndBytesConfig(load_in_4bit=True, bnb_4bit_quant_type="nf4", bnb_4bit_compute_dtype=torch.bfloat16)
    model = AutoModelForImageTextToText.from_pretrained(model_path, quantization_config=cfg, device_map={"": 0}, dtype=torch.bfloat16, attn_implementation="sdpa", low_cpu_mem_usage=True).eval()
    return LocalSlotModel(model, AutoProcessor.from_pretrained(model_path), load_config(model_path))


def summarize(rows: list, per: list[dict], extra: dict[str, Any]) -> dict[str, Any]:
    n = max(1, len(per))
    by: dict[str, dict[str, list[int]]] = {"platform": defaultdict(list), "source": defaultdict(list)}
    for r, p in zip(rows, per):
        by["platform"][r.platform].append(int(p["hit"]))
        by["source"][r.source].append(int(p["hit"]))
    return {
        "n": len(per), "accuracy": sum(p["hit"] for p in per) / n,
        "by_platform": {k: {"acc": sum(v) / len(v), "n": len(v)} for k, v in by["platform"].items()},
        "by_source": {k: {"acc": sum(v) / len(v), "n": len(v)} for k, v in by["source"].items()},
        **extra, "per_row": per,
    }


def run(a) -> dict[str, Any]:
    import torch
    from PIL import Image

    from .data_ground import load_rows

    rows = select_rows(load_rows([a.data], a.root), a.limit, a.ids_from)
    t_load = time.time()
    m = load_slot_model(a.repo, a.model, a.quant, a.device)
    from slotread.client import agent_user

    t_load = time.time() - t_load
    task = m.tasks["agent"]
    per, fails = [], 0
    t0 = time.time()
    ms_total = 0.0
    for i, r in enumerate(rows):
        if a.max_seconds and time.time() - t0 > a.max_seconds:
            print(f"[slot_eval] time budget reached after {len(per)} rows", flush=True)
            break
        try:
            im = Image.open(r.image).convert("RGB")
            lp, ms = m.read("agent", im, agent_user(r.instruction))
            d = task.decode(lp, m.arm)
            x, y = 1000 * d["x"], 1000 * d["y"]
            ok = r.bbox1000[0] <= x <= r.bbox1000[2] and r.bbox1000[1] <= y <= r.bbox1000[3]
            rec = {"id": r.id, "hit": bool(ok), "x": round(x, 1), "y": round(y, 1), "action": d["action"], "ms": round(ms, 1), "area": box_area(r.bbox1000)}
        except Exception as e:  # noqa: BLE001  (one bad image must not kill the run; counted as a miss and a failure)
            fails += 1
            rec = {"id": r.id, "hit": False, "error": repr(e)[:200], "area": box_area(r.bbox1000)}
        ms_total += rec.get("ms", 0.0)
        per.append(rec)
        if (i + 1) % 100 == 0:
            print(f"[slot_eval] {i + 1}/{len(rows)} acc {sum(p['hit'] for p in per) / len(per):.3f}", flush=True)
    n = max(1, len(per))
    extra = {
        "parse_fail_rate": fails / n, "click_action_rate": sum(p.get("action") == "click" for p in per) / n,
        "sec_per_sample": (time.time() - t0) / n, "forward_ms_mean": ms_total / n, "load_s": t_load,
        "name": a.name, "model": a.model, "quant": a.quant, "data": a.data,
        "peak_gb": torch.cuda.max_memory_allocated() / 1e9 if a.device == "cuda" and torch.cuda.is_available() else 0,
    }
    res = summarize(rows[: len(per)], per, extra)
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    json.dump(res, open(a.out, "w"))
    print(json.dumps({k: v for k, v in res.items() if k not in ("per_row", "by_source")}), flush=True)
    return res


def wilson(k: int, n: int, z: float = 1.96) -> tuple[float, float]:
    if n == 0:
        return 0.0, 0.0
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return c - h, c + h


def compare(data: list[str], ref: tuple[str, str], cands: list[tuple[str, str]]) -> str:
    from .data_ground import load_rows
    from .forgetting import mcnemar_exact

    area = {r.id: box_area(r.bbox1000) for r in load_rows(data, "")}
    lines = ["| model | n | accuracy [95% Wilson] | tiny (n) | small (n) | medium (n) | large (n) | parse fail | s/row | vs " + ref[0] + " (paired points (n); ref-only/cand-only right; McNemar p) |", "|---|---|---|---|---|---|---|---|---|---|"]
    rh = {p["id"]: int(p["hit"]) for p in json.load(open(ref[1]))["per_row"]}
    for name, path in [ref] + cands:
        d = json.load(open(path))
        hit = {p["id"]: int(p["hit"]) for p in d["per_row"]}
        own = {p["id"]: p["area"] for p in d["per_row"] if "area" in p}
        ids = list(hit)
        k = sum(hit.values())
        lo, hi = wilson(k, len(ids))
        bk: dict[str, list[int]] = {b: [] for b in BUCKETS}
        for i in ids:
            a = area.get(i, own.get(i))
            if a is not None:
                bk[bucket(a)].append(hit[i])
        cells = " | ".join(f"{100 * sum(v) / len(v):.1f} ({len(v)})" if v else "n/a" for v in bk.values())
        common = [i for i in ids if i in rh]
        if name == ref[0]:
            pair = "reference"
        elif not common:
            pair = "no common rows"
        else:
            x, y = [rh[i] for i in common], [hit[i] for i in common]
            n10, n01, p = mcnemar_exact(x, y)
            pair = f"{100 * (sum(y) - sum(x)) / len(common):+.1f} ({len(common)}); {n10}/{n01}; p={p:.3f}"
        lines.append(f"| {name} | {len(ids)} | {100 * k / max(1, len(ids)):.1f} [{100 * lo:.1f}, {100 * hi:.1f}] | {cells} | {100 * d.get('parse_fail_rate', 0):.1f}% | {d.get('sec_per_sample', 0):.2f} | {pair} |")
    return "\n".join(lines) + "\n"


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--repo", required=True, help="clone of github.com/infinitylogesh/GUI-Decisions")
    r.add_argument("--model", required=True, help="local snapshot dir of the merged model (with slotread_config.json)")
    r.add_argument("--name", required=True)
    r.add_argument("--data", required=True)
    r.add_argument("--root", default="")
    r.add_argument("--limit", type=int, default=0)
    r.add_argument("--ids-from", default="", help="a result json: use exactly its row ids (same rows as another arm)")
    r.add_argument("--quant", default="none", choices=["none", "nf4"])
    r.add_argument("--max-seconds", type=float, default=0, help="stop after this many seconds of scoring (the rows done are the first of a fixed seeded order)")
    r.add_argument("--device", default="cuda", choices=["cuda", "cpu"], help="cpu only for smoke tests while the GPU is busy")
    r.add_argument("--out", required=True)
    c = sub.add_parser("compare")
    c.add_argument("--data", nargs="+", required=True)
    c.add_argument("--ref", required=True, help="name=result.json")
    c.add_argument("--cand", action="append", default=[], help="name=result.json")
    c.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    if a.cmd == "run":
        from .common import set_seed

        set_seed(0)
        return run(a)

    def sp(s):
        return tuple(s.split("=", 1))

    txt = compare(a.data, sp(a.ref), [sp(s) for s in a.cand])
    open(a.out, "w").write(txt)
    print(txt)


if __name__ == "__main__":
    main()

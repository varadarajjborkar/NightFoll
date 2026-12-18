#!/usr/bin/env python3
"""Benchmark Loyal AI Bark 3.0 and Bark 3.0 Pro (Parakeet-TDT-0.6b-v3 fine-tunes, CC BY-NC 4.0).

Both run through PyTorch + transformers ParakeetForTDT (no ONNX export is published).
Needs the `bark` venv (torch, transformers 5.x). Weights: ~/nightfoll-data/voice/models/bark-3.0 and bark-3.0-pro.

Usage: bench_bark.py --variant bark|pro --device cpu|mps [--dtype float32|float16|bfloat16] --set commands|indian
"""
import argparse
import importlib.util
import json
import os
import resource
import time

import numpy as np
import torch

from common import DATA, load_set, read_audio, score

ap = argparse.ArgumentParser()
ap.add_argument("--variant", choices=["bark", "pro"], required=True)
ap.add_argument("--device", default="cpu")
ap.add_argument("--dtype", default="float32")
ap.add_argument("--set", required=True, choices=["commands", "indian", "user"])
ap.add_argument("--limit", type=int, default=0)
ap.add_argument("--threads", type=int, default=3)
ap.add_argument("--repeat", type=int, default=1)
a = ap.parse_args()
torch.set_num_threads(a.threads)
dtype = getattr(torch, a.dtype)
from transformers import AutoProcessor, ParakeetForTDT

t_load = time.perf_counter()
if a.variant == "bark":
    root = os.path.join(DATA, "models/bark-3.0")
    spec = importlib.util.spec_from_file_location("official_bark", os.path.join(root, "bark_loader.py"))
    loader = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loader)
    model = loader.load_model(os.path.join(root, "model.bark"), device=a.device, dtype=dtype)
    proc = AutoProcessor.from_pretrained("nvidia/parakeet-tdt-0.6b-v3")
    pad = 0.25
else:
    root = os.path.join(DATA, "models/bark-3.0-pro")
    proc = AutoProcessor.from_pretrained(root, local_files_only=True)
    model = ParakeetForTDT.from_pretrained(root, dtype=dtype, local_files_only=True).to(a.device).eval()
    pad = 0.25
load_s = time.perf_counter() - t_load


def run(wave):
    w = np.concatenate([np.zeros(int(pad * 16000), np.float32), wave])
    t0 = time.perf_counter()
    inp = proc([w], sampling_rate=16000, return_tensors="pt", padding=True)
    inp = {k: (v.to(a.device, dtype) if v.dtype.is_floating_point else v.to(a.device)) for k, v in inp.items()}
    with torch.inference_mode():
        out = model.generate(**inp)
    ids = out.sequences if hasattr(out, "sequences") else out
    if a.device == "mps":
        torch.mps.synchronize()
    text = proc.batch_decode(ids, skip_special_tokens=True)[0].strip()
    return text, time.perf_counter() - t0


rows = load_set(a.set, a.limit)
run(read_audio(rows[0]["path"]))
hyps, lats, dur = [], [], 0.0
t_all = time.perf_counter()
for r in rows:
    au = read_audio(r["path"])
    h, lat = run(au)
    for _ in range(a.repeat - 1):
        lat = min(lat, run(au)[1])
    hyps.append(h)
    lats.append(lat)
    dur += len(au) / 16000
wall = time.perf_counter() - t_all
name = f"bark-{a.variant}-{a.device}-{a.dtype}"
res = score(rows, hyps)
res.update({"engine": name, "set": a.set, "n": len(rows), "load_s": round(load_s, 1), "rtf": round(wall / dur, 3),
            "lat_p50_ms": round(1000 * float(np.percentile(lats, 50))),
            "lat_p95_ms": round(1000 * float(np.percentile(lats, 95))),
            "peak_rss_mb": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e6)})
out = os.path.join(DATA, "results", f"{name}_{a.set}.json")
json.dump({"summary": res, "hyps": [{"id": r["id"], "ref": r["text"], "hyp": h} for r, h in zip(rows, hyps)]}, open(out, "w"), indent=1)
print(json.dumps(res))

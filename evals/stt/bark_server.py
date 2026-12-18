#!/usr/bin/env python3
"""Local STT sidecar for Bark 3.0 Pro (PyTorch). Used by nf-voice's HttpBackend.

POST /transcribe with a raw little-endian float32 mono 16 kHz body, reply {"text": "..."}.
GET /health replies {"ok": true, "model": ...}. Binds 127.0.0.1 only.

Mac:     python bark_server.py --device mps --dtype bfloat16
Windows: python bark_server.py --device cuda --dtype bfloat16   (or --device cpu --dtype float32)
Needs the `bark` venv (torch, transformers 5.x) and weights in ~/nightfoll-data/voice/models/bark-3.0-pro.
License of the weights is CC BY-NC 4.0 (experimental, non-commercial).
"""
import argparse
import json
import os
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import numpy as np
import torch
from transformers import AutoProcessor, ParakeetForTDT

ap = argparse.ArgumentParser()
ap.add_argument("--model", default=os.path.expanduser("~/nightfoll-data/voice/models/bark-3.0-pro"))
ap.add_argument("--device", default="mps")
ap.add_argument("--dtype", default="bfloat16")
ap.add_argument("--port", type=int, default=8765)
ap.add_argument("--threads", type=int, default=3)
a = ap.parse_args()
torch.set_num_threads(a.threads)
dtype = getattr(torch, a.dtype)
proc = AutoProcessor.from_pretrained(a.model, local_files_only=True)
model = ParakeetForTDT.from_pretrained(a.model, dtype=dtype, local_files_only=True).to(a.device).eval()
lock = threading.Lock()


def transcribe(wave):
    w = np.concatenate([np.zeros(4000, np.float32), wave.astype(np.float32)])
    inp = proc([w], sampling_rate=16000, return_tensors="pt", padding=True)
    inp = {k: (v.to(a.device, dtype) if v.dtype.is_floating_point else v.to(a.device)) for k, v in inp.items()}
    with lock, torch.inference_mode():
        out = model.generate(**inp)
    ids = out.sequences if hasattr(out, "sequences") else out
    return proc.batch_decode(ids, skip_special_tokens=True)[0].strip()


class H(BaseHTTPRequestHandler):
    def _send(self, obj, code=200):
        b = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        self._send({"ok": True, "model": os.path.basename(a.model), "device": a.device})

    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0))
        raw = self.rfile.read(n)
        wave = np.frombuffer(raw[: len(raw) // 4 * 4], dtype="<f4")
        self._send({"text": transcribe(wave) if len(wave) >= 1600 else ""})

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    transcribe(np.zeros(16000, np.float32))  # warm up
    print(f"bark server ready on 127.0.0.1:{a.port}", flush=True)
    ThreadingHTTPServer(("127.0.0.1", a.port), H).serve_forever()

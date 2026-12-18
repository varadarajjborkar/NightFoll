#!/usr/bin/env python3
"""Benchmark whisper.cpp through its HTTP server (model loaded once, Metal on by default).

Starts `whisper-server`, posts each wav to /inference, measures latency (request to
transcript, which is the offline decode time after end of speech) and the server's peak
RSS via ps polling. Optional --prompt passes an initial prompt (vocabulary biasing).

Usage: bench_whisper.py --model ~/nightfoll-data/voice/models/whisper/ggml-small.en-q5_1.bin --name whisper-small.en-q5 --set commands [--no-gpu] [--prompt "..."]
"""
import argparse
import json
import os
import subprocess
import threading
import time

import numpy as np
import requests

from common import DATA, load_set, score

PORT = 8187


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--name", required=True)
    ap.add_argument("--set", required=True, choices=["commands", "indian", "user"])
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--no-gpu", action="store_true")
    ap.add_argument("--prompt", default="")
    a = ap.parse_args()
    cmd = ["whisper-server", "-m", os.path.expanduser(a.model), "--port", str(PORT), "-t", str(a.threads),
           "-l", "en", "-nt"]
    if a.no_gpu:
        cmd.append("-ng")
    srv = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    peak = [0]
    stop = threading.Event()

    def poll():
        while not stop.is_set():
            out = subprocess.run(["ps", "-o", "rss=", "-p", str(srv.pid)], capture_output=True, text=True).stdout.strip()
            if out:
                peak[0] = max(peak[0], int(out))
            time.sleep(0.2)
    threading.Thread(target=poll, daemon=True).start()
    try:
        for _ in range(100):
            try:
                requests.get(f"http://127.0.0.1:{PORT}/", timeout=1)
                break
            except Exception:
                time.sleep(0.5)
        rows = load_set(a.set, a.limit)

        def run(path):
            with open(path, "rb") as f:
                t0 = time.perf_counter()
                r = requests.post(f"http://127.0.0.1:{PORT}/inference", files={"file": f},
                                  data={"response_format": "json", "temperature": "0", "prompt": a.prompt}, timeout=300)
                return r.json().get("text", "").strip(), time.perf_counter() - t0
        run(rows[0]["path"])
        hyps, lats = [], []
        t_all = time.perf_counter()
        durs = 0.0
        import soundfile as sf
        for r in rows:
            h, lat = run(r["path"])
            hyps.append(h)
            lats.append(lat)
            durs += sf.info(r["path"]).duration
        wall = time.perf_counter() - t_all
        res = score(rows, hyps)
        res.update({"engine": a.name, "set": a.set, "n": len(rows), "rtf": round(wall / durs, 3),
                    "lat_p50_ms": round(1000 * float(np.percentile(lats, 50))),
                    "lat_p95_ms": round(1000 * float(np.percentile(lats, 95))),
                    "peak_rss_mb": round(peak[0] / 1024)})
        out = os.path.join(DATA, "results", f"{a.name}_{a.set}.json")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        json.dump({"summary": res, "hyps": [{"id": r["id"], "ref": r["text"], "hyp": h} for r, h in zip(rows, hyps)]},
                  open(out, "w"), indent=1)
        print(json.dumps(res))
    finally:
        stop.set()
        srv.terminate()


if __name__ == "__main__":
    main()

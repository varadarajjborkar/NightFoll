#!/usr/bin/env python3
"""Run one STT engine over a test set and write a result json.

Engines: moonshine-tiny|small|medium (streaming), parakeet (sherpa-onnx offline TDT int8).
Parakeet is the only engine now; the Whisper and Bark scripts were removed (listen session 1).
Latency = time from the last audio sample being handed over to the final transcript.
Moonshine is fed 100 ms chunks (its internal 0.5 s update cadence runs on audio time,
so earlier passes are already done at end of speech); offline engines decode after end
of speech, so their latency is the whole decode.

Usage: bench.py --engine parakeet --set commands [--limit N] [--threads 3]
"""
import argparse
import json
import os
import resource
import time

import numpy as np

from common import DATA, load_set, read_audio, score

CHUNK = 1600


def moonshine_runner(size, threads):
    import moonshine_voice as m
    arch = {"tiny": m.ModelArch.TINY_STREAMING, "small": m.ModelArch.SMALL_STREAMING,
            "medium": m.ModelArch.MEDIUM_STREAMING}[size]
    path, arch = m.get_model_for_language("en", arch)
    tr = m.Transcriber(path, arch, update_interval=0.5, options={"max_threads": threads} if False else None)

    def run(audio):
        st = tr.create_stream(update_interval=0.5) if hasattr(tr, "create_stream") else None
        st.start()
        n = len(audio)
        cut = max(0, n - CHUNK)
        for i in range(0, cut, CHUNK):
            st.add_audio(audio[i:min(i + CHUNK, cut)].tolist(), 16000)
        t0 = time.perf_counter()
        st.add_audio(audio[cut:].tolist(), 16000)
        res = st.stop()
        lat = time.perf_counter() - t0
        text = " ".join(l.text for l in res.lines) if res else ""
        st.close()
        return text, lat
    return run


def parakeet_runner(threads, model="parakeet-v3-int8"):
    import sherpa_onnx
    d = os.path.join(DATA, "models", model)
    rec = sherpa_onnx.OfflineRecognizer.from_transducer(
        encoder=f"{d}/encoder.int8.onnx", decoder=f"{d}/decoder.int8.onnx",
        joiner=f"{d}/joiner.int8.onnx", tokens=f"{d}/tokens.txt",
        num_threads=threads, model_type="nemo_transducer", decoding_method="greedy_search")

    def run(audio):
        t0 = time.perf_counter()
        s = rec.create_stream()
        s.accept_waveform(16000, audio)
        rec.decode_stream(s)
        lat = time.perf_counter() - t0
        return s.result.text, lat
    return run


def nemotron_runner(threads, model="nemotron-160ms-int8"):
    """Cache-aware streaming FastConformer-transducer through sherpa-onnx OnlineRecognizer."""
    import sherpa_onnx
    d = os.path.join(DATA, "models", model)
    rec = sherpa_onnx.OnlineRecognizer.from_transducer(
        encoder=f"{d}/encoder.int8.onnx", decoder=f"{d}/decoder.int8.onnx",
        joiner=f"{d}/joiner.int8.onnx", tokens=f"{d}/tokens.txt",
        num_threads=threads, sample_rate=16000, feature_dim=128, decoding_method="greedy_search",
        model_type="nemo_transducer")

    def run(audio):
        s = rec.create_stream()
        n = len(audio)
        cut = max(0, n - CHUNK)
        for i in range(0, cut, CHUNK):
            s.accept_waveform(16000, audio[i:min(i + CHUNK, cut)])
            while rec.is_ready(s):
                rec.decode_stream(s)
        t0 = time.perf_counter()
        s.accept_waveform(16000, audio[cut:])
        s.accept_waveform(16000, np.zeros(8000, dtype=np.float32))  # flush right context
        s.input_finished()
        while rec.is_ready(s):
            rec.decode_stream(s)
        lat = time.perf_counter() - t0
        return rec.get_result(s), lat
    return run


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--engine", required=True)
    ap.add_argument("--set", required=True, choices=["commands", "indian", "user"])
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--threads", type=int, default=3)
    ap.add_argument("--repeat", type=int, default=1, help="decode each clip N times, keep the fastest latency (filters CPU contention)")
    ap.add_argument("--out", default=None)
    a = ap.parse_args()
    t_load = time.perf_counter()
    if a.engine.startswith("moonshine-"):
        run = moonshine_runner(a.engine.split("-")[1], a.threads)
    elif a.engine == "parakeet":
        run = parakeet_runner(a.threads)
    elif a.engine == "parakeet-v2":
        run = parakeet_runner(a.threads, "parakeet-v2-int8")
    elif a.engine == "nemotron":
        run = nemotron_runner(a.threads)
    else:
        raise SystemExit("unknown engine")
    load_s = time.perf_counter() - t_load
    rows = load_set(a.set, a.limit)
    run(read_audio(rows[0]["path"]))  # warm up
    hyps, lats, durs = [], [], []
    t_all = time.perf_counter()
    cpu0 = time.process_time()
    for r in rows:
        au = read_audio(r["path"])
        h, lat = run(au)
        for _ in range(a.repeat - 1):
            h2, l2 = run(au)
            lat = min(lat, l2)
        hyps.append(h)
        lats.append(lat)
        durs.append(len(au) / 16000)
    wall = time.perf_counter() - t_all
    cpu = time.process_time() - cpu0
    res = score(rows, hyps)
    res.update({"engine": a.engine, "set": a.set, "n": len(rows), "load_s": round(load_s, 2),
                "rtf": round(wall / sum(durs), 3), "cpu_rtf": round(cpu / sum(durs), 3),
                "lat_p50_ms": round(1000 * float(np.percentile(lats, 50))),
                "lat_p95_ms": round(1000 * float(np.percentile(lats, 95))),
                "peak_rss_mb": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e6)})
    out = a.out or os.path.join(DATA, "results", f"{a.engine}_{a.set}.json")
    os.makedirs(os.path.dirname(out), exist_ok=True)
    json.dump({"summary": res, "hyps": [{"id": r["id"], "ref": r["text"], "hyp": h} for r, h in zip(rows, hyps)]},
              open(out, "w"), indent=1)
    print(json.dumps(res))


if __name__ == "__main__":
    main()

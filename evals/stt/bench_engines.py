#!/usr/bin/env python3
"""Decode a folder of 16 kHz WAV fixtures with whisper-server (whisper.cpp, Metal), with and
without an initial prompt, and print transcript and latency per file.

Fixtures are made with `say -o x.aiff` (writes a file, plays nothing) and
`afconvert -f WAVE -d LEI16@16000 -c 1`. Parakeet numbers
come from `voice-demo --mode ptt --wav ...` (decode time of the single partial).

Usage: bench_engines.py --model MODEL.bin --fixtures DIR [--audio-ctx 512] [--prompt TEXT]
       [--beam 1] [--threads 4] [--port 8197]
"""
import argparse
import glob
import json
import os
import subprocess
import time
import urllib.request
import uuid


def post(port, path, prompt):
    boundary = uuid.uuid4().hex
    parts = []
    data = open(path, "rb").read()
    parts.append(
        f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="a.wav"\r\n'
        "Content-Type: audio/wav\r\n\r\n".encode() + data + b"\r\n"
    )
    fields = {"response_format": "json", "temperature": "0.0"}
    if prompt:
        fields["prompt"] = prompt
    for k, v in fields.items():
        parts.append(
            f'--{boundary}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n'.encode()
        )
    parts.append(f"--{boundary}--\r\n".encode())
    req = urllib.request.Request(
        f"http://127.0.0.1:{port}/inference",
        data=b"".join(parts),
        headers={"Content-Type": f"multipart/form-data; boundary={boundary}"},
    )
    t0 = time.time()
    out = json.load(urllib.request.urlopen(req, timeout=60))
    return out["text"].strip(), int((time.time() - t0) * 1000)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--fixtures", required=True)
    ap.add_argument("--audio-ctx", type=int, default=512)
    ap.add_argument("--prompt", default="")
    ap.add_argument("--beam", type=int, default=1)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--port", type=int, default=8197)
    a = ap.parse_args()
    cmd = ["whisper-server", "-m", os.path.expanduser(a.model), "--port", str(a.port),
           "-t", str(a.threads), "-l", "en", "-nt", "-ac", str(a.audio_ctx),
           "-bs", str(a.beam), "-bo", str(a.beam), "--suppress-nst"]
    srv = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(60):
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{a.port}/", timeout=1)
                break
            except Exception:
                time.sleep(0.5)
        files = sorted(glob.glob(os.path.join(a.fixtures, "*.wav")))
        post(a.port, files[0], "")  # warm up
        for f in files:
            t, ms = post(a.port, f, a.prompt)
            print(f"{os.path.basename(f)}\t{ms}\t{t}")
    finally:
        srv.terminate()


if __name__ == "__main__":
    main()

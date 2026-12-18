#!/usr/bin/env python3
"""Record the NightFoll command phrases in your own voice, for the final accuracy check.

Run this yourself in a quiet room (it uses the microphone; nothing else is played).
For each phrase: read it, press Enter, speak it naturally, press Enter again to stop.
Commands while prompted: Enter = start/stop, r = redo the last phrase, s = skip, q = quit and keep progress.
Re-running resumes where you stopped. Output (never committed):
  ~/nightfoll-data/voice/user/<id>.wav   16 kHz mono 16-bit
  ~/nightfoll-data/voice/user/manifest.jsonl   rows compatible with evals/stt/common.py (set "user")

Setup: python3 -m venv ~/nightfoll-data/venvs/rec && ~/nightfoll-data/venvs/rec/bin/pip install sounddevice soundfile numpy
Then:  ~/nightfoll-data/venvs/rec/bin/python evals/stt/record_user.py [--n 150] [--device N]
"""
import argparse
import json
import os
import random
import sys
import threading

import numpy as np
import sounddevice as sd
import soundfile as sf

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.expanduser("~/nightfoll-data/voice/user")
SR = 16000


def record_until_enter(device):
    frames = []

    def cb(indata, n, t, status):
        frames.append(indata.copy())
    with sd.InputStream(samplerate=SR, channels=1, dtype="float32", device=device, callback=cb):
        input("  recording... press Enter to stop ")
    return np.concatenate(frames)[:, 0] if frames else np.zeros(0, dtype="float32")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=150)
    ap.add_argument("--device", type=int, default=None, help="input device index (see --list)")
    ap.add_argument("--list", action="store_true")
    a = ap.parse_args()
    if a.list:
        print(sd.query_devices())
        return
    os.makedirs(OUT, exist_ok=True)
    rows = [json.loads(l) for l in open(os.path.join(HERE, "commands.jsonl"))]
    random.Random(5).shuffle(rows)
    rows = rows[:a.n]
    man_path = os.path.join(OUT, "manifest.jsonl")
    done = {json.loads(l)["id"] for l in open(man_path)} if os.path.exists(man_path) else set()
    todo = [r for r in rows if r["id"] not in done]
    print(f"{len(done)} done, {len(todo)} to go. Speak naturally, as you would to the assistant.")
    for i, r in enumerate(todo):
        while True:
            print(f"\n[{len(done) + i + 1}/{len(rows)}]  {r['text']}")
            cmd = input("  Enter to start (r/s/q) ").strip().lower()
            if cmd == "q":
                return
            if cmd == "s":
                break
            audio = record_until_enter(a.device)
            if len(audio) < SR * 0.3:
                print("  too short, try again")
                continue
            peak = float(np.abs(audio).max())
            if peak < 0.02:
                print("  very quiet, check the microphone; try again")
                continue
            path = os.path.join(OUT, r["id"] + ".wav")
            sf.write(path, audio, SR, subtype="PCM_16")
            ok = input("  keep? [Enter=yes, r=redo] ").strip().lower()
            if ok == "r":
                continue
            with open(man_path, "a") as f:
                f.write(json.dumps({"id": r["id"], "text": r["text"], "entities": r["entities"],
                                    "dur": round(len(audio) / SR, 2)}) + "\n")
            break
    print("\nAll done. Score with: python evals/stt/bench.py --engine parakeet --set user")


if __name__ == "__main__":
    try:
        main()
    except (KeyboardInterrupt, EOFError):
        sys.exit(0)

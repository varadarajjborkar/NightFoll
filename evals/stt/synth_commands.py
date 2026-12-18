#!/usr/bin/env python3
"""Synthesise the command set with the macOS en_IN voices (Aman, Rishi, Tara).

Writes 16 kHz mono wav files to ~/nightfoll-data/voice/commands/. Test audio only;
never committed. Apple voices are used purely to produce test stimuli.

Usage: python3 synth_commands.py [--manifest commands.jsonl]
"""
import argparse
import json
import os
import subprocess

OUT = os.path.expanduser("~/nightfoll-data/voice/commands")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--manifest", default=os.path.join(os.path.dirname(__file__), "commands.jsonl"))
    args = ap.parse_args()
    os.makedirs(OUT, exist_ok=True)
    n = 0
    for line in open(args.manifest):
        r = json.loads(line)
        path = os.path.join(OUT, r["id"] + ".wav")
        if os.path.exists(path):
            continue
        subprocess.run(["say", "-v", r["voice"], "-r", str(r["rate"]), "-o", path,
                        "--data-format=LEI16@16000", r["text"]], check=True)
        n += 1
    print("synthesised", n, "files into", OUT)


if __name__ == "__main__":
    main()

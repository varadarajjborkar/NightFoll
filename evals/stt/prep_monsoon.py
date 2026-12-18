#!/usr/bin/env python3
"""Extract an Indian-English subset from the Monsoon en-IN open test set (CC BY 4.0).

Source: VoiceArena/MonsoonASR-Open-ASR-leaderboard-en-IN, first parquet shard
(downloaded to ~/nightfoll-data/voice/monsoon). Writes 16 kHz wav files to
~/nightfoll-data/voice/indian_en/ and a manifest (id, text, speaker metadata) next
to this script. Svarah (ai4bharat/Svarah) is gated on Hugging Face; Monsoon is open
and has more speakers, so it is the default accent set.

Usage: python3 prep_monsoon.py [--n 150]
"""
import argparse
import io
import json
import math
import os
import random

import pyarrow.parquet as pq
import soundfile as sf
from scipy.signal import resample_poly

SRC = os.path.expanduser("~/nightfoll-data/voice/monsoon/data/test-00000-of-00004.parquet")
OUT = os.path.expanduser("~/nightfoll-data/voice/indian_en")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=150)
    ap.add_argument("--manifest", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "indian_en.jsonl"))
    args = ap.parse_args()
    os.makedirs(OUT, exist_ok=True)
    tbl = pq.read_table(SRC).to_pylist()
    random.seed(11)
    rows = random.sample(tbl, min(args.n, len(tbl)))
    with open(args.manifest, "w") as f:
        for r in rows:
            audio, sr = sf.read(io.BytesIO(r["audio"]["bytes"]), dtype="float32")
            if audio.ndim > 1:
                audio = audio.mean(1)
            if sr != 16000:
                g = math.gcd(sr, 16000)
                audio = resample_poly(audio, 16000 // g, sr // g).astype("float32")
                sr = 16000
            sf.write(os.path.join(OUT, r["id"] + ".wav"), audio, sr, subtype="PCM_16")
            f.write(json.dumps({"id": r["id"], "text": r["text"], "gender": r["gender"],
                                "native_state": r["native_state"], "dur": round(len(audio) / sr, 2)}) + "\n")
    print(len(rows), "clips ->", OUT)


if __name__ == "__main__":
    main()

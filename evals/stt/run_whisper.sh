#!/bin/sh
# whisper.cpp runs (Metal). Usage: run_whisper.sh [extra args passed to bench_whisper.py]
cd "$(dirname "$0")"
M=$HOME/nightfoll-data/voice/models/whisper
for s in commands indian; do
  python bench_whisper.py --model $M/ggml-large-v3-turbo-q5_0.bin --name whisper-large-v3-turbo-q5 --set $s "$@" || echo FAIL
  python bench_whisper.py --model $M/ggml-small.en-q5_1.bin --name whisper-small.en-q5 --set $s "$@" || echo FAIL
done

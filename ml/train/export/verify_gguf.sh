#!/usr/bin/env bash
# Prove a GGUF loads and answers. Needs a llama.cpp build with llama-cli (CPU build is fine for a one-line check).
#   export/verify_gguf.sh <model.gguf>
set -euo pipefail
lcpp="${LLAMA_CPP_DIR:-$HOME/llama.cpp}"
if [ ! -x "$lcpp/build/bin/llama-cli" ]; then cmake --build "$lcpp/build" --target llama-cli -j"$(nproc)" >/dev/null; fi
"$lcpp/build/bin/llama-cli" -m "$1" -p "<|im_start|>user\nSay OK.<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n" -n 8 --no-warmup -ngl 0 -no-cnv 2>&1 | tail -5

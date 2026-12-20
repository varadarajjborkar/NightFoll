#!/usr/bin/env bash
# Convert a merged HF checkpoint to GGUF Q4_K_M (plus Q5_K_M if QUANTS says so) and an mmproj for llama.cpp.
#   export/to_gguf.sh <merged_dir> <out_dir> <name>
# Needs git, cmake, a C++ compiler and python with the repo's venv (gguf is pinned in pyproject extras export-gpu).
# llama.cpp is cloned shallow into $LLAMA_CPP_DIR (default ~/llama.cpp) and only llama-quantize is built (CPU, fast).
set -euo pipefail
merged="${1:?merged dir}"; out="${2:?out dir}"; name="${3:?model name}"
quants="${QUANTS:-Q4_K_M}"
lcpp="${LLAMA_CPP_DIR:-$HOME/llama.cpp}"
mkdir -p "$out"
if [ ! -d "$lcpp" ]; then git clone --depth 1 https://github.com/ggml-org/llama.cpp "$lcpp"; fi
if [ ! -x "$lcpp/build/bin/llama-quantize" ]; then
  cmake -S "$lcpp" -B "$lcpp/build" -DGGML_CUDA=OFF -DLLAMA_CURL=OFF -DCMAKE_BUILD_TYPE=Release >/dev/null
  cmake --build "$lcpp/build" --target llama-quantize -j"$(nproc 2>/dev/null || sysctl -n hw.ncpu)" >/dev/null
fi
python "$lcpp/convert_hf_to_gguf.py" "$merged" --outtype bf16 --outfile "$out/$name-bf16.gguf"
python "$lcpp/convert_hf_to_gguf.py" "$merged" --mmproj --outtype f16 --outfile "$out/$name-mmproj-f16.gguf"
for q in $quants; do
  "$lcpp/build/bin/llama-quantize" "$out/$name-bf16.gguf" "$out/$name-$q.gguf" "$q"
done
rm -f "$out/$name-bf16.gguf"   # keep disk small; the merged HF folder is the master copy
ls -la "$out"

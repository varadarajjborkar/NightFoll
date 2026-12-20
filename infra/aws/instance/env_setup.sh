#!/usr/bin/env bash
# Python environment for training on the GPU host. Versions come from ml/train/pyproject.toml (pinned).
set -euo pipefail
export HF_HOME=/opt/nf/hf PATH=/root/.local/bin:$PATH
mkdir -p /opt/nf/hf
if ! command -v uv >/dev/null; then curl -LsSf https://astral.sh/uv/install.sh | sh; export PATH=/root/.local/bin:$PATH; fi
uv venv /opt/nf/venv --python 3.12
. /opt/nf/venv/bin/activate
uv pip install -e "/opt/nf/code/ml/train[train]"
# optional fast kernels: prebuilt wheel only (no nvcc build on the host); transformers falls back to kernels-hub or PyTorch
uv pip install --only-binary=:all: causal-conv1d 2>&1 | tail -2 || echo "causal-conv1d wheel not available, using fallback"
python - <<'PY'
import torch, transformers, trl, peft
print("torch", torch.__version__, "cuda", torch.version.cuda, "avail", torch.cuda.is_available(), torch.cuda.get_device_name(0))
print("transformers", transformers.__version__, "trl", trl.__version__, "peft", peft.__version__)
from nf_train.modeling import fast_path_report
print("fast paths", fast_path_report())
PY

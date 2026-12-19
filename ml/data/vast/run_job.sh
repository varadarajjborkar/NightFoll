#!/bin/bash
# Run one data job (ml/data/kaggle/run_job.py) on the Vast.ai box, CPU only, capped at 12 vCPU.
#   bash /workspace/data/code/ml/data/vast/run_job.sh groundcua
# Detached and resumable: setsid nohup bash run_job.sh <job> >> /workspace/data/logs/<job>.out 2>&1 &
# Never touches the GPU or /workspace/train. Re-run the same command after a stop: finished files are skipped.
set -u
JOB="$1"
D=/workspace/data
mkdir -p "$D/logs" "$D/work"
cd "$D"
export NF_HOST=vast NF_WORKERS="${NF_WORKERS:-12}" NF_PROCS="${NF_PROCS:-8}" CUDA_VISIBLE_DEVICES=""
export HF_HUB_DISABLE_TELEMETRY=1 OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
[ -x "$D/venv/bin/python" ] || python3 -m venv "$D/venv"
SRC="$(cd "$(dirname "$0")/.." && pwd)"
exec nice -n 10 taskset -c 224-235 "$D/venv/bin/python" "$SRC/kaggle/run_job.py" "$JOB"

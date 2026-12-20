#!/usr/bin/env bash
# Run a NightFoll job (ab, ground) on any Linux box with CUDA GPUs: a rented Vast.ai / GridShare / AWS machine, Ubuntu 24.04, NVIDIA driver installed.
#
#   scp -r this repo (or git clone) to the box, then:
#   NF_INPUT=/data/input NF_WORK=/data/work bash infra/kaggle/run_box.sh ab
#
# Inputs: NF_INPUT is a folder that plays the role of /kaggle/input. Put the same folders in it that the Kaggle kernel gets:
#   planner/ and ab/            from the dataset varadarajborkar/nightfoll-planner (scp from ~/nightfoll-data/datasets/{planner,ab} on the Mac)
#   <job>/<name>.jsonl + images the nfdata-* kernel outputs (download with `kaggle kernels output`, or rsync from a Kaggle-fed mirror)
# Outputs: NF_WORK (status.json, logs/, runs/, results/). Optional: NF_SYNC=s3://bucket/prefix or user@host:dir is synced every 10 minutes and at the end.
# Resumable: rerun the same command after a crash, done stages are skipped and SFT resumes from the newest checkpoint.
# Tuning env: NF_AB_ROWS, NF_TEACHER_ROWS, NF_EVAL_LIMIT, NF_GROUND_ROWS, NF_GROUND_DDP, NF_BUDGET_MIN (default 700). No credentials are read except HF_TOKEN if you export it.
set -euo pipefail
JOB=${1:?job name: ab or ground}
HERE=$(cd "$(dirname "$0")/../.." && pwd)
export NF_REPO=$HERE NF_WORK=${NF_WORK:-$HERE/work} NF_INPUT=${NF_INPUT:-$HERE/input} NF_TEMP=${NF_TEMP:-/tmp/nf}
mkdir -p "$NF_WORK" "$NF_INPUT" "$NF_TEMP"
nvidia-smi -L || { echo "no NVIDIA GPU visible"; exit 2; }
if [ ! -d "$HERE/.venv" ]; then
  python3 -m venv "$HERE/.venv"
  "$HERE/.venv/bin/pip" install -q --upgrade pip
  "$HERE/.venv/bin/pip" install -q torch torchvision --index-url https://download.pytorch.org/whl/cu128
fi
. "$HERE/.venv/bin/activate"
sync_out() {
  [ -n "${NF_SYNC:-}" ] || return 0
  case "$NF_SYNC" in
    s3://*) aws s3 sync "$NF_WORK" "$NF_SYNC" --exclude "repo/*" --exclude "*/checkpoint-*/optimizer.pt" --only-show-errors ;;
    *) rsync -a --exclude repo --exclude 'checkpoint-*/optimizer.pt' "$NF_WORK/" "$NF_SYNC/" ;;
  esac
}
( while sleep 600; do sync_out || true; done ) & SYNC_PID=$!
trap 'kill $SYNC_PID 2>/dev/null; sync_out || true' EXIT
python - <<PY
import os
exec(open(os.path.join(os.environ["NF_REPO"], "infra/kaggle/runner.py")).read())
run_job("$JOB")
PY

#!/usr/bin/env bash
# Free pipeline smoke on the RTX 4060 laptop, run FROM the Mac:   bash infra/laptop/train_smoke.sh
# Takes the GPU from the model host (schtasks), runs a few SFT and GRPO steps with Holo-3.1-0.8B inside WSL as a systemd --user unit
# (survives SSH, never wsl --shutdown), and always gives the GPU back. Refuses to start if Windows has under 3 GB of RAM available.
# Write the take and give-back times in the project notes. Do not touch other processes on the laptop.
set -euo pipefail
H=nightfoll-gpu
ps() { ssh "$H" "powershell -NoProfile -Command \"$1\""; }
free_mb=$(ps '[int]((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory/1024)' | tr -d '\r')
echo "Windows available RAM: ${free_mb} MB"
[ "$free_mb" -ge 3072 ] || { echo "refusing: need at least 3 GB available (data downloads are running?)"; exit 2; }
echo "taking the GPU at $(date -u +%FT%TZ)"
restore() { echo "giving the GPU back at $(date -u +%FT%TZ)"; ssh "$H" 'schtasks /Run /TN nightfoll-model-host' || true; }
trap restore EXIT
ssh "$H" 'schtasks /End /TN nightfoll-model-host' || true
sleep 5
JOB='cd ~/nf/ml/train && . ~/nf/venv/bin/activate && python scripts/make_smoke_hf.py --out ~/nightfoll-data/datasets/smoke_hf --n-train 64 --n-val 8 --n-plan 50 && python -m nf_train.sft --config configs/laptop_smoke_ground.yaml && python -m nf_train.grpo --config configs/laptop_smoke_ground_grpo.yaml'
ssh "$H" "wsl -d Ubuntu -e bash -c \"export XDG_RUNTIME_DIR=/run/user/1000; systemd-run --user --unit nf-train-smoke --wait --collect -p MemoryMax=6500M bash -lc '$JOB' > ~/nightfoll-data/logs/train_smoke.log 2>&1; tail -40 ~/nightfoll-data/logs/train_smoke.log\""
# pause rule: if Windows available RAM drops under 2 GB while the unit runs, stop it:  ssh nightfoll-gpu "wsl -d Ubuntu -e systemctl --user stop nf-train-smoke"

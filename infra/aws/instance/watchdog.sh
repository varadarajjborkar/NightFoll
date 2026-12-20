#!/usr/bin/env bash
# Runs on the GPU instance as a systemd service. Shuts the instance down (which terminates it) when:
#   1. the max-runtime cap is reached (NF_MAX_MIN from job.env), or
#   2. GPU utilization stays under 5% for 20 minutes while a GPU phase is active (/opt/nf/gpu_phase exists), or
#   3. the job finished (/opt/nf/DONE exists) and the final sync is complete.
# Before every shutdown it syncs results to S3. Every 5 minutes it also syncs, so a hard stop loses little.
set -uo pipefail
source /opt/nf/job.env
export AWS_DEFAULT_REGION=$NF_REGION
START=$(stat -c %Y /opt/nf/job.env)
IDLE=0
LAST_SYNC=0
log() { echo "[$(date -u +%FT%TZ)] watchdog: $*" | tee -a /opt/nf/out/watchdog.log; }
mkdir -p /opt/nf/out
while true; do
  now=$(date +%s)
  if [ $((now - LAST_SYNC)) -ge 300 ]; then bash /opt/nf/instance/sync_out.sh >/dev/null 2>&1; LAST_SYNC=$now; fi
  if [ -f /opt/nf/DONE ]; then log "job done, final sync and shutdown"; bash /opt/nf/instance/sync_out.sh; shutdown -h now; exit 0; fi
  if [ $((now - START)) -ge $((NF_MAX_MIN * 60 - 180)) ]; then log "max runtime ${NF_MAX_MIN} min reached"; bash /opt/nf/instance/sync_out.sh; shutdown -h now; exit 0; fi
  if [ -f /opt/nf/gpu_phase ]; then
    util=$(nvidia-smi --query-gpu=utilization.gpu --format=csv,noheader,nounits 2>/dev/null | head -1 | tr -d ' ')
    util=${util:-0}
    if [ "$util" -lt 5 ]; then IDLE=$((IDLE + 1)); else IDLE=0; fi
    if [ $IDLE -ge 40 ]; then log "GPU util under 5% for 20 min"; bash /opt/nf/instance/sync_out.sh; shutdown -h now; exit 0; fi
  else
    IDLE=0
  fi
  sleep 30
done

#!/usr/bin/env bash
# NightFoll spend guard for a Vast.ai instance. Runs on the box itself.
# Stops this instance (GPU billing ends, disk is kept) when:
#   1. the hard deadline passes (budget cap), or
#   2. the GPU has been idle for IDLE_MIN minutes after the initial grace period.
# Override: touch /root/nf_keepalive to suppress the idle rule (not the deadline).
# Log: /root/nf_watchdog.log
set -u
DEADLINE_EPOCH="${1:?deadline epoch}"
IDLE_MIN="${IDLE_MIN:-25}"
GRACE_MIN="${GRACE_MIN:-60}"
LOG=/root/nf_watchdog.log
start=$(date +%s)
idle_since=""
envval() { tr '\0' '\n' < /proc/1/environ | sed -n "s/^$1=//p" | head -1; }
stop_self() {
  echo "$(date -u +%FT%TZ) STOP: $1" >> "$LOG"
  sync
  local key id
  key="$(envval CONTAINER_API_KEY)"; id="$(envval CONTAINER_ID)"
  curl -s -X PUT "https://console.vast.ai/api/v0/instances/${id}/" \
    -H "Authorization: Bearer ${key}" -H 'Content-Type: application/json' \
    -d '{"state":"stopped"}' >> "$LOG" 2>&1
  echo >> "$LOG"
}
echo "$(date -u +%FT%TZ) watchdog up, deadline $(date -u -d @"$DEADLINE_EPOCH" +%FT%TZ), idle ${IDLE_MIN}m, grace ${GRACE_MIN}m" >> "$LOG"
while true; do
  now=$(date +%s)
  if [ "$now" -ge "$DEADLINE_EPOCH" ]; then stop_self "budget deadline reached"; sleep 600; continue; fi
  util=$(nvidia-smi --query-gpu=utilization.gpu --format=csv,noheader,nounits 2>/dev/null | head -1 | tr -d ' ')
  procs=$(nvidia-smi --query-compute-apps=pid --format=csv,noheader 2>/dev/null | grep -c .)
  if [ $(( (now - start) / 60 )) -ge "$GRACE_MIN" ] && [ ! -e /root/nf_keepalive ] && [ "${util:-0}" -lt 5 ] && [ "$procs" -eq 0 ]; then
    [ -z "$idle_since" ] && idle_since=$now
    if [ $(( (now - idle_since) / 60 )) -ge "$IDLE_MIN" ]; then stop_self "GPU idle ${IDLE_MIN}m"; idle_since=""; sleep 600; continue; fi
  else
    idle_since=""
  fi
  if [ $(( now / 60 % 15 )) -eq 0 ]; then echo "$(date -u +%FT%TZ) util=${util} procs=${procs} idle_since=${idle_since:-none}" >> "$LOG"; fi
  sleep 60
done

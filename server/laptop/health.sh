#!/usr/bin/env bash
# Run from the Mac: checks both endpoints and prints model ids. Usage: health.sh [host]
set -u
HOST="${1:-${NIGHTFOLL_GPU_HOST:-192.168.1.20}}"
rc=0
for port in 8080 8081; do
  if h=$(curl -sf -m 4 "http://$HOST:$port/health"); then
    m=$(curl -s -m 4 "http://$HOST:$port/v1/models" | python3 -c 'import sys,json; print(",".join(x["id"] for x in json.load(sys.stdin)["data"]))' 2>/dev/null)
    echo "ok   $HOST:$port health=$h models=$m"
  else
    echo "down $HOST:$port"; [ "$port" = 8081 ] && rc=1
  fi
done
ssh -o ConnectTimeout=5 nightfoll-gpu 'nvidia-smi --query-gpu=memory.used,memory.total,temperature.gpu --format=csv,noheader' 2>/dev/null | sed 's/^/gpu  /'
exit $rc

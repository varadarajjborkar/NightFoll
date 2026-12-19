#!/bin/bash
# Run converters one after another on the laptop (WSL). Pauses while Windows available RAM is under 2500 MB.
# Usage: run_convert.sh eval_hashes nightwatch procua videocua ...
# Launch detached and capped:
#   XDG_RUNTIME_DIR=/run/user/1000 systemd-run --user --unit nf-conv-1 -p Nice=10 -p MemoryHigh=1G -p MemoryMax=1500M ~/nf/ml/data/laptop/run_convert.sh <steps>
ROOT=$HOME/nightfoll-data
PY=$HOME/nf/venv/bin/python
LOG=$ROOT/logs/convert.log
mkdir -p "$ROOT/logs"
wait_ram() {
  while true; do
    a=$(powershell.exe -NoProfile -Command "[int](Get-Counter '\\Memory\\Available MBytes').CounterSamples.CookedValue" </dev/null 2>/dev/null | tr -d '\r')
    [ -z "$a" ] && return
    [ "$a" -ge 2500 ] && return
    echo "$(date '+%F %T') paused: Windows available RAM ${a} MB" >> "$LOG"
    sleep 30
  done
}
exec 9>"$ROOT/convert.lock"
flock -n 9 || { echo "$(date '+%F %T') another converter chain holds the lock, exiting" >> "$LOG"; exit 1; }
for s in "$@"; do
  wait_ram
  echo "$(date '+%F %T') start $s" >> "$LOG"
  "$PY" -I "$HOME/nf/ml/data/convert/$s.py" --root "$ROOT" >> "$ROOT/logs/convert_$s.log" 2>&1
  rc=$?
  echo "$(date '+%F %T') end $s rc=$rc" >> "$LOG"
done
echo "$(date '+%F %T') chain done: $*" >> "$LOG"

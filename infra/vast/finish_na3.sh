#!/usr/bin/env bash
# Mac side, detached (started by launch_na_v3.sh --go): babysit the v3 chain, restart it when it stopped for a fixable reason, guard the credit, and when the chain ends copy
# the results (collect_na3.sh) and STOP the instance (never destroy). Safe to run again: it only reads state from the box.
#   NF_VAST_KEY=<key in env, never an argument> bash infra/vast/finish_na3.sh HARD_EPOCH OUTDIR
# Rules it enforces: credit under $1.50 at any poll -> stop the instance at once (the budget rule: never reach the $0 auto top-up, never a second one); the on-box watchdog
# stops the box at the hard deadline on its own, this loop is the second line. If the box is already stopped when the chain ends, nothing is copied: the results stay on its
# disk and the log says how to collect (needs the user's go-ahead to restart the box).
set -u
HARD=${1:?hard epoch}
OUT=${2:?outdir}
BOX=${NF_BOX:-nightfoll-vast}
ID=66742802
VA=${NF_VASTAI:-$HOME/nightfoll-data/venvs/vastai/bin/vastai}
HERE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT"
LOG=$OUT/finisher.log
say() { echo "$(date -u +%FT%TZ) $*" >> "$LOG"; }
[ -n "${NF_VAST_KEY:-}" ] || { say "no NF_VAST_KEY in the environment: exiting"; exit 1; }
vq() { "$VA" "$@" --api-key "$NF_VAST_KEY"; }
sx() { ssh -o ConnectTimeout=15 -o ServerAliveInterval=15 $BOX "$@"; }
stop_box() { say "stopping the instance: $1"; vq stop instance $ID >> "$LOG" 2>&1; }
credit() { vq show user --raw 2>/dev/null | python3 -c "import sys,json;print(json.load(sys.stdin)['credit'])" 2>/dev/null; }
say "finisher up, hard deadline $(date -u -r "$HARD" +%FT%TZ), out $OUT"
restarts=0; nossh=0; noproc=0
while true; do
  sleep ${NF_POLL:-120}
  c=$(credit)
  if [ -n "$c" ] && python3 -c "import sys;sys.exit(0 if float('$c')<1.5 else 1)"; then stop_box "credit \$$c is under the \$1.50 floor"; exit 5; fi
  now=$(date +%s)
  st=$(sx 'cat /workspace/train/CHAIN_END_NA3 2>/dev/null; echo "|"; test -f /workspace/gdata_na/READY && echo FLAG_READY; pgrep -f chain_na_v3.sh >/dev/null && echo FLAG_RUNNING; tail -1 /workspace/train/CHAIN_NA3_STATUS.txt' 2>/dev/null)
  if [ -z "$st" ]; then
    nossh=$((nossh + 1))
    if [ $nossh -ge 5 ]; then
      s=$(vq show instance $ID --raw 2>/dev/null | python3 -c "import sys,json;print(json.load(sys.stdin).get('actual_status'))" 2>/dev/null)
      say "box unreachable 5 polls, instance state: $s"
      if [ "$s" != running ]; then
        say "the box is stopped: results (if any) stay on its disk. To collect, the user must approve restarting it, then: bash infra/vast/collect_na3.sh $OUT"
        exit 4
      fi
      nossh=0
    fi
    continue
  fi
  nossh=0
  reason=$(echo "$st" | sed -n '1p' | tr -d '\n')
  case "$st" in *FLAG_RUNNING*) running=1 ;; *) running=0 ;; esac
  ready=0; case "$st" in *FLAG_READY*) ready=1 ;; esac
  if [ -z "$reason" ] || [ "$reason" = "|" ]; then
    # no end marker: either running, or died without one
    if [ $running = 1 ]; then noproc=0; continue; fi
    noproc=$((noproc + 1))
    if [ $noproc -lt 3 ]; then continue; fi
    reason=DIED
  fi
  reason=${reason%%|*}
  say "chain ended: reason=$reason running=$running ready=$ready restarts=$restarts last status: $(echo "$st" | tail -1)"
  case "$reason" in
    WAITING_FOR_IMAGES|DIED|PREFLIGHT_FAILED)
      if [ "$reason" = WAITING_FOR_IMAGES ] && [ $ready = 0 ]; then continue; fi
      if [ "$reason" = PREFLIGHT_FAILED ]; then say "preflight failed: nothing started; leaving the decision to the coordinator, stopping the box"; stop_box "preflight failed"; exit 6; fi
      if [ $restarts -lt 3 ] && [ "$now" -lt $((HARD - 3600)) ]; then
        restarts=$((restarts + 1)); noproc=0
        say "restarting the chain ($restarts)"
        sx 'cd /workspace/train && rm -f CHAIN_END_NA3 && . ./chain_env_na3.sh && nohup setsid bash /workspace/train/code_na3/infra/vast/chain_na_v3.sh >> /workspace/train/chain_na3.out 2>&1 < /dev/null &' >> "$LOG" 2>&1
        continue
      fi
      ;;
  esac
  # ALL_DONE, STOPPED, DEADLINE, or out of restarts: collect and stop
  if bash "$HERE/collect_na3.sh" "$OUT" >> "$LOG" 2>&1; then say "collected"; else say "COLLECT FAILED (see collect.log); box left running for a retry until the watchdog stops it"; sleep 600; bash "$HERE/collect_na3.sh" "$OUT" >> "$LOG" 2>&1 && say "collected on retry"; fi
  for try in 1 2 3; do
    stop_box "chain ended ($reason) and results copied (try $try)"
    sleep ${NF_STOPWAIT:-45}
    state=$(vq show instance $ID --raw 2>/dev/null | python3 -c "import sys,json;d=json.load(sys.stdin);print(d.get('actual_status'))" 2>/dev/null)
    say "instance state after stop: $state"
    [ "$state" != running ] && break
  done
  say "FINISHED"
  exit 0
done

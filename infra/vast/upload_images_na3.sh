#!/usr/bin/env bash
# Mac side: copy the staged image tars to the box in the background while the planner trains, extract them there, run the READY check.
# Resumable (rsync --partial, per-tar sha256 check against the Mac copy). Log: ~/nightfoll-data/stage/na3/uploader.log
#   upload_images_na3.sh [B|A|C]          B: shards B*, macB, android.tar      A or C: also the extra shards X*, macX
#   NF_ANDROID=0 upload_images_na3.sh B   leave android.tar out (launch with --no-android)
set -u
PLAN=${1:-B}
D=$HOME/nightfoll-data/stage/na3
BOX=${NF_BOX:-nightfoll-vast}
LOG=$D/uploader.log
say() { echo "$(date -u +%FT%TZ) $*" >> "$LOG"; }
say "uploader start plan $PLAN"
shards=$(cd "$D" && ls B*.tar macB.tar 2>/dev/null)
[ "${NF_ANDROID:-1}" = 1 ] && [ -f "$D/android.tar" ] && shards="$shards android.tar"
[ "$PLAN" != B ] && shards="$shards $(cd "$D" && ls X*.tar macX.tar 2>/dev/null)"
ssh "$BOX" 'mkdir -p /workspace/stage_na3 /workspace/gdata_na' || { say "ssh failed"; exit 1; }
# A long-lived connection on the home uplink can slow to a trickle (seen: 90 KB/s on one
# connection while a fresh one got 1 MB/s). Each attempt gets a time cap based on a
# 150 KB/s floor per lane; past it the rsync is killed and the retry reconnects, keeping the partial.
# Two lanes run in parallel: two connections together got about twice the rate of one.
capped_rsync() {
  local src=$1 dst=$2 cap pid i=0
  cap=$(( $(stat -f %z "$src") / 150000 + 180 ))
  rsync -e "ssh -o ServerAliveInterval=15 -o ServerAliveCountMax=8" --partial --timeout=120 "$src" "$dst" >> "$LOG" 2>&1 &
  pid=$!
  while kill -0 "$pid" 2>/dev/null; do
    sleep 5; i=$((i + 5))
    if [ $i -ge "$cap" ]; then say "rsync over ${cap}s cap, reconnecting"; kill "$pid"; break; fi
  done
  wait "$pid" 2>/dev/null
}
send() {
  local t=$1 n=0 want have
  want=$(shasum -a 256 "$D/$t" | cut -d' ' -f1)
  until [ $n -ge 20 ]; do
    capped_rsync "$D/$t" "$BOX:/workspace/stage_na3/$t"
    have=$(ssh "$BOX" "sha256sum /workspace/stage_na3/$t" 2>/dev/null | cut -d' ' -f1)
    if [ "$have" = "$want" ]; then
      ssh "$BOX" "touch /workspace/stage_na3/$t.complete; flock /workspace/stage_na3/.lock bash /workspace/train/code_na3/infra/vast/box_stage_na3.sh" >> "$LOG" 2>&1
      say "OK $t"
      return 0
    fi
    n=$((n + 1)); say "retry $t ($n) sha mismatch or ssh error"; sleep 20
  done
  say "FAILED $t"; return 1
}
lane() { local f=0 t; for t in "$@"; do send "$t" || f=1; done; return $f; }
fail=0 l1="" l2="" i=0
for t in $shards; do if [ $((i % 2)) = 0 ]; then l1="$l1 $t"; else l2="$l2 $t"; fi; i=$((i + 1)); done
say "lane 1:$l1 | lane 2:$l2"
# shellcheck disable=SC2086
lane $l1 & p1=$!
# shellcheck disable=SC2086
lane $l2 & p2=$!
wait $p1 || fail=1
wait $p2 || fail=1
out=$(ssh "$BOX" "flock /workspace/stage_na3/.lock bash /workspace/train/code_na3/infra/vast/box_stage_na3.sh" 2>&1)
say "after all shards: $out"
if ! ssh "$BOX" 'test -f /workspace/gdata_na/READY'; then
  # insurance: the images the v2 run should already hold (shard S1 and macS), only if the seeding from /workspace/gdata_v2 did not cover them
  for t in $(cd "$D" && ls S*.tar macS.tar 2>/dev/null); do send "$t" || fail=1; done
  out=$(ssh "$BOX" "flock /workspace/stage_na3/.lock bash /workspace/train/code_na3/infra/vast/box_stage_na3.sh" 2>&1)
  say "after insurance shards: $out"
fi
if ssh "$BOX" 'test -f /workspace/gdata_na/READY'; then say "READY"; else say "NOT_READY (see missing counts above)"; fail=1; fi
exit $fail

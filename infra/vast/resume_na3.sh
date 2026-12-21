#!/bin/bash
# Resume launch_na_v3.sh from step 4 (code and inputs) when the box is already running with the
# watchdog armed, for example after the inputs upload broke on a slow uplink. The inputs tar is
# sent zstd-compressed with rsync --partial and retries, then steps 4 and 5 of
# the launch run unchanged (chain, image uploader, finisher).
#   bash infra/vast/resume_na3.sh HARD_EPOCH CHAIN_DEADLINE_EPOCH
set -u
cd "$(dirname "$0")/../.."
HARD=$1; NF_DEADLINE=$2
ID=66742802; BOX=nightfoll-vast; D=$HOME/nightfoll-data; ST=$D/stage/na3; LOG=$ST/launch.log
RUNDIR=$D/runs/vast-2026-12-20-na3
PLAN=B; PLAN_ROWS=6000; PLAN_RUNTIME_S=9000; GROUND_RUNTIME_S=22000; ANDROID=1
say() { echo "$(date -u +%FT%TZ) $*" | tee -a "$LOG"; }
die() { say "ABORT: $*"; exit "${2:-1}"; }
KEY=$(security find-generic-password -s nightfoll-vast-api-key -w) || die "no Vast key in the Keychain"
say "resume_na3: box running, watchdog armed; resuming at step 4"
[ -f "$ST/bundle/inputs_na3.tar.zst" ] || zstd -T0 -10 -q "$ST/bundle/inputs_na3.tar" -o "$ST/bundle/inputs_na3.tar.zst" || die "zstd failed"
up() {  # up FILE: resumable upload with sha256 check, up to 30 tries
  local f=$1 n=0 want have
  want=$(shasum -a 256 "$ST/bundle/$f" | cut -d' ' -f1)
  while [ $n -lt 30 ]; do
    rsync -e "ssh -o ServerAliveInterval=15 -o ServerAliveCountMax=8" --partial --timeout=120 "$ST/bundle/$f" "$BOX:/workspace/$f" >> "$LOG" 2>&1
    have=$(ssh -o ConnectTimeout=20 $BOX "sha256sum /workspace/$f" 2>/dev/null | cut -d' ' -f1)
    [ "$want" = "$have" ] && { say "uploaded $f"; return 0; }
    n=$((n + 1)); say "retry $f ($n)"; sleep 15
  done
  return 1
}
up code_na3.tar || die "upload code_na3 failed"
up inputs_na3.tar.zst || die "upload inputs_na3 failed"
ssh $BOX 'zstd -d -f -q /workspace/inputs_na3.tar.zst -o /workspace/inputs_na3.tar && mkdir -p /workspace/train/code_na3 && tar -xf /workspace/code_na3.tar -C /workspace/train/code_na3 && tar -xf /workspace/inputs_na3.tar -C /workspace && mkdir -p /workspace/train/work_plan_v3 && ls /workspace/gdata_na | head' | tr '\n' ' ' | tee -a "$LOG"; echo
say "base models are cached on the box: HF token NOT uploaded"
OPT=$((NF_DEADLINE - 1800))
ssh $BOX "cat > /workspace/train/chain_env_na3.sh" <<E2
export NF_DEADLINE=$NF_DEADLINE NF_OPT_DEADLINE=$OPT PLAN_ROWS=$PLAN_ROWS PLAN_RUNTIME_S=$PLAN_RUNTIME_S GROUND_RUNTIME_S=$GROUND_RUNTIME_S ANDROID=$ANDROID WAIT_READY_MIN=20
E2
ssh $BOX "cd /workspace/train && . ./chain_env_na3.sh && nohup setsid bash /workspace/train/code_na3/infra/vast/chain_na_v3.sh > /workspace/train/chain_na3.out 2>&1 < /dev/null &"
sleep 5
say "chain started: $(ssh $BOX 'tail -2 /workspace/train/CHAIN_NA3_STATUS.txt' | tr '\n' ' ')"
NF_ANDROID=$ANDROID nohup bash infra/vast/upload_images_na3.sh "$PLAN" > "$ST/uploader.out" 2>&1 & disown
say "image uploader started (log $ST/uploader.log)"
mkdir -p "$RUNDIR"
cp "$ST/bundle/MANIFEST-bundle.json" "$ST/prepare.out" "$ST/dryrun.out" "$ST/launch.log" "$RUNDIR/" 2>/dev/null
NF_VAST_KEY="$KEY" nohup bash infra/vast/finish_na3.sh "$HARD" "$RUNDIR" > "$RUNDIR/finisher.out" 2>&1 & disown
say "finisher started (log $RUNDIR/finisher.log)"

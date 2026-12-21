#!/usr/bin/env bash
# Mac side: copy the results of the v3 session off the box into ~/nightfoll-data/runs/<dir>/ and prove the copy with SHA256SUMS. Needs the box running (the launch
# script's finisher calls this at the end of the chain; run it by hand only if the finisher died while the box was still up, or after the user restarted the box).
#   bash infra/vast/collect_na3.sh [OUTDIR]       default OUTDIR ~/nightfoll-data/runs/vast-<today>-na3
# What is copied: work_plan_v3 and work_ground_na (cfg, logs, results, done markers, runs/*/adapter, best_metric, supervisor logs and curves, checkpoint adapters but NOT
# optimizer, scheduler or rng files), CHAIN_NA3_STATUS.txt, STAGE_NA3.log, chain_na3.out, CHAIN_END_NA3, watchdog log. Then: box-side sha256 of every file is compared with the
# Mac copy, SHA256SUMS is written in OUTDIR, the HF token and keepalive file on the box are deleted, and COLLECTED_NA3 is touched on the box (ends the chain's hold).
# Exit 0 only when every file matched. Nothing here starts, stops or destroys the instance.
set -u
BOX=${NF_BOX:-nightfoll-vast}
OUT=${1:-$HOME/nightfoll-data/runs/vast-$(date +%F)-na3}
mkdir -p "$OUT"
say() { echo "$(date -u +%FT%TZ) collect: $*" | tee -a "$OUT/collect.log"; }
ssh -o ConnectTimeout=15 $BOX true 2>/dev/null || { say "box not reachable (stopped?): nothing copied"; exit 2; }
say "building the box file list and sha256 (box side)"
ssh $BOX 'bash -s' > "$OUT/box_files.txt" <<'R'
cd /workspace/train || exit 1
find work_plan_v3 work_ground_na CHAIN_NA3_STATUS.txt STAGE_NA3.log chain_na3.out CHAIN_END_NA3 chain_env_na3.sh -type f \
  ! -name optimizer.pt ! -name scheduler.pt ! -name 'rng_state*' ! -name '*.bin' ! -name 'tmp*' 2>/dev/null | sort > /workspace/train/files_na3.list
sha256sum $(cat /workspace/train/files_na3.list | tr '\n' ' ') > /workspace/train/SHA256SUMS_BOX_NA3.txt 2>/dev/null
cat /workspace/train/files_na3.list
R
n=$(wc -l < "$OUT/box_files.txt")
[ "$n" -gt 5 ] || { say "box file list has $n entries: something is wrong"; exit 3; }
say "$n files to copy"
rsync -a --partial --files-from="$OUT/box_files.txt" -e ssh $BOX:/workspace/train/ "$OUT/" >> "$OUT/collect.log" 2>&1 || { say "rsync failed"; exit 4; }
scp -q $BOX:/root/nf_watchdog.log "$OUT/box_watchdog.log" 2>/dev/null
ssh $BOX 'cat /workspace/train/SHA256SUMS_BOX_NA3.txt' > "$OUT/SHA256SUMS_BOX.txt"
bad=$(cd "$OUT" && shasum -a 256 -c SHA256SUMS_BOX.txt 2>&1 | grep -v ': OK$' | head -5)
if [ -n "$bad" ]; then say "SHA MISMATCH: $bad"; exit 5; fi
for f in work_plan_v3/runs/plan_v3/adapter/adapter_model.safetensors work_ground_na/runs/ground_na_v3/adapter/adapter_model.safetensors; do
  [ -s "$OUT/$f" ] && say "adapter present: $f ($(wc -c < "$OUT/$f") bytes)" || say "NOTE: adapter missing: $f (the stage did not finish; see logs)"
done
(cd "$OUT" && find . -type f ! -name SHA256SUMS ! -name collect.log | sort | xargs shasum -a 256 > SHA256SUMS)
say "SHA256SUMS written ($(wc -l < "$OUT/SHA256SUMS") files), every box checksum matched"
ssh $BOX 'rm -f /root/.nf_hf_token /root/.cache/huggingface/token /root/.huggingface/token /root/nf_keepalive; touch /workspace/train/COLLECTED_NA3'
say "COLLECT_OK (token files deleted on the box, COLLECTED_NA3 set)"
exit 0

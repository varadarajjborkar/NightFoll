#!/usr/bin/env bash
# One command for the v3 GPU session (planner v3, then grounder na_v3) on the stopped Vast box 66742802. Run from the repo root on the Mac, after the user approves the spend.
#
#   bash infra/vast/launch_na_v3.sh --plan B            DRY RUN (default): every Mac-side check, prints what it would do, starts nothing, spends nothing
#   bash infra/vast/launch_na_v3.sh --plan B --go       starts the box (GPU billing begins), uploads, starts the watchdog and the chain, starts the image uploader
#   add --no-android to leave the phone share out (planner Android rows, AndroidControl tap rows, their tests); default is on (about 5 percent of each run)
#   add --planner-source NAME=PATH[:WEIGHT] (repeatable) to add or replace a planner v3 source by path at launch (default: demo_patterns, compose_send, os_terms from
#       ~/nightfoll-data/datasets/planner_v3, whatever exists at that moment); --no-planner-v3 leaves the three defaults out; absent sources are simply not in the mix
#   --skip-dryrun skips the 2 minute data-path dry run of the dry-run default (never needed)
#
# Plans: B approved (planner 6,000 rows, grounder about 23,500 plus the Android share), A full, C fallback.
# After --go nothing needs this session: the chain, the watchdog and the Mac finisher (finish_na3.sh: copies the results to ~/nightfoll-data/runs/vast-<date>-na3 with
# SHA256SUMS, then stops the instance) all run detached.
# Budget rule (user): Vast auto tops up $5 at $0 once, then the floor is $1, never a second top-up. The hard deadline is capped so the credit never goes below $2 without
# relying on the top-up; the on-box watchdog (nf_watchdog.sh) stops the box at the hard deadline and after 25 idle GPU minutes (60 min grace).
# If the box cannot start ("resources unavailable") the script cancels the queued start and exits 2; nothing is rented or destroyed.
# Secrets: the Vast key and the Hugging Face token are read from the Keychain into env vars inside this script and never printed. The HF token goes to the box only if the
# base models are not in its cache (a file read by the chain, deleted when the chain ends and again by the collector); otherwise it is not uploaded at all.
set -u
PLAN=B
GO=0
ANDROID=1
DRYRUN=1
PREP_ARGS=""
while [ $# -gt 0 ]; do case "$1" in
  --plan) PLAN=$2; shift ;; --go) GO=1 ;; --no-android) ANDROID=0 ;; --skip-dryrun) DRYRUN=0 ;;
  --no-planner-v3) PREP_ARGS="$PREP_ARGS --no-planner-v3" ;;
  --planner-source) PREP_ARGS="$PREP_ARGS --planner-source $2"; shift ;;
  *) echo "usage: $0 [--plan A|B|C] [--go] [--no-android] [--no-planner-v3] [--planner-source NAME=PATH[:WEIGHT]]... [--skip-dryrun]"; exit 64 ;; esac; shift; done
REPO=$(cd "$(dirname "$0")/../.." && pwd)
ID=66742802
BOX=nightfoll-vast
D=$HOME/nightfoll-data
ST=$D/stage/na3
VA=$D/venvs/vastai/bin/vastai
LOG=$ST/launch.log
RATE=0.737
RUNDIR=$D/runs/vast-$(date +%F)-na3
case $PLAN in
  B) PLAN_ROWS=6000; PLAN_RUNTIME_S=9000;  GROUND_RUNTIME_S=22000; H_CHAIN=11.0; H_HARD=12.0 ;;
  A) PLAN_ROWS=7500; PLAN_RUNTIME_S=11000; GROUND_RUNTIME_S=35000; H_CHAIN=15.0; H_HARD=16.0 ;;
  C) PLAN_ROWS=3500; PLAN_RUNTIME_S=5500;  GROUND_RUNTIME_S=9500;  H_CHAIN=6.5;  H_HARD=7.5 ;;
  *) echo "plan must be A, B or C"; exit 64 ;;
esac
say() { echo "$(date -u +%FT%TZ) $*" | tee -a "$LOG"; }
die() { say "ABORT: $*"; exit "${2:-1}"; }
run() { if [ $GO = 1 ]; then "$@"; else say "DRY: $*"; fi; }
mkdir -p "$ST"
say "launch_na_v3 plan=$PLAN go=$GO android=$ANDROID"

# ---- 1. Mac-side checks (no spend)
cd "$REPO" || exit 1
python3 -I scripts/check_style.py >/dev/null || die "style check fails"
bash -n infra/vast/chain_na_v3.sh && bash -n infra/vast/box_stage_na3.sh && bash -n infra/vast/upload_images_na3.sh || die "script syntax"
python3 -I infra/vast/prepare_na3.py --plan "$PLAN" $([ $ANDROID = 0 ] && echo --no-android) $PREP_ARGS > "$ST/prepare.out" 2>&1 || die "prepare_na3.py failed, see $ST/prepare.out"
grep -q WARNING "$ST/prepare.out" && die "uncommitted changes in archived paths: commit first (see $ST/prepare.out)"
python3 -I ml/train/scripts/na3_stage.py verify --lists "$ST/lists.json" --dir "$ST" > "$ST/verify.out" 2>&1 || die "image shards not verified (see $ST/verify.out); run the collect steps of the project notes Session 14"
say "image shards verified: $(tail -1 "$ST/verify.out")"
if [ $DRYRUN = 1 ]; then
  DRY_PY=$D/venvs/ml-train-cpu/bin/python
  "$DRY_PY" -I ml/train/scripts/na3_dryrun.py --bundle "$ST/bundle" --stage "$ST" --work "$ST/dryrun" --plan-rows "$PLAN_ROWS" $([ $ANDROID = 0 ] && echo --no-android) > "$ST/dryrun.out" 2>&1 || die "data-path dry run failed, see $ST/dryrun.out ($(grep -c '^FAIL' "$ST/dryrun.out") FAIL lines)"
  say "data-path dry run: $(tail -1 "$ST/dryrun.out")"
fi
FOUND=$(python3 -c "import json;print(json.load(open('$ST/bundle/MANIFEST-bundle.json'))['planner_v3_sources_found'])")
say "planner v3 sources present at this launch: $FOUND (missing ones are left out; the chain logs which)"
KEY=$(security find-generic-password -a "$USER" -s nightfoll-vast-api-key -w 2>/dev/null) || die "Vast key not in the Keychain"
HFT=$(security find-generic-password -a "$USER" -s nightfoll-hf-token -w 2>/dev/null || security find-generic-password -s nightfoll-hf-token -w 2>/dev/null) || die "HF token not in the Keychain"
[ -n "$HFT" ] || die "HF token is empty"
CREDIT=$("$VA" show user --raw --api-key "$KEY" | python3 -c "import sys,json;print(json.load(sys.stdin)['credit'])") || die "cannot read the Vast credit"
STATE=$("$VA" show instance $ID --raw --api-key "$KEY" | python3 -c "import sys,json;d=json.load(sys.stdin);print(d.get('actual_status'),d.get('cur_state'))")
say "credit \$$CREDIT, instance state: $STATE"
HOURS=$(python3 - <<E
c=float("$CREDIT"); hard=float("$H_HARD"); chain=float("$H_CHAIN"); rate=$RATE
cap=max(0.0,(c-2.0)/rate)        # never plan below \$2 without the one auto top-up
if hard>cap: chain=chain*cap/hard; hard=cap
print(f"{chain:.2f} {hard:.2f} {hard*rate:.2f}")
E
)
set -- $HOURS; H_CHAIN=$1; H_HARD=$2; WORST=$3
say "deadlines: chain starts no stage after +${H_CHAIN} h, watchdog hard stop at +${H_HARD} h (worst case about \$$WORST, credit left about \$$(python3 -c "print(round($CREDIT-$WORST,2))"))"
python3 -c "import sys;sys.exit(0 if float('$CREDIT')>=5.0 else 1)" || die "credit under \$5: not starting (ask the user)" 3
[ $GO = 1 ] || { say "DRY RUN finished: all Mac-side checks pass. Add --go after the user approves the spend."; exit 0; }

# ---- 2. start the box (billing begins), or report resources unavailable
vq() { "$VA" "$@" --api-key "$KEY"; }
OUT=$(vq start instance $ID 2>&1); say "vastai start: $(echo "$OUT" | tr '\n' ' ' | cut -c1-200)"
up=0
for i in $(seq 1 45); do   # 15 minutes
  S=$(vq show instance $ID --raw | python3 -c "import sys,json;d=json.load(sys.stdin);print(d.get('actual_status'))")
  if [ "$S" = running ]; then up=1; break; fi
  sleep 20
done
if [ $up = 0 ]; then
  vq stop instance $ID >/dev/null 2>&1
  die "RESOURCES UNAVAILABLE: the box did not start in 15 minutes; the queued start was cancelled (instance left stopped, nothing destroyed). Tell the user; options: retry later or ask for a new rental." 2
fi
# the ssh port can change after a stop and start: sync ~/.ssh/config from the instance record
vq show instance $ID --raw | python3 - <<'E'
import json, re, sys, os
d = json.load(sys.stdin)
host, port = d.get("ssh_host"), d.get("ssh_port")
p = os.path.expanduser("~/.ssh/config")
s = open(p).read()
m = re.search(r"(Host nightfoll-vast\n(?:[ \t]+.*\n)*)", s)
if host and port and m:
    blk = m.group(1)
    nb = re.sub(r"(HostName )\S+", rf"\g<1>{host}", blk)
    nb = re.sub(r"(Port )\d+", rf"\g<1>{port}", nb)
    if nb != blk:
        open(p, "w").write(s.replace(blk, nb)); print("ssh config updated")
E
for i in $(seq 1 30); do ssh -o ConnectTimeout=8 $BOX true 2>/dev/null && break; sleep 10; done
ssh -o ConnectTimeout=8 $BOX true 2>/dev/null || { vq stop instance $ID >/dev/null 2>&1; die "box running but ssh does not answer; stopped it again"; }
T0=$(date +%s)
NF_DEADLINE=$((T0 + $(python3 -c "print(int($H_CHAIN*3600))")))
HARD=$((T0 + $(python3 -c "print(int($H_HARD*3600))")))
# watchdog first: from here on the box cannot run past the hard deadline
scp -q infra/vast/nf_watchdog.sh $BOX:/root/nf_watchdog_new.sh
ssh $BOX "pkill -f /root/nf_watchdog.sh; pkill -f nf_watchdog_new.sh; rm -f /root/nf_keepalive; cp /root/nf_watchdog_new.sh /root/nf_watchdog.sh; chmod +x /root/nf_watchdog.sh; nohup setsid /root/nf_watchdog.sh $HARD >/dev/null 2>&1 &"
say "watchdog started, hard deadline $(date -u -r $HARD +%FT%TZ), chain deadline $(date -u -r $NF_DEADLINE +%FT%TZ)"

# ---- 3. preflight on the box; stop it again if something essential is missing
PRE=$(ssh $BOX 'bash -s' <<'E'
T=/workspace/train; miss=""
for p in $T/work_ground/chosen_adapter/adapter_model.safetensors $T/work_ground_v2/runs/ground_v2/best_metric/adapter/adapter_model.safetensors \
  $T/work_plan_v2/runs/plan_v2/best_metric/adapter/adapter_model.safetensors $T/work_plan03/runs/plan03/adapter/adapter_model.safetensors \
  /workspace/eval/ss_v2.jsonl /workspace/eval/ss_pro.jsonl $T/work_ground/dev_ground.jsonl $T/work_plan03/cfg/exclude_all.txt \
  /workspace/bake/work_forget/0.json /workspace/bake/work_forget/W.json $T/work_plan_v2/results/forget_V2.json $T/input/ab/sealed_test.jsonl \
  $T/input/planner_v2/general.jsonl $T/input/planner/nightfoll.jsonl $T/input/planner03/pointer.jsonl $T/input/planner03/negatives.jsonl \
  $T/input/planner_v2/context_block_all.jsonl $T/input/planner/when2call.jsonl $T/input/planner/toolace.jsonl $T/input/planner/hermes.jsonl $T/input/planner/glaive.jsonl \
  $T/input/planner_v2/context_sealed300.jsonl $T/input/ab/heldout_phrasing.jsonl $T/input/planner03/dev_pointer.jsonl; do
  [ -e "$p" ] || miss="$miss $p"; done
echo "MISSING:$miss"; df -h /workspace | tail -1; nvidia-smi --query-gpu=name,memory.used --format=csv,noheader
python - <<'P'
import importlib.util
bad = [m for m in ("yaml", "torch", "transformers", "peft", "PIL") if importlib.util.find_spec(m) is None]
print("PYMISSING:" + " ".join(bad))
try:
    from huggingface_hub import try_to_load_from_cache as t
    nc = [r for r in ("LoyalAI/Underdog-Poodle-4B", "Hcompany/Holo-3.1-4B") if not isinstance(t(r, "config.json"), str)]
except Exception as e:
    nc = ["check failed: " + str(e)[:60]]
print("UNCACHED:" + " ".join(nc))
P
E
)
say "box preflight: $(echo "$PRE" | tr '\n' ' ')"
PYMISS=$(echo "$PRE" | sed -n 's/^PYMISSING://p')
[ -n "$PYMISS" ] && { vq stop instance $ID >/dev/null 2>&1; die "box python lacks: $PYMISS ; stopped the box again"; }
NEED_TOKEN=0
[ -n "$(echo "$PRE" | sed -n 's/^UNCACHED://p')" ] && NEED_TOKEN=1

# adapters: compare sha256 with the Mac copies and upload what is missing or different
chk() {  # chk MACPATH BOXDIR
  local want have
  want=$(shasum -a 256 "$1/adapter_model.safetensors" | cut -d' ' -f1)
  have=$(ssh $BOX "sha256sum $2/adapter_model.safetensors 2>/dev/null" | cut -d' ' -f1)
  if [ "$want" != "$have" ]; then say "uploading $2 (box sha differs or missing)"; ssh $BOX "mkdir -p $2" && rsync -a -e ssh "$1/" "$BOX:$2/"; else say "adapter ok $2"; fi
}
R=$D/runs
chk $R/vast-2026-12-19/train/work_ground/chosen_adapter /workspace/train/work_ground/chosen_adapter
chk $R/vast-2026-12-20/work_ground_v2/runs/ground_v2/best_metric/adapter /workspace/train/work_ground_v2/runs/ground_v2/best_metric/adapter
chk $R/vast-2026-12-20/work_plan_v2/runs/plan_v2/best_metric/adapter /workspace/train/work_plan_v2/runs/plan_v2/best_metric/adapter
chk $R/vast-2026-12-19/train/work_plan03/runs/plan03/adapter /workspace/train/work_plan03/runs/plan03/adapter
if echo "$PRE" | grep -q "^MISSING: *[^ ]" ; then
  MISS=$(echo "$PRE" | grep "^MISSING:" | sed 's/MISSING://')
  # adapters were just uploaded; anything else missing is fatal
  REAL=$(echo $MISS | tr ' ' '\n' | grep -v 'adapter_model.safetensors$' | tr '\n' ' ')
  [ -n "$REAL" ] && { vq stop instance $ID >/dev/null 2>&1; die "box is missing essential files: $REAL ; stopped the box again"; }
fi

# ---- 4. code and inputs
for f in code_na3 inputs_na3; do
  rsync -a -e ssh "$ST/bundle/$f.tar" "$BOX:/workspace/$f.tar" || die "upload $f failed"
  want=$(shasum -a 256 "$ST/bundle/$f.tar" | cut -d' ' -f1)
  have=$(ssh $BOX "sha256sum /workspace/$f.tar" | cut -d' ' -f1)
  [ "$want" = "$have" ] || die "sha mismatch for $f"
done
ssh $BOX 'mkdir -p /workspace/train/code_na3 && tar -xf /workspace/code_na3.tar -C /workspace/train/code_na3 && tar -xf /workspace/inputs_na3.tar -C /workspace && mkdir -p /workspace/train/work_plan_v3 && ls /workspace/gdata_na | head' | tr '\n' ' ' | tee -a "$LOG"; echo

# the token only goes to the box when a base model is not in its cache; the chain deletes the file when it ends, the collector deletes it again
if [ $NEED_TOKEN = 1 ]; then
  printf '%s' "$HFT" | ssh $BOX 'umask 077; cat > /root/.nf_hf_token'
  say "HF token placed on the box (base model not cached); it is deleted when the chain ends"
else
  say "base models are cached on the box: HF token NOT uploaded"
fi
unset HFT
OPT=$((NF_DEADLINE - 1800))
ssh $BOX "cat > /workspace/train/chain_env_na3.sh" <<EOF
export NF_DEADLINE=$NF_DEADLINE NF_OPT_DEADLINE=$OPT PLAN_ROWS=$PLAN_ROWS PLAN_RUNTIME_S=$PLAN_RUNTIME_S GROUND_RUNTIME_S=$GROUND_RUNTIME_S ANDROID=$ANDROID WAIT_READY_MIN=20
EOF

# ---- 5. start the chain (detached, survives this session) and the image uploader (detached on the Mac)
ssh $BOX "cd /workspace/train && . ./chain_env_na3.sh && nohup setsid bash /workspace/train/code_na3/infra/vast/chain_na_v3.sh > /workspace/train/chain_na3.out 2>&1 < /dev/null &"
sleep 5
say "chain started: $(ssh $BOX 'tail -2 /workspace/train/CHAIN_NA3_STATUS.txt' | tr '\n' ' ')"
NF_ANDROID=$ANDROID nohup bash infra/vast/upload_images_na3.sh "$PLAN" > "$ST/uploader.out" 2>&1 & disown
say "image uploader started (log $ST/uploader.log)"
mkdir -p "$RUNDIR"
cp "$ST/bundle/MANIFEST-bundle.json" "$ST/prepare.out" "$ST/dryrun.out" "$ST/launch.log" "$RUNDIR/" 2>/dev/null
NF_VAST_KEY="$KEY" nohup bash infra/vast/finish_na3.sh "$HARD" "$RUNDIR" > "$RUNDIR/finisher.out" 2>&1 & disown
say "finisher started (copies the results to $RUNDIR with SHA256SUMS, then stops the instance; log $RUNDIR/finisher.log)"
cat <<E
STARTED $(date -u +%FT%TZ). Plan $PLAN, hard stop +${H_HARD} h.
 status : ssh $BOX 'tail -6 /workspace/train/CHAIN_NA3_STATUS.txt; nvidia-smi --query-gpu=utilization.gpu,memory.used --format=csv,noheader; tail -2 /root/nf_watchdog.log'
 images : tail -5 $ST/uploader.log
 stop   : ssh $BOX 'touch /workspace/train/STOP_NA3'   (queue stops before the next stage; the watchdog stops the box after 25 idle minutes)
 results: $RUNDIR (written by the finisher, SHA256SUMS inside); by hand: bash infra/vast/collect_na3.sh $RUNDIR
 finisher: tail -5 $RUNDIR/finisher.log
E

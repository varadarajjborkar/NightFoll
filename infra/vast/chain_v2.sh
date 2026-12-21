#!/usr/bin/env bash
# Serial GPU queue for the plan_v2 and ground_v2 runs on the Vast A100 (one stage at a time, never two GPU jobs).
# Each stage writes a done marker, so rerunning the script resumes. A file /workspace/train/STOP_V2 stops the queue before the next stage;
# NF_DEADLINE (epoch seconds) stops it before a stage that would start after the deadline. The ground part is a separate script that is
# picked up when the planner part ends (chain_v2_ground.sh), so it can be written while the planner trains.
set -u
T=/workspace/train
C=$T/code_v2
TR=$C/ml/train
W=$T/work_plan_v2
IN=$T/input
BASE=LoyalAI/Underdog-Poodle-4B
ST=$T/CHAIN_V2_STATUS.txt
export PYTHONPATH=$TR USE_HUB_KERNELS=NO HF_HUB_OFFLINE=0 PYTHONUNBUFFERED=1 TOKENIZERS_PARALLELISM=false CUDA_VISIBLE_DEVICES=0
mkdir -p $W/logs $W/results $W/cfg $W/done
say() { echo "$(date -u +%FT%TZ) $*" >> $ST; }
stage() {  # stage NAME CMD...
  local name=$1; shift
  [ -f $W/done/$name ] && return 0
  if [ -f $T/STOP_V2 ]; then say "STOPPED before $name (STOP_V2)"; exit 3; fi
  if [ -n "${NF_DEADLINE:-}" ] && [ "$(date +%s)" -gt "$NF_DEADLINE" ]; then say "DEADLINE before $name"; exit 4; fi
  say "START $name"
  ( cd $TR && "$@" ) > $W/logs/$name.log 2>&1
  local rc=$?
  say "END $name rc=$rc"
  [ $rc = 0 ] && touch $W/done/$name
  return $rc
}
say "chain_v2 planner part start"
cp -n $C/ml/train/configs/plan_sft_v2.yaml $W/cfg/plan_v2.yaml
stage plan_v2_sft python -m nf_train.sft --config $W/cfg/plan_v2.yaml
AD=$W/runs/plan_v2/adapter
SETS="--set sealed=$IN/ab/sealed_test.jsonl --set heldout=$IN/ab/heldout_phrasing.jsonl --set pointer=$IN/planner03/dev_pointer.jsonl --set context=$IN/planner_v2/context_sealed300.jsonl"
if [ -f $AD/adapter_config.json ]; then
  stage eval_V2 python -m nf_train.ab_eval run --arm V2 --base $BASE --adapter $AD $SETS --dtype bfloat16 --batch-size 8 --out $W/results/V2.json
  stage eval_W_newcode python -m nf_train.ab_eval run --arm W --base $BASE --adapter $T/work_plan03/runs/plan03/adapter \
    --set sealed=$IN/ab/sealed_test.jsonl --set context=$IN/planner_v2/context_sealed300.jsonl --dtype bfloat16 --batch-size 8 --out $W/results/W_newcode.json
  stage forget_V2 python -m nf_train.forgetting run --arm V2 --base $BASE --adapter $AD --out $W/results/forget_V2.json
  stage forget_compare python -m nf_train.forgetting compare --ref /workspace/bake/work_forget/0.json --arm /workspace/bake/work_forget/W.json --arm $W/results/forget_V2.json --out $W/results/forget_compare.md
else
  say "no planner adapter, skipping planner evals"
fi
say "PLANNER_DONE"
touch $T/PLANNER_V2_DONE
if [ -f $T/chain_v2_ground.sh ]; then
  say "starting ground part"
  bash $T/chain_v2_ground.sh
  say "GROUND_PART_EXIT rc=$?"
fi
touch $T/ALL_DONE_V2
say "ALL_DONE_V2"

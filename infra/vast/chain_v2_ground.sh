#!/usr/bin/env bash
# Ground part of the serial queue (called by chain_v2.sh after the planner evals). Same rules: one GPU stage at a time, done markers, STOP_V2 and NF_DEADLINE.
set -u
T=/workspace/train
C=$T/code_v2
TR=$C/ml/train
W=$T/work_ground_v2
BASE=Hcompany/Holo-3.1-4B
ST=$T/CHAIN_V2_STATUS.txt
export PYTHONPATH=$TR USE_HUB_KERNELS=NO HF_HUB_OFFLINE=0 PYTHONUNBUFFERED=1 TOKENIZERS_PARALLELISM=false CUDA_VISIBLE_DEVICES=0
mkdir -p $W/logs $W/results $W/cfg $W/done
say() { echo "$(date -u +%FT%TZ) $*" >> $ST; }
stage() {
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
cp -n $C/ml/train/configs/ground_sft_v2.yaml $W/cfg/ground_v2.yaml
stage ground_v2_sft python -m nf_train.sft --config $W/cfg/ground_v2.yaml
AD=$W/runs/ground_v2/adapter
EV="python -m nf_train.eval_ground --base $BASE --batch-size 8 --dtype bfloat16"
if [ -f $AD/adapter_config.json ]; then
  stage ssv2_new $EV --adapter $AD --max-pixels 2073600 --data /workspace/eval/ss_v2.jsonl --out $W/results/ssv2_new.json
  stage sspro_new $EV --adapter $AD --max-pixels 2073600 --data /workspace/eval/ss_pro.jsonl --out $W/results/sspro_new.json
  stage dev_new $EV --adapter $AD --max-pixels 2073600 --data $T/work_ground/dev_ground.jsonl --out $W/results/dev_new.json
  # same-resolution reference: the v2 final adapter (chosen_adapter of the first run) at 2,073,600 px, only if time remains (deadline check is in stage)
  # the two reference evals are optional: they start only before REF_DEADLINE (epoch seconds, default 11:55 UTC today) to stay above the credit floor
  REF_DEADLINE=${REF_DEADLINE:-$(date -u -d "today 11:55" +%s)}
  if [ "$(date +%s)" -lt "$REF_DEADLINE" ]; then
  stage sspro_v2final_2mp $EV --adapter $T/work_ground/chosen_adapter --max-pixels 2073600 --data /workspace/eval/ss_pro.jsonl --out $W/results/sspro_v2final_2mp.json
  stage ssv2_v2final_2mp $EV --adapter $T/work_ground/chosen_adapter --max-pixels 2073600 --data /workspace/eval/ss_v2.jsonl --out $W/results/ssv2_v2final_2mp.json
  else say "skipping 2mp reference evals (past REF_DEADLINE)"; fi
else
  say "no grounder adapter, skipping grounder evals"
fi
say "GROUND_DONE"

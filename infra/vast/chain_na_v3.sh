#!/usr/bin/env bash
# One serial GPU queue for the new-action session on the Vast A100: planner v3, its evals and the forgetting probe, then grounder na_v3 and its evals.
# Never two GPU jobs at once. Each stage writes a done marker, so rerunning the script resumes. /workspace/train/STOP_NA3 stops the queue before the next stage;
# NF_DEADLINE (epoch seconds) stops it before a stage that would start after the deadline; NF_OPT_DEADLINE gates the optional baseline evals.
# The grounder stage needs /workspace/gdata_na/READY (images staged and verified by the uploader); without it the script exits 5 at once (GPU idle for under a minute)
# and is started again when the images are there. Plan B or C: set PLAN_ROWS, PLAN_RUNTIME_S, GROUND_RUNTIME_S and upload the matching data.
set -u
T=/workspace/train
C=$T/code_na3
TR=$C/ml/train
IN=$T/input
WP=$T/work_plan_v3
WG=$T/work_ground_na
BASE_P=LoyalAI/Underdog-Poodle-4B
BASE_G=Hcompany/Holo-3.1-4B
ST=$T/CHAIN_NA3_STATUS.txt
GD=/workspace/gdata_na
HE=/workspace/eval/heldout
export PYTHONPATH=$TR USE_HUB_KERNELS=NO HF_HUB_OFFLINE=0 PYTHONUNBUFFERED=1 TOKENIZERS_PARALLELISM=false CUDA_VISIBLE_DEVICES=0
mkdir -p $WP/logs $WP/results $WP/cfg $WP/done $WG/logs $WG/results $WG/cfg $WG/done
say() { echo "$(date -u +%FT%TZ) $*" >> $ST; }
stage() {  # stage NAME CMD...   (marker per stage; STOP file and deadline checked before it starts)
  local name=$1; shift
  local W=$WP; [ "${STAGE_DIR:-p}" = g ] && W=$WG
  [ -f $W/done/$name ] && return 0
  if [ -f $T/STOP_NA3 ]; then say "STOPPED before $name (STOP_NA3)"; exit 3; fi
  if [ -n "${NF_DEADLINE:-}" ] && [ "$(date +%s)" -gt "$NF_DEADLINE" ]; then say "DEADLINE before $name"; exit 4; fi
  say "START $name"
  ( cd $TR && "$@" ) > $W/logs/$name.log 2>&1
  local rc=$?
  say "END $name rc=$rc"
  [ $rc = 0 ] && touch $W/done/$name
  return $rc
}
optional() {  # optional NAME CMD...: only before NF_OPT_DEADLINE (default: no limit)
  if [ -n "${NF_OPT_DEADLINE:-}" ] && [ "$(date +%s)" -gt "$NF_OPT_DEADLINE" ]; then say "skipping optional $1 (past NF_OPT_DEADLINE)"; return 0; fi
  stage "$@"
}

say "chain_na_v3 start"
# ---- preflight (CPU only): inputs exist, absent planner sources become empty files so the mix still builds
python3 - <<'PY' >> $ST 2>&1
import os, re, sys, yaml
c = yaml.safe_load(open("/workspace/train/code_na3/ml/train/configs/plan_sft_v3.yaml"))
miss = []
for k, p in c["data"]["sources"].items():
    if not os.path.exists(p):
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(p, "w").close()
        miss.append(k)
print("preflight: planner sources missing and left empty:", miss)
for p in (c["init_adapter"], "/workspace/train/work_ground_v2/runs/ground_v2/best_metric/adapter"):
    print("preflight: init adapter", p, "ok" if os.path.exists(p) else "MISSING")
PY
cp -n $C/ml/train/configs/plan_sft_v3.yaml $WP/cfg/plan_v3.yaml
cp -n $C/ml/train/configs/ground_sft_na_v3.yaml $WG/cfg/ground_na_v3.yaml
POV="data.total=${PLAN_ROWS:-7500} train.max_runtime_s=${PLAN_RUNTIME_S:-11000}"
GOV="train.max_runtime_s=${GROUND_RUNTIME_S:-35000}"

# ---- planner v3
STAGE_DIR=p
stage plan_v3_sft python -m nf_train.sft --config $WP/cfg/plan_v3.yaml $POV
AD=$WP/runs/plan_v3/adapter
SETS="--set sealed=$IN/ab/sealed_test.jsonl --set heldout=$IN/ab/heldout_phrasing.jsonl --set pointer=$IN/planner03/dev_pointer.jsonl --set context=$IN/planner_v2/context_sealed300.jsonl"
if [ -f $AD/adapter_config.json ]; then
  stage eval_V3 python -m nf_train.ab_eval run --arm V3 --base $BASE_P --adapter $AD $SETS --dtype bfloat16 --batch-size 8 --out $WP/results/V3.json
  stage na_plan_V3 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $AD --data $IN/planner_na/newaction_eval.jsonl --out $WP/results/na_plan_V3.json
  stage forget_V3 python -m nf_train.forgetting run --arm V3 --base $BASE_P --adapter $AD --out $WP/results/forget_V3.json
  stage forget_compare python -m nf_train.forgetting compare --ref /workspace/bake/work_forget/0.json --arm /workspace/bake/work_forget/W.json --arm $T/work_plan_v2/results/forget_V2.json --arm $WP/results/forget_V3.json --out $WP/results/forget_compare.md
  # same new-action set for the planners it is meant to beat (they were never trained on it): W (production) and V2
  optional na_plan_W python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan03/runs/plan03/adapter --data $IN/planner_na/newaction_eval.jsonl --out $WP/results/na_plan_W.json
  optional na_plan_V2 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan_v2/runs/plan_v2/best_metric/adapter --data $IN/planner_na/newaction_eval.jsonl --out $WP/results/na_plan_V2.json
else
  say "no planner adapter, skipping planner evals"
fi
say "PLANNER_V3_DONE"
touch $T/PLANNER_V3_DONE

# ---- grounder na_v3 (needs the staged images)
STAGE_DIR=g
if [ ! -f $GD/READY ]; then say "WAITING_FOR_IMAGES: $GD/READY is missing, grounder not started"; exit 5; fi
stage ground_na_v3_sft python -m nf_train.sft --config $WG/cfg/ground_na_v3.yaml $GOV
AG=$WG/runs/ground_na_v3/adapter
OLD=$T/work_ground_v2/runs/ground_v2/best_metric/adapter
EV="python -m nf_train.eval_ground --base $BASE_G --batch-size 8 --dtype bfloat16 --max-pixels 2073600"
NAEV="python -m nf_train.eval_newaction ground"
if [ -f $AG/adapter_config.json ]; then
  stage dev_new $EV --adapter $AG --data $T/work_ground/dev_ground.jsonl --out $WG/results/dev_new.json
  stage natest_new $EV --adapter $AG --data $GD/test_na.jsonl --root $GD --out $WG/results/natest_new.json
  stage natest_report_new $NAEV --result $WG/results/natest_new.json --data $GD/test_na.jsonl --out $WG/results/natest_report_new.json
  stage uiv_new $EV --adapter $AG --data $HE/ui_vision.jsonl --out $WG/results/uiv_new.json
  stage osg_new $EV --adapter $AG --data $HE/osworld_g.jsonl --out $WG/results/osg_new.json
  stage ssv2_new $EV --adapter $AG --data /workspace/eval/ss_v2.jsonl --out $WG/results/ssv2_new.json
  stage sspro_new $EV --adapter $AG --data /workspace/eval/ss_pro.jsonl --out $WG/results/sspro_new.json
  # the same sets for the v2-new adapter (the warm start): paired comparison on never-trained data. ssv2, sspro and dev at 2 MP already exist in vast-2026-12-20.
  optional natest_old $EV --adapter $OLD --data $GD/test_na.jsonl --root $GD --out $WG/results/natest_old.json
  optional natest_report_old $NAEV --result $WG/results/natest_old.json --data $GD/test_na.jsonl --out $WG/results/natest_report_old.json
  optional uiv_old $EV --adapter $OLD --data $HE/ui_vision.jsonl --out $WG/results/uiv_old.json
  optional osg_old $EV --adapter $OLD --data $HE/osworld_g.jsonl --out $WG/results/osg_old.json
else
  say "no grounder adapter, skipping grounder evals"
fi
say "GROUND_NA3_DONE"
touch $T/ALL_DONE_NA3
say "ALL_DONE_NA3"

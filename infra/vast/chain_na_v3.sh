#!/usr/bin/env bash
# One serial GPU queue for the new-action session on the Vast A100: planner v3, its evals and the forgetting probe, then grounder na_v3 and its evals.
# Never two GPU jobs at once. Each stage writes a done marker, so rerunning the script resumes. /workspace/train/STOP_NA3 stops the queue before the next stage;
# NF_DEADLINE (epoch seconds) stops it before a stage that would start after the deadline; NF_OPT_DEADLINE gates the optional baseline evals.
# The grounder stage needs /workspace/gdata_na/READY (images staged and verified by the uploader); without it the script exits 5 at once (GPU idle for under a minute)
# and is started again when the images are there. Plan B or C: set PLAN_ROWS, PLAN_RUNTIME_S, GROUND_RUNTIME_S and upload the matching data.
# Session 14 changes: the grounder warm-starts from the OLD v2 final adapter (work_ground/chosen_adapter); the untrained base is scored at 2 MP as the missing control; the
# base controls that need no new images run BEFORE the READY check so a slow image copy costs no idle GPU; the READY wait polls up to WAIT_READY_MIN minutes (default 20,
# below the 25 minute idle watchdog); the planner is also scored on the live regression cases and against W and V2 on every set (paired stages are CPU only).
# Session 15: ANDROID=1 (default) adds the phone share: planner Android tool-choice eval for V3, W and V2 (android_eval.jsonl, 19-tool list of the 0.4.0 draft) and the Android
# click test (test_android.jsonl, AndroidControl held-out episodes) for the new adapter, the old final and the untrained base. ANDROID=0 skips those stages (launch --no-android).
# Session 16: planner sources that do not exist are REMOVED from the mix (the row count stays at PLAN_ROWS); extra sources shipped by `prepare_na3.py --planner-source` are
# added from train/input/planner_v3/planner_extra.json; a source the V2 run already used (general, nightfoll, pointer, negatives, context_block, when2call, toolace, hermes,
# glaive) that is missing is FATAL, never silently empty. The HF token (if the launch put one at /root/.nf_hf_token) is exported as HF_TOKEN and the file is deleted when the
# script ends. On any end (done, STOP, deadline, images missing) it writes CHAIN_END_NA3 and, unless the end was a wait for images, holds the box for up to 60 minutes with
# /root/nf_keepalive so the Mac finisher can copy the results (COLLECTED_NA3 ends the hold; the hard deadline of the watchdog still applies).
# Launched by infra/vast/launch_na_v3.sh (it sets NF_DEADLINE, PLAN_ROWS, PLAN_RUNTIME_S, GROUND_RUNTIME_S and starts the watchdog).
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
ANDROID=${ANDROID:-1}
export PYTHONPATH=$TR USE_HUB_KERNELS=NO HF_HUB_OFFLINE=0 PYTHONUNBUFFERED=1 TOKENIZERS_PARALLELISM=false CUDA_VISIBLE_DEVICES=0
mkdir -p $WP/logs $WP/results $WP/cfg $WP/done $WG/logs $WG/results $WG/cfg $WG/done
say() { echo "$(date -u +%FT%TZ) $*" >> $ST; }
[ -f /root/.nf_hf_token ] && export HF_TOKEN="$(cat /root/.nf_hf_token)"
END_REASON=${END_REASON:-ABNORMAL}
on_exit() {
  rm -f /root/.nf_hf_token
  echo "$END_REASON" > $T/CHAIN_END_NA3
  say "CHAIN_END $END_REASON"
  if [ "$END_REASON" != WAITING_FOR_IMAGES ]; then
    touch /root/nf_keepalive
    local w=0
    while [ ! -f $T/COLLECTED_NA3 ] && [ $w -lt 60 ]; do sleep 60; w=$((w + 1)); done
    rm -f /root/nf_keepalive
  fi
}
trap on_exit EXIT
rm -f $T/CHAIN_END_NA3
stage() {  # stage NAME CMD...   (marker per stage; STOP file and deadline checked before it starts)
  local name=$1; shift
  local W=$WP; [ "${STAGE_DIR:-p}" = g ] && W=$WG
  [ -f $W/done/$name ] && return 0
  if [ -f $T/STOP_NA3 ]; then say "STOPPED before $name (STOP_NA3)"; END_REASON=STOPPED; exit 3; fi
  if [ -n "${NF_DEADLINE:-}" ] && [ "$(date +%s)" -gt "$NF_DEADLINE" ]; then say "DEADLINE before $name"; END_REASON=DEADLINE; exit 4; fi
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
# ---- preflight (CPU only): required inputs exist, optional planner sources are dropped from the mix when absent, extra sources are added
cp -n $C/ml/train/configs/plan_sft_v3.yaml $WP/cfg/plan_v3.yaml
python $C/infra/vast/na3_preflight.py >> $ST 2>&1 || { END_REASON=PREFLIGHT_FAILED; exit 6; }
cp -n $C/ml/train/configs/ground_sft_na_v3.yaml $WG/cfg/ground_na_v3.yaml
POV="data.total=${PLAN_ROWS:-7500} train.max_runtime_s=${PLAN_RUNTIME_S:-11000}"
GOV="train.max_runtime_s=${GROUND_RUNTIME_S:-35000}"

# ---- planner v3
STAGE_DIR=p
stage plan_v3_sft python -m nf_train.sft --config $WP/cfg/plan_v3.yaml $POV
AD=$WP/runs/plan_v3/adapter
SETS="--set sealed=$IN/ab/sealed_test.jsonl --set heldout=$IN/ab/heldout_phrasing.jsonl --set pointer=$IN/planner03/dev_pointer.jsonl --set context=$IN/planner_v2/context_sealed300.jsonl"
REG="python -m nf_train.eval_regress"
if [ -f $AD/adapter_config.json ]; then
  stage eval_V3 python -m nf_train.ab_eval run --arm V3 --base $BASE_P --adapter $AD $SETS --dtype bfloat16 --batch-size 8 --out $WP/results/V3.json
  stage regress_V3 $REG run --base $BASE_P --adapter $AD --cases /workspace/eval/demo_regression.jsonl --out $WP/results/regress_V3.json
  stage na_plan_V3 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $AD --data $IN/planner_na/newaction_eval.jsonl --out $WP/results/na_plan_V3.json
  stage forget_V3 python -m nf_train.forgetting run --arm V3 --base $BASE_P --adapter $AD --out $WP/results/forget_V3.json
  stage forget_compare python -m nf_train.forgetting compare --ref /workspace/bake/work_forget/0.json --arm /workspace/bake/work_forget/W.json --arm $T/work_plan_v2/results/forget_V2.json --arm $WP/results/forget_V3.json --out $WP/results/forget_compare.md
  # the planners V3 has to beat, on the same sets and code: W (production) on sealed, held-out, pointer, context (the old W.json has no context set), V2 already has all four
  stage eval_W_v3code python -m nf_train.ab_eval run --arm W --base $BASE_P --adapter $T/work_plan03/runs/plan03/adapter $SETS --dtype bfloat16 --batch-size 8 --out $WP/results/W.json
  stage regress_W $REG run --base $BASE_P --adapter $T/work_plan03/runs/plan03/adapter --cases /workspace/eval/demo_regression.jsonl --out $WP/results/regress_W.json
  stage regress_V2 $REG run --base $BASE_P --adapter $T/work_plan_v2/runs/plan_v2/best_metric/adapter --cases /workspace/eval/demo_regression.jsonl --out $WP/results/regress_V2.json
  stage na_plan_W python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan03/runs/plan03/adapter --data $IN/planner_na/newaction_eval.jsonl --out $WP/results/na_plan_W.json
  stage na_plan_V2 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan_v2/runs/plan_v2/best_metric/adapter --data $IN/planner_na/newaction_eval.jsonl --out $WP/results/na_plan_V2.json
  # planner v3 sources: their eval-split rows (300 per source, never trained on), per source, V3 against W (mandatory) and V2 (optional); paired McNemar per source on CPU
  if [ -s $IN/planner_v3/eval_v3.jsonl ]; then
    EV3=$IN/planner_v3/eval_v3.jsonl
    stage v3set_V3 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $AD --data $EV3 --out $WP/results/v3set_V3.json
    stage v3set_W python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan03/runs/plan03/adapter --data $EV3 --out $WP/results/v3set_W.json
    optional v3set_V2 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan_v2/runs/plan_v2/best_metric/adapter --data $EV3 --out $WP/results/v3set_V2.json
    stage paired_v3set_V3_W python scripts/na3_paired_plan.py --a W=$WP/results/v3set_W.json --b V3=$WP/results/v3set_V3.json --data $EV3 --out $WP/results/paired_v3set_W_V3.md
    [ -f $WP/results/v3set_V2.json ] && stage paired_v3set_V3_V2 python scripts/na3_paired_plan.py --a V2=$WP/results/v3set_V2.json --b V3=$WP/results/v3set_V3.json --data $EV3 --out $WP/results/paired_v3set_V2_V3.md
  fi
  if [ "$ANDROID" = 1 ] && [ -s $IN/planner_android/android_eval.jsonl ]; then
    stage android_plan_V3 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $AD --data $IN/planner_android/android_eval.jsonl --out $WP/results/android_plan_V3.json
    optional android_plan_W python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan03/runs/plan03/adapter --data $IN/planner_android/android_eval.jsonl --out $WP/results/android_plan_W.json
    optional android_plan_V2 python -m nf_train.eval_newaction plan --base $BASE_P --adapter $T/work_plan_v2/runs/plan_v2/best_metric/adapter --data $IN/planner_android/android_eval.jsonl --out $WP/results/android_plan_V2.json
  fi
  # CPU only: paired McNemar tables and the regression comparison
  stage paired_V3_W python scripts/paired_v2.py --a $WP/results/W.json --b $WP/results/V3.json --a-name W --b-name V3
  stage paired_V3_V2 python scripts/paired_v2.py --a $T/work_plan_v2/results/V2.json --b $WP/results/V3.json --a-name V2 --b-name V3
  stage regress_compare $REG compare --arm W=$WP/results/regress_W.json --arm V2=$WP/results/regress_V2.json --arm V3=$WP/results/regress_V3.json --out $WP/results/regress_compare.md
else
  say "no planner adapter, skipping planner evals"
fi
say "PLANNER_V3_DONE"
touch $T/PLANNER_V3_DONE

# ---- grounder na_v3
STAGE_DIR=g
OLD=$T/work_ground/chosen_adapter
V2N=$T/work_ground_v2/runs/ground_v2/best_metric/adapter
EV="python -m nf_train.eval_ground --base $BASE_G --batch-size 8 --dtype bfloat16 --max-pixels 2073600"
NAEV="python -m nf_train.eval_newaction ground"
DEV=$T/work_ground/dev_ground.jsonl
# base controls that need no staged images (ScreenSpot-v2, ScreenSpot-Pro, dev slice at 2 MP): they fill the wait for the image copy. Old final and v2-new at 2 MP already exist
# in ~/nightfoll-data/runs/vast-2026-12-20/work_ground_v2/results (ssv2_v2final_2mp, sspro_v2final_2mp, dev_v2final_2mp, *_new).
optional ssv2_base $EV --data /workspace/eval/ss_v2.jsonl --out $WG/results/ssv2_base.json
optional sspro_base $EV --data /workspace/eval/ss_pro.jsonl --out $WG/results/sspro_base.json
optional dev_base $EV --data $DEV --out $WG/results/dev_base.json
w=0
while [ ! -f $GD/READY ] && [ $w -lt ${WAIT_READY_MIN:-20} ]; do sleep 60; w=$((w + 1)); done
if [ ! -f $GD/READY ]; then say "WAITING_FOR_IMAGES: $GD/READY is missing after ${WAIT_READY_MIN:-20} min, grounder not started"; END_REASON=WAITING_FOR_IMAGES; exit 5; fi
stage ground_na_v3_sft python -m nf_train.sft --config $WG/cfg/ground_na_v3.yaml $GOV
AG=$WG/runs/ground_na_v3/adapter
if [ -f $AG/adapter_config.json ]; then
  stage dev_new $EV --adapter $AG --data $DEV --out $WG/results/dev_new.json
  stage natest_new $EV --adapter $AG --data $GD/test_na.jsonl --root $GD --out $WG/results/natest_new.json
  stage natest_report_new $NAEV --result $WG/results/natest_new.json --data $GD/test_na.jsonl --out $WG/results/natest_report_new.json
  stage uiv_new $EV --adapter $AG --data $HE/ui_vision.jsonl --out $WG/results/uiv_new.json
  stage osg_new $EV --adapter $AG --data $HE/osworld_g.jsonl --out $WG/results/osg_new.json
  stage ssv2_new $EV --adapter $AG --data /workspace/eval/ss_v2.jsonl --out $WG/results/ssv2_new.json
  stage sspro_new $EV --adapter $AG --data /workspace/eval/ss_pro.jsonl --out $WG/results/sspro_new.json
  # the three arms of the final comparison on never-trained sets: new, old final (the warm start), untrained base (all at 2 MP)
  optional natest_old $EV --adapter $OLD --data $GD/test_na.jsonl --root $GD --out $WG/results/natest_old.json
  optional natest_report_old $NAEV --result $WG/results/natest_old.json --data $GD/test_na.jsonl --out $WG/results/natest_report_old.json
  optional uiv_old $EV --adapter $OLD --data $HE/ui_vision.jsonl --out $WG/results/uiv_old.json
  optional osg_old $EV --adapter $OLD --data $HE/osworld_g.jsonl --out $WG/results/osg_old.json
  optional natest_base $EV --data $GD/test_na.jsonl --root $GD --out $WG/results/natest_base.json
  optional natest_report_base $NAEV --result $WG/results/natest_base.json --data $GD/test_na.jsonl --out $WG/results/natest_report_base.json
  optional uiv_base $EV --data $HE/ui_vision.jsonl --out $WG/results/uiv_base.json
  optional osg_base $EV --data $HE/osworld_g.jsonl --out $WG/results/osg_base.json
  if [ "$ANDROID" = 1 ] && [ -s $GD/test_android.jsonl ]; then
    optional android_new $EV --adapter $AG --data $GD/test_android.jsonl --root $GD --out $WG/results/android_new.json
    optional android_old $EV --adapter $OLD --data $GD/test_android.jsonl --root $GD --out $WG/results/android_old.json
    optional android_base $EV --data $GD/test_android.jsonl --root $GD --out $WG/results/android_base.json
  fi
  # last and lowest priority: the v2-new adapter on the same three never-trained sets
  optional natest_v2new $EV --adapter $V2N --data $GD/test_na.jsonl --root $GD --out $WG/results/natest_v2new.json
  optional uiv_v2new $EV --adapter $V2N --data $HE/ui_vision.jsonl --out $WG/results/uiv_v2new.json
  optional osg_v2new $EV --adapter $V2N --data $HE/osworld_g.jsonl --out $WG/results/osg_v2new.json
else
  say "no grounder adapter, skipping grounder evals"
fi
say "GROUND_NA3_DONE"
touch $T/ALL_DONE_NA3
say "ALL_DONE_NA3"
END_REASON=ALL_DONE

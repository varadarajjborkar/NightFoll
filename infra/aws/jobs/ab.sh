# Planner A/B job: arm 0 (untouched Poodle-4B), arm A (public sets + templates), arm B (A plus teacher data), same recipe, same rows, same seed.
# Needs the coordinator's go-ahead. Launch on g6e.xlarge, about 5 h, data-dir holds ab/ (eval sets, exclude_hashes.txt) and planner/ (jsonl incl. teacher.jsonl):
#   infra/aws/launch.sh --job ab --type g6e.xlarge --allow-train --max-min 360 --volume-gb 120 --data-dir ~/nightfoll-data/datasets/ab-ship
D=/opt/nf/data
BASE=LoyalAI/Underdog-Poodle-4B
SETS="--set sealed=$D/datasets/ab/sealed_test.jsonl --set heldout=$D/datasets/ab/heldout_phrasing.jsonl --set dev=$D/datasets/ab/dev.jsonl"
touch /opt/nf/gpu_phase
FATAL=1 step data_pull aws s3 sync "s3://$NF_BUCKET/jobs/$NF_JOB_ID/data" $D/datasets --only-show-errors
step arm0_eval python -m nf_train.ab_eval run --arm 0 --base $BASE $SETS --out $D/runs/ab/results_0.json
step armA_sft python -m nf_train.sft --config configs/ab_armA.yaml train.max_runtime_s=20000
step armA_eval python -m nf_train.ab_eval run --arm A --base $BASE --adapter $D/runs/ab_armA/adapter $SETS --out $D/runs/ab/results_A.json
step armB_sft python -m nf_train.sft --config configs/ab_armB.yaml train.max_runtime_s=20000
step armB_eval python -m nf_train.ab_eval run --arm B --base $BASE --adapter $D/runs/ab_armB/adapter $SETS --out $D/runs/ab/results_B.json
step compare python -m nf_train.ab_eval compare --a $D/runs/ab/results_A.json --b $D/runs/ab/results_B.json --zero $D/runs/ab/results_0.json --out $D/runs/ab/decision.md
python - <<'PY' | tee /opt/nf/out/budget_check.txt
import json
a, b = (json.load(open(f"/opt/nf/data/runs/ab_arm{x}/metrics.json")) for x in "AB")
print("A", {k: a.get(k) for k in ("train_examples", "steps", "tokens_seen", "stop_reason", "wall_s")})
print("B", {k: b.get(k) for k in ("train_examples", "steps", "tokens_seen", "stop_reason", "wall_s")})
ratio = b["tokens_seen"] / max(1, a["tokens_seen"])
print("token ratio B/A", round(ratio, 3), "OK" if 0.9 <= ratio <= 1.1 and a["stop_reason"] == b["stop_reason"] == "complete" else "BUDGET MISMATCH: do not trust the comparison")
PY
cp -f $D/runs/ab/decision.md $D/runs/ab/decision.json /opt/nf/out/ 2>/dev/null
rm -f /opt/nf/gpu_phase

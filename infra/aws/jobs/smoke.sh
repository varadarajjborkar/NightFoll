# Smoke job on g6.xlarge: install check, data streamed from the Hub, SFT, eval, GRPO, planner SFT, a time-budget autoresearch run, S3 sync.
# Sourced by instance/run_job.sh (has `step`, venv active, cwd ml/train, HF_TOKEN in the environment). Most important steps first,
# so the hard cap cuts only the optional tail.
D=/opt/nf/data
S=$D/datasets/smoke_hf
R=$D/runs
AR=/opt/nf/code/ml/autoresearch
touch /opt/nf/gpu_phase
nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv | tee -a /opt/nf/out/nvidia-smi.txt
step data_stream python scripts/make_smoke_hf.py --out $S --n-train 400 --n-val 60 --n-plan 400
step gen_check python scripts/gen_check.py --model Hcompany/Holo-3.1-4B
step ground_sft python -m nf_train.sft --config configs/smoke_ground.yaml
step ground_eval_sft python -m nf_train.eval_ground --base Hcompany/Holo-3.1-4B --adapter $R/smoke_ground/adapter --data $S/ground_val.jsonl --root $S --max-pixels 1003520 --out $R/smoke_ground/results_sft.json
# GRPO: vLLM colocate first; if it fails, the same config with HF generate so the reward and trainer plumbing is still measured
step vllm_install uv pip install "vllm==0.35.0"
step grpo_vllm python -m nf_train.grpo --config configs/smoke_ground_grpo.yaml
if [ ! -f $R/smoke_ground_grpo/adapter/adapter_config.json ]; then
  step grpo_hf python -m nf_train.grpo --config configs/smoke_ground_grpo.yaml train.use_vllm=false train.max_steps=3
fi
P=LoyalAI/Underdog-Poodle-4B
step plan_eval_base python -m nf_train.eval_plan --base $P --data $S/nightfoll.jsonl --split val --limit 40 --out $R/smoke_plan/results_base.json
step plan_sft python -m nf_train.sft --config configs/smoke_plan.yaml
# autoresearch driver with a 120 s budget on a frozen set made from the val rows (exercises time-budget LR, sealing, metric, keep/revert)
step frozen_smoke python - <<'PY'
import os, shutil, json
S="/opt/nf/data/datasets/smoke_hf"; F="/opt/nf/data/frozen_smoke"
os.makedirs(F+"/images", exist_ok=True)
out=[]
for l in open(S+"/ground_val.jsonl"):
    r=json.loads(l); rel=os.path.basename(r["image"]); shutil.copy(os.path.join(S,r["image"]), F+"/images/"+rel); out.append({**r,"image":rel})
open(F+"/ground_val.jsonl","w").write("\n".join(json.dumps(r) for r in out)+"\n")
print(len(out),"frozen rows")
PY
step ar_seal python $AR/run.py seal --frozen-dir $D/frozen_smoke
step ar_baseline python $AR/run.py run --task ground --base-config $AR/base/smoke_ground.yaml --frozen-dir $D/frozen_smoke --budget-s 120 -m "smoke baseline"
echo "lora: {r: 16, alpha: 32}" > $AR/experiment_ground.yaml
step ar_candidate python $AR/run.py run --task ground --base-config $AR/base/smoke_ground.yaml --frozen-dir $D/frozen_smoke --budget-s 120 -m "smoke candidate"
cp -f $R/autoresearch/results.tsv /opt/nf/out/autoresearch_results.tsv 2>/dev/null
cp -f $R/smoke_ground_grpo/metrics.json /opt/nf/out/grpo_metrics.json 2>/dev/null
cp -f $R/smoke_ground/metrics.json /opt/nf/out/sft_metrics.json 2>/dev/null
cp -f $R/smoke_plan/metrics.json /opt/nf/out/plan_metrics.json 2>/dev/null
nvidia-smi | tee -a /opt/nf/out/nvidia-smi.txt
rm -f /opt/nf/gpu_phase

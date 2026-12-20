# Teacher data job (planner A/B, arm B): build the patched llama.cpp for LoyalAI/loyal-6gb, serve it locally, run nf_train.teacher_gen.
# Needs the coordinator's go-ahead. Launch (g6e.xlarge; the CUDA arch is read from the GPU: sm_89 on L4 and L40S, sm_86 on the A10G of g5):
#   infra/aws/launch.sh --job teacher --type g6e.xlarge --allow-train --max-min 150 --volume-gb 100 --data-dir ~/nightfoll-data/datasets/ab-ship
# where ab-ship/ab/ holds sealed_test.jsonl and heldout_phrasing.jsonl (used ONLY by the local near-duplicate filter, never sent to the teacher).
# Sourced by instance/run_job.sh (has `step`, venv active, cwd ml/train, HF_TOKEN set).
D=/opt/nf/data
export PATH=/usr/local/cuda/bin:$PATH
touch /opt/nf/gpu_phase
FATAL=1 step data_pull aws s3 sync "s3://$NF_BUCKET/jobs/$NF_JOB_ID/data" $D/datasets --only-show-errors
step hf_model bash -c 'hf download LoyalAI/loyal-6gb --local-dir /opt/nf/loyal-6gb'
build_llama() {
  cd /opt/nf && git clone --quiet https://github.com/ggml-org/llama.cpp && cd llama.cpp || return 1
  git checkout --quiet "$(cat /opt/nf/loyal-6gb/runtime/llama-cpp-base-commit.txt)" || return 1
  git apply /opt/nf/loyal-6gb/runtime/llama-cpp-explicit-post.patch || return 1
  cmake -B build -DGGML_CUDA=ON -DCMAKE_CUDA_ARCHITECTURES="$(nvidia-smi --query-gpu=compute_cap --format=csv,noheader | head -1 | tr -d .)" -DLLAMA_CURL=OFF -DCMAKE_BUILD_TYPE=Release >/dev/null || return 1
  cmake --build build -j4 --target llama-server 2>&1 | tail -3
  test -x build/bin/llama-server
}
FATAL=1 step build_llama build_llama
cd /opt/nf/code/ml/train
# 16 parallel slots of 6144 tokens; thinking off; recommended sampling from the model card (presence penalty is set per request)
nohup /opt/nf/llama.cpp/build/bin/llama-server --model /opt/nf/loyal-6gb/loyal-6gb.gguf --alias loyal --ctx-size 98304 -np 16 --gpu-layers 99 \
  --flash-attn on --jinja --reasoning-budget 0 --temp 1.0 --top-p 0.95 --top-k 20 --min-p 0 --host 127.0.0.1 --port 8080 > /opt/nf/out/llama-server.log 2>&1 &
for i in $(seq 1 120); do curl -sf http://127.0.0.1:8080/health >/dev/null && break; sleep 5; done
step teacher_probe python -m nf_train.teacher_gen --target 20 --max-requests 8 --workers 8 --exclude $D/datasets/ab/sealed_test.jsonl $D/datasets/ab/heldout_phrasing.jsonl --out /opt/nf/out/teacher_probe.jsonl
# the probe prints rows and reject counts; the full run follows. Time cap: stop generating after 70 minutes, keep what passed.
step teacher_gen timeout 4500 python -m nf_train.teacher_gen --target 8000 --max-requests 4000 --workers 16 --exclude $D/datasets/ab/sealed_test.jsonl $D/datasets/ab/heldout_phrasing.jsonl --out /opt/nf/out/teacher.jsonl
grep -E "tokens per second|eval time" /opt/nf/out/llama-server.log | tail -20 > /opt/nf/out/llama-throughput.txt
pkill -f llama-server
rm -f /opt/nf/gpu_phase

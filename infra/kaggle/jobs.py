"""Job definitions for infra/kaggle/runner.py. A job is `def name(R, env)`: R is the runner module, env its Env (repo, train dir, environment).

Jobs:
  ab      planner A/B on 2 x T4 (or any box with 2 GPUs): arm 0 eval, teacher data with loyal-6gb, arm A and arm B SFT in parallel, evals, decision.
  ground  grounder SFT (Holo-3.1-4B) on the attached nfdata-* kernel outputs, DDP-free (one GPU each is not enough memory headroom, so 1 process per GPU
          on disjoint halves is NOT used; a single process uses GPU 0 and GPU 1 runs the eval of the previous checkpoint when it exists).

Everything is parametrised through environment variables (set in the kernel script header) so a rented box can override: NF_AB_ROWS (rows per arm),
NF_TEACHER_ROWS, NF_EVAL_LIMIT, NF_GROUND_ROWS.
"""

from __future__ import annotations

import json
import os
import threading
import time

import yaml

LLAMA_BUILD = r'''#!/usr/bin/env bash
# Patched llama.cpp for LoyalAI/loyal-6gb. CUDA arch from the GPU. CUDA 13 + cmake 3.31: help FindCUDAToolkit find libcuda, else GGML_CUDA_NO_VMM.
set -u
export HF_HUB_OFFLINE=0
T=$1; mkdir -p $T/llama; cd $T/llama
python - <<'PY'
import os
from huggingface_hub import snapshot_download, hf_hub_download, list_repo_files
d = os.environ["T"] + "/llama/loyal-6gb"
snapshot_download("LoyalAI/loyal-6gb", allow_patterns=["runtime/*", "*.md", "config.json"], local_dir=d)
for f in [f for f in list_repo_files("LoyalAI/loyal-6gb") if f.endswith(".gguf")]:
    hf_hub_download("LoyalAI/loyal-6gb", f, local_dir=d)
PY
[ -d src ] || git clone --quiet https://github.com/ggml-org/llama.cpp src || exit 11
cd src
git checkout --quiet "$(cat ../loyal-6gb/runtime/llama-cpp-base-commit.txt)" || exit 12
git apply ../loyal-6gb/runtime/llama-cpp-explicit-post.patch 2>/dev/null || git apply --check -R ../loyal-6gb/runtime/llama-cpp-explicit-post.patch || exit 13
ARCH=$(nvidia-smi --query-gpu=compute_cap --format=csv,noheader | head -1 | tr -d .)
STUB=$(find /usr/local/cuda* -name libcuda.so -path '*stubs*' 2>/dev/null | head -1)
CM="-DGGML_CUDA=ON -DCMAKE_CUDA_ARCHITECTURES=$ARCH -DLLAMA_CURL=OFF -DCMAKE_BUILD_TYPE=Release"
OK=0
if [ -n "$STUB" ]; then
  cmake -B build $CM -DCUDAToolkit_ROOT=/usr/local/cuda -DCUDA_cuda_driver_LIBRARY=$STUB -DCMAKE_LIBRARY_PATH=$(dirname $STUB) > ../cmake.log 2>&1 && OK=1
fi
if [ $OK = 0 ]; then rm -rf build; cmake -B build $CM -DGGML_CUDA_NO_VMM=ON > ../cmake2.log 2>&1 || exit 14; fi
nice -n 19 cmake --build build -j${NF_LLAMA_J:-2} --target llama-server > ../build.log 2>&1 || exit 15
test -x build/bin/llama-server || exit 16
echo BUILD_OK
'''

TEACHER = r'''#!/usr/bin/env bash
# Serve loyal-6gb with the patched llama-server on the GPU in CUDA_VISIBLE_DEVICES, run teacher_gen against it, always stop the server.
set -u
T=$1; OUT=$2; N=$3; EXCL="$4"
SRV=$T/llama/src/build/bin/llama-server
GG=$(ls $T/llama/loyal-6gb/*.gguf | head -1)
$SRV --model $GG --alias loyal --ctx-size 49152 -np 8 --gpu-layers 99 --flash-attn on --jinja --reasoning-budget 0 --temp 1.0 --top-p 0.95 --top-k 20 --min-p 0 \
  --host 127.0.0.1 --port 8080 > $OUT.server.log 2>&1 &
PID=$!
trap 'kill $PID 2>/dev/null' EXIT
for i in $(seq 1 90); do curl -sf http://127.0.0.1:8080/health >/dev/null && break; kill -0 $PID 2>/dev/null || { echo "server died"; tail -5 $OUT.server.log; exit 21; }; sleep 5; done
curl -sf http://127.0.0.1:8080/health >/dev/null || { echo "server never became healthy"; exit 22; }
T0=$(date +%s)
python -m nf_train.teacher_gen --target $N --workers 16 --max-requests $((N / 2 + 100)) --exclude $EXCL --out $OUT
echo "teacher_wall_s $(( $(date +%s) - T0 ))"
grep -E "tokens per second|eval time" $OUT.server.log | tail -10
'''


def write(path: str, text: str) -> str:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    return path


def planner_cfg(env, R, name: str, rows: int, teacher: str | None, data_dir: str, ab_dir: str, arm_overrides: dict | None = None) -> dict:
    """Reduced-mix planner SFT for a T4: fp16, suffix loss, `rows` examples, 1 epoch. Arm B swaps 20 percent of the rows for teacher data.

    Tool lists are trimmed (gold tools plus 6 to 12 random others, mean prompt about 1.0k tokens): full 50-tool prompts (4.1k tokens) do not fit in 14.5 GB
    on a T4 because SDPA falls back to the math path there. Evaluation still uses the full catalogue.
    """
    sources = {k: f"{data_dir}/{k}.jsonl" for k in ("nightfoll", "toolace", "hermes", "when2call", "glaive")}
    weights = {"nightfoll": 0.65, "toolace": 0.10, "hermes": 0.07, "when2call": 0.10, "glaive": 0.08}
    if teacher:
        sources["teacher"] = teacher
        weights = {"nightfoll": 0.45, "teacher": 0.20, "toolace": 0.10, "hermes": 0.07, "when2call": 0.10, "glaive": 0.08}
    data = {"sources": sources, "weights": weights, "total": rows, "max_val": 100, "full_tools_prob": 0.0, "distractors": [6, 12], "max_len": 2400,
            "exclude_hashes_file": f"{ab_dir}/exclude_hashes.txt"}
    train = {"lr": 2.0e-4, "epochs": 1, "per_device_batch": 1, "grad_accum": 8, "warmup": 0.03, "scheduler": "cosine", "eval_steps": 100, "save_steps": 50,
             "logging_steps": 5, "dtype": "float16", "attn": "sdpa", "workers": 2, "seed": 0, "resume": True, "load_best": False}
    cfg = {"task": "plan", "base_model": "LoyalAI/Underdog-Poodle-4B", "output_dir": f"{R.RUNS}/{name}", "data": data, "lora": {"r": 32, "alpha": 64, "dropout": 0.05},
           "train": train, "preflight": {"params_b": 4.7, "seq_len": 2000, "min_free_disk_gb": 5, "min_free_ram_gb": 3, "require_cuda": True, "vram_check": False}}
    for k, v in (arm_overrides or {}).items():
        node = cfg
        parts = k.split(".")
        for p in parts[:-1]:
            node = node[p]
        node[parts[-1]] = v
    return cfg


def lanes(R, spec: dict[str, list[tuple]]) -> None:
    """Run several sequences of stages at once (one lane per GPU). Each stage tuple: (name, cmd, env, timeout). First failure kills everything."""
    errors: list[str] = []

    def run(lane: str, items: list[tuple]) -> None:
        try:
            for name, cmd, env, timeout in items:
                if errors:
                    return
                R.stage(name, cmd, env, timeout=timeout)
        except Exception as e:  # Fail or anything else
            errors.append(f"{lane}: {e}")
            R._kill_children()

    ths = [threading.Thread(target=run, args=(k, v), daemon=True) for k, v in spec.items()]
    for t in ths:
        t.start()
    for t in ths:
        t.join()
    if errors:
        raise R.Fail("; ".join(errors))


def ab(R, env) -> None:
    rows = int(os.environ.get("NF_AB_ROWS", "3000"))
    teacher_rows = int(os.environ.get("NF_TEACHER_ROWS", str(int(rows * 0.2 * 1.6))))
    ev_limit = int(os.environ.get("NF_EVAL_LIMIT", "0"))
    R.pip_install(env)
    pl = R.find("planner/nightfoll.jsonl")
    sealed = R.find("ab/sealed_test.jsonl")
    if not pl or not sealed:
        raise R.Fail("planner dataset (varadarajborkar/nightfoll-planner) not attached")
    data_dir, ab_dir = os.path.dirname(pl), os.path.dirname(sealed)
    cfgd = f"{R.WORK}/cfg"
    sets = f"--set sealed={ab_dir}/sealed_test.jsonl --set heldout={ab_dir}/heldout_phrasing.jsonl" + (f" --set dev={ab_dir}/dev.jsonl" if os.environ.get("NF_EVAL_DEV") else "") + (f" --limit {ev_limit}" if ev_limit else "")
    base = "LoyalAI/Underdog-Poodle-4B"
    gpu = lambda i: dict(env.env, CUDA_VISIBLE_DEVICES=str(i))  # noqa: E731
    sft_env = lambda i: R.no_fla(gpu(i), cfgd)  # noqa: E731  (training: torch fallback is as fast as fla on a T4 and avoids Triton compiles)
    ev = lambda arm, adapter, i: (f"eval_{arm}", f"cd {env.train} && python -m nf_train.ab_eval run --arm {arm} --base {base} {adapter} {sets} --dtype float16 --batch-size 1 "  # noqa: E731
                                  f"--out {R.WORK}/results/{arm}.json", gpu(i), 7200)
    os.makedirs(f"{R.WORK}/results", exist_ok=True)
    tpath = f"{R.RUNS}/teacher/teacher.jsonl"
    os.makedirs(f"{R.RUNS}/teacher", exist_ok=True)
    cfgA = write(f"{cfgd}/armA.yaml", yaml.safe_dump(planner_cfg(env, R, "armA", rows, None, data_dir, ab_dir)))
    cfgB = write(f"{cfgd}/armB.yaml", yaml.safe_dump(planner_cfg(env, R, "armB", rows, tpath, data_dir, ab_dir)))
    build = write(f"{cfgd}/build_llama.sh", LLAMA_BUILD)
    teach = write(f"{cfgd}/teacher.sh", TEACHER)
    tenv = dict(env.env, T=R.TEMP)
    R.stage("hold_eval_sets_check", f"python -c \"import json;print(sum(1 for _ in open('{ab_dir}/sealed_test.jsonl')))\"", env.env, timeout=60)
    bud = int(max(R.left() - 3600, 3600))
    wait_build = f"for i in $(seq 1 360); do [ -f {R.DONE}/llama_build ] && exit 0; sleep 10; done; echo llama build not finished; exit 1"
    lanes(R, {
        # GPU 0: arm A trains straight away, then is evaluated
        "gpu0": [("armA_sft", R.sft_cmd(env, cfgA, "armA", {"train.max_runtime_s": bud}), sft_env(0), 40000), ev("A", f"--adapter {R.RUNS}/armA/adapter", 0)],
        # GPU 1: baseline eval while llama.cpp compiles on the CPU, then teacher data, then arm B (same rows, same recipe), then its eval
        "gpu1": [ev("0", "", 1), ("wait_llama_build", wait_build, env.env, 3700),
                 ("teacher", f"cd {env.train} && bash {teach} {R.TEMP} {tpath} {teacher_rows} '{ab_dir}/sealed_test.jsonl {ab_dir}/heldout_phrasing.jsonl'", gpu(1), 7200),
                 ("armB_sft", R.sft_cmd(env, cfgB, "armB", {"train.max_runtime_s": bud}), sft_env(1), 40000), ev("B", f"--adapter {R.RUNS}/armB/adapter", 1)],
        "cpu": [("llama_build", f"bash {build} {R.TEMP}", tenv, 3600)],
    })
    R.stage("compare", f"cd {env.train} && python -m nf_train.ab_eval compare --a {R.WORK}/results/A.json --b {R.WORK}/results/B.json --zero {R.WORK}/results/0.json "
            f"--out {R.WORK}/results/decision.md", env.env, timeout=600)
    shutil_copy = f"cp -f {R.RUNS}/teacher/teacher.jsonl {R.WORK}/teacher.jsonl; cp -rf {R.RUNS}/armA/metrics.json {R.WORK}/results/armA_metrics.json; cp -rf {R.RUNS}/armB/metrics.json {R.WORK}/results/armB_metrics.json"
    R.stage("collect_small", shutil_copy, env.env, timeout=120, optional=True)


def ab_box(R, env) -> None:
    """Planner A/B on one big card (A100 40 GB): bf16, fla on, a share of rows with the full 50-tool prompt (NF_FULL_TOOLS_PROB, default 0.5).

    One GPU lane (arm A, eval A, teacher data, arm B, eval B, baseline eval) and a CPU lane (llama.cpp build, niced, NF_LLAMA_J jobs) that overlaps arm A.
    Env: NF_AB_ROWS (default 3000), NF_TEACHER_ROWS, NF_EVAL_LIMIT, NF_EVAL_BS (default 8), NF_PB (per-device batch, 2), NF_ACCUM (4), NF_EPOCHS (1).
    """
    rows = int(os.environ.get("NF_AB_ROWS", "3000"))
    teacher_rows = int(os.environ.get("NF_TEACHER_ROWS", str(int(rows * 0.2 * 1.6))))
    ev_limit = int(os.environ.get("NF_EVAL_LIMIT", "0"))
    pl = R.find("planner/nightfoll.jsonl")
    sealed = R.find("ab/sealed_test.jsonl")
    if not pl or not sealed:
        raise R.Fail("planner or ab inputs not found under NF_INPUT")
    data_dir, ab_dir = os.path.dirname(pl), os.path.dirname(sealed)
    cfgd = f"{R.WORK}/cfg"
    sets = f"--set sealed={ab_dir}/sealed_test.jsonl --set heldout={ab_dir}/heldout_phrasing.jsonl" + (f" --limit {ev_limit}" if ev_limit else "")
    base = "LoyalAI/Underdog-Poodle-4B"
    gpu = dict(env.env, CUDA_VISIBLE_DEVICES="0")
    ov = {"train.dtype": "bfloat16", "train.per_device_batch": int(os.environ.get("NF_PB", "2")), "train.grad_accum": int(os.environ.get("NF_ACCUM", "4")),
          "train.epochs": int(os.environ.get("NF_EPOCHS", "1")), "train.workers": 4, "train.save_steps": 25, "train.eval_steps": 100,
          "data.full_tools_prob": float(os.environ.get("NF_FULL_TOOLS_PROB", "0.5")), "data.max_len": 5000}
    ev = lambda arm, adapter: (f"eval_{arm}", f"cd {env.train} && python -m nf_train.ab_eval run --arm {arm} --base {base} {adapter} {sets} --dtype bfloat16 "  # noqa: E731
                               f"--batch-size {os.environ.get('NF_EVAL_BS', '8')} --out {R.WORK}/results/{arm}.json", gpu, 7200)
    os.makedirs(f"{R.WORK}/results", exist_ok=True)
    tpath = f"{R.RUNS}/teacher/teacher.jsonl"
    os.makedirs(f"{R.RUNS}/teacher", exist_ok=True)
    cfgA = write(f"{cfgd}/armA.yaml", yaml.safe_dump(planner_cfg(env, R, "armA", rows, None, data_dir, ab_dir, ov)))
    cfgB = write(f"{cfgd}/armB.yaml", yaml.safe_dump(planner_cfg(env, R, "armB", rows, tpath, data_dir, ab_dir, ov)))
    build = write(f"{cfgd}/build_llama.sh", LLAMA_BUILD)
    teach = write(f"{cfgd}/teacher.sh", TEACHER)
    tenv = dict(env.env, T=R.TEMP)
    bud = int(max(R.left() - 3600, 3600))
    wait_build = f"for i in $(seq 1 360); do [ -f {R.DONE}/llama_build ] && exit 0; sleep 10; done; echo llama build not finished; exit 1"
    lanes(R, {
        "gpu0": [("armA_sft", R.sft_cmd(env, cfgA, "armA", {"train.max_runtime_s": bud}), gpu, 40000), ev("A", f"--adapter {R.RUNS}/armA/adapter"),
                 ("wait_llama_build", wait_build, env.env, 3700),
                 ("teacher", f"cd {env.train} && bash {teach} {R.TEMP} {tpath} {teacher_rows} '{ab_dir}/sealed_test.jsonl {ab_dir}/heldout_phrasing.jsonl'", gpu, 7200),
                 ("armB_sft", R.sft_cmd(env, cfgB, "armB", {"train.max_runtime_s": bud}), gpu, 40000), ev("B", f"--adapter {R.RUNS}/armB/adapter")],
        "cpu": [("llama_build", f"bash {build} {R.TEMP}", tenv, 3600)],
    })
    R.stage("compare", f"cd {env.train} && python -m nf_train.ab_eval compare --a {R.WORK}/results/A.json --b {R.WORK}/results/B.json "
            f"--out {R.WORK}/results/decision.md", env.env, timeout=600)
    n0, c0, e0, t0 = ev("0", "")
    R.stage(n0, c0, e0, timeout=t0, optional=True)
    R.stage("compare0", f"cd {env.train} && python -m nf_train.ab_eval compare --a {R.WORK}/results/A.json --b {R.WORK}/results/B.json --zero {R.WORK}/results/0.json "
            f"--out {R.WORK}/results/decision_with_baseline.md", env.env, timeout=600, optional=True)


def plan03_box(R, env) -> None:
    """Planner warm start for spec 0.3.0 on one A100: continue the winning A/B adapter on old planner data (rendered with the 52-tool catalogue) plus pointer rows.

    Env: NF_WARM_ADAPTER (adapter dir of the winning arm, required), NF_WARM_TEACHER (1 if the winner is arm B: teacher rows stay in the mix), NF_WARM_PREV (results json of the winner,
    A.json or B.json, for the no-regression comparison), NF_W_ROWS (3000), NF_W_LR (1e-4), NF_PB (2), NF_ACCUM (4). Inputs: NF_INPUT/planner03/{pointer,negatives,dev_pointer}.jsonl + exclude_hashes.txt.
    """
    warm = os.environ.get("NF_WARM_ADAPTER", "")
    if not warm or not os.path.exists(f"{warm}/adapter_config.json"):
        raise R.Fail("NF_WARM_ADAPTER missing or not an adapter dir")
    rows = int(os.environ.get("NF_W_ROWS", "3000"))
    pl = R.find("planner/nightfoll.jsonl")
    ptr = R.find("planner03/pointer.jsonl")
    sealed = R.find("ab/sealed_test.jsonl")
    if not pl or not ptr or not sealed:
        raise R.Fail("planner, planner03 or ab inputs not found under NF_INPUT")
    data_dir, p3_dir, ab_dir = os.path.dirname(pl), os.path.dirname(ptr), os.path.dirname(sealed)
    cfgd = f"{R.WORK}/cfg"
    base = "LoyalAI/Underdog-Poodle-4B"
    gpu = dict(env.env, CUDA_VISIBLE_DEVICES="0")
    sources = {k: f"{data_dir}/{k}.jsonl" for k in ("nightfoll", "toolace", "hermes", "when2call", "glaive")}
    sources["pointer"] = ptr
    sources["negatives"] = f"{p3_dir}/negatives.jsonl"
    # explicit negatives (clarify, no-tool, danger refusals) stay at 15 percent on their own, plus the share inside nightfoll, pointer and when2call
    weights = {"nightfoll": 0.27, "pointer": 0.28, "negatives": 0.15, "toolace": 0.07, "hermes": 0.04, "when2call": 0.07, "glaive": 0.04}
    teacher = os.environ.get("NF_WARM_TEACHER", "0") == "1" and R.find("teacher/teacher.jsonl")
    if teacher:
        sources["teacher"] = teacher
        weights["teacher"] = 0.15
    cfg = planner_cfg(env, R, "plan03", rows, None, data_dir, ab_dir, {
        "train.dtype": "bfloat16", "train.per_device_batch": int(os.environ.get("NF_PB", "2")), "train.grad_accum": int(os.environ.get("NF_ACCUM", "4")), "train.workers": 4,
        "train.save_steps": 25, "train.eval_steps": 100, "train.lr": float(os.environ.get("NF_W_LR", "1e-4")), "data.full_tools_prob": 0.5, "data.max_len": 5000,
        "data.exclude_hashes_file": f"{p3_dir}/exclude_hashes.txt"})
    cfg["data"]["sources"], cfg["data"]["weights"] = sources, weights
    cfg["init_adapter"] = warm
    cp = write(f"{cfgd}/plan03.yaml", yaml.safe_dump(cfg))
    # the sealed hashes must stay excluded too: concatenate both hash files
    both = f"{cfgd}/exclude_all.txt"
    R.stage("merge_exclude", f"cat {ab_dir}/exclude_hashes.txt {p3_dir}/exclude_hashes.txt | sort -u > {both}", env.env, timeout=60)
    cfg["data"]["exclude_hashes_file"] = both
    cp = write(f"{cfgd}/plan03.yaml", yaml.safe_dump(cfg))
    bud = int(max(R.left() - 1800, 1800))
    R.stage("plan03_sft", R.sft_cmd(env, cp, "plan03", {"train.max_runtime_s": bud}), gpu, timeout=bud + 600)
    os.makedirs(f"{R.WORK}/results", exist_ok=True)
    ev = lambda tag, adapter, sets, out: (f"eval_{tag}", f"cd {env.train} && python -m nf_train.ab_eval run --arm {tag} --base {base} {adapter} {sets} --dtype bfloat16 "  # noqa: E731
                                          f"--batch-size {os.environ.get('NF_EVAL_BS', '8')} --out {R.WORK}/results/{out}.json", gpu, 7200)
    pdev = f"--set pointer={p3_dir}/dev_pointer.jsonl"
    full = f"--set sealed={ab_dir}/sealed_test.jsonl --set heldout={ab_dir}/heldout_phrasing.jsonl {pdev}"
    n, c, e, t = ev("W", f"--adapter {R.RUNS}/plan03/adapter", full, "W")
    R.stage(n, c, e, timeout=t)
    n, c, e, t = ev("P", f"--adapter {warm}", pdev, "P_pointer")
    R.stage(n, c, e, timeout=t, optional=True)
    n, c, e, t = ev("N", "", pdev, "N_pointer")
    R.stage(n, c, e, timeout=t, optional=True)
    prev = os.environ.get("NF_WARM_PREV", "")
    if prev:
        mg = (f"python - <<'PY'\nimport json\na=json.load(open('{prev}'))\np=json.load(open('{R.WORK}/results/P_pointer.json'))\n"
              f"a['sets']['pointer']=p['sets']['pointer']\njson.dump(a,open('{R.WORK}/results/P.json','w'))\nPY")
        R.stage("merge_prev", mg, env.env, timeout=120, optional=True)
        R.stage("compare_warm", f"cd {env.train} && python -m nf_train.ab_eval compare --a {R.WORK}/results/P.json --b {R.WORK}/results/W.json "
                f"--out {R.WORK}/results/warm_vs_prev.md", env.env, timeout=600, optional=True)


GROUND_MIX = {"osatlas_macos": 0.30, "screen2ax_task": 0.15, "groundcua": 0.30, "uground_8k": 0.15, "guirilla_train": 0.10}


def ground(R, env) -> None:
    """Grounder SFT on the reduced mix. DDP over all GPUs when NF_GROUND_DDP=1 (needs the suffix loss to fit), else a single GPU."""
    rows = int(os.environ.get("NF_GROUND_ROWS", "6000"))
    ddp = int(os.environ.get("NF_GROUND_DDP", "1")) and env.ngpu > 1
    R.pip_install(env)
    mix = json.loads(os.environ.get("NF_GROUND_MIX", "null")) or GROUND_MIX
    found = {n: R.find(f"{n}.jsonl") for n in mix}
    found = {n: p for n, p in found.items() if p}
    if not found:
        raise R.Fail("no grounding jsonl found: attach the nfdata-* kernel outputs")
    tot = sum(mix[n] for n in found)
    srcs = " ".join(f"--src {p}:{int(rows * mix[n] / tot)}" for n, p in found.items())
    merged = f"{R.TEMP}/ground_train.jsonl"
    R.stage("prep_ground", f"cd {env.train} && python scripts/prep_ground.py --out {merged} {srcs}", env.env, timeout=1800)
    cfg = {"task": "ground", "base_model": "Hcompany/Holo-3.1-4B", "output_dir": f"{R.RUNS}/ground",
           "data": {"train": [merged], "root": "", "val_frac": 0.03, "max_val": 150, "max_pixels": int(os.environ.get("NF_GROUND_PIXELS", "1003520")), "max_len": 3072,
                    "scale_jitter": 0.3},
           "lora": {"r": 32, "alpha": 64, "dropout": 0.05},
           "train": {"lr": 1.0e-4, "epochs": 1, "per_device_batch": 1, "grad_accum": 8 if not ddp else 4, "warmup": 0.03, "scheduler": "cosine", "eval_steps": 150,
                     "save_steps": 50, "logging_steps": 5, "dtype": "float16", "attn": "sdpa", "workers": 3, "seed": 0, "resume": True, "load_best": False},
           "preflight": {"params_b": 5.2, "seq_len": 1500, "min_free_disk_gb": 5, "min_free_ram_gb": 3, "require_cuda": True, "vram_check": False}}
    cp = write(f"{R.WORK}/cfg/ground.yaml", yaml.safe_dump(cfg))
    bud = int(max(R.left() - 2400, 3600))
    gpus = ",".join(str(i) for i in range(env.ngpu if ddp else 1))
    R.stage("ground_sft", R.sft_cmd(env, cp, "ground", {"train.max_runtime_s": bud}, ddp_gpus=env.ngpu if ddp else 0), dict(env.env, CUDA_VISIBLE_DEVICES=gpus), timeout=bud + 600)
    gt = R.find("guirilla_test.jsonl")
    if gt:
        R.stage("eval_ground", f"cd {env.train} && python -m nf_train.eval_ground --base Hcompany/Holo-3.1-4B --adapter {R.RUNS}/ground/adapter --data {gt} --root {os.path.dirname(gt)} "
                f"--limit 300 --batch-size 4 --dtype float16 --out {R.WORK}/results/ground_eval.json", dict(env.env, CUDA_VISIBLE_DEVICES="0"), timeout=3600, optional=True)


def ground_box(R, env) -> None:
    """Grounder SFT on one A100 (bf16, no DDP). Env: NF_GROUND_ROWS (24000), NF_GROUND_MIX (json), NF_PB (batch, 4), NF_ACCUM (4), NF_GEVAL (eval rows, 500),
    NF_GROUND_MAXRT (SFT wall seconds cap, 0 = none), NF_GROUND_NOCKPT=1 (no activation checkpointing), NF_GROUND_V1 (adapter of an earlier run to evaluate too)."""
    rows = int(os.environ.get("NF_GROUND_ROWS", "24000"))
    mix = json.loads(os.environ.get("NF_GROUND_MIX", "null")) or {"osatlas_macos": 0.35, "screen2ax_task": 0.20, "uground_8k": 0.20, "groundcua": 0.15, "guirilla_train": 0.10}
    found = {n: R.find(f"{n}.jsonl") for n in mix}
    found = {n: p for n, p in found.items() if p and not p.startswith(R.TEMP)}
    if not found:
        raise R.Fail("no grounding jsonl found under NF_INPUT")
    tot = sum(mix[n] for n in found)
    srcs = " ".join(f"--src {p}:{int(rows * mix[n] / tot)}" for n, p in found.items())
    merged = f"{R.TEMP}/ground_train.jsonl"
    R.stage("prep_ground", f"cd {env.train} && python scripts/prep_ground.py --out {merged} {srcs}", env.env, timeout=3600)
    t = {"lr": 1.0e-4, "epochs": 1, "per_device_batch": int(os.environ.get("NF_PB", "4")), "grad_accum": int(os.environ.get("NF_ACCUM", "4")), "warmup": 0.03,
         "scheduler": "cosine", "eval_steps": 200, "save_steps": 100, "logging_steps": 5, "dtype": "bfloat16", "attn": "sdpa", "workers": 6, "seed": 0, "resume": True,
         "load_best": False, "gradient_checkpointing": not int(os.environ.get("NF_GROUND_NOCKPT", "0")), "per_device_eval_batch": 4}
    maxrt = int(os.environ.get("NF_GROUND_MAXRT", "0"))
    if maxrt:
        t["max_runtime_s"] = maxrt
    cfg = {"task": "ground", "base_model": "Hcompany/Holo-3.1-4B", "output_dir": f"{R.RUNS}/ground",
           "data": {"train": [merged], "root": "", "val_frac": 0.02, "max_val": 120, "max_pixels": 1003520, "max_len": 4096, "scale_jitter": 0.3, "skip_log": f"{R.WORK}/skipped_over_length.tsv"},
           "lora": {"r": 32, "alpha": 64, "dropout": 0.05}, "train": t,
           "preflight": {"params_b": 5.2, "seq_len": 1500, "min_free_disk_gb": 5, "min_free_ram_gb": 3, "require_cuda": True, "vram_check": False}}
    cp = write(f"{R.WORK}/cfg/ground.yaml", yaml.safe_dump(cfg))
    gpu = dict(env.env, CUDA_VISIBLE_DEVICES="0")
    bud = int(max(R.left() - 2400, 3600))
    R.stage("ground_sft", R.sft_cmd(env, cp, "ground", {"train.max_runtime_s": min(bud, maxrt) if maxrt else bud}), gpu, timeout=bud + 600)
    gt = R.find("guirilla_test.jsonl")
    lim = os.environ.get("NF_GEVAL", "500")
    ev = lambda tag, adapter, data, root, name: (f"eval_ground_{tag}_{name}", f"cd {env.train} && python -m nf_train.eval_ground --base Hcompany/Holo-3.1-4B {adapter} --data {data}{(' --root ' + root) if root else ''} "  # noqa: E731
                                                f"--limit {lim} --batch-size 8 --dtype bfloat16 --out {R.WORK}/results/ground_eval_{tag}_{name}.json", gpu, 5400)
    ind = f"{R.TEMP}/indomain_eval.jsonl"
    mk = (f"python - <<'PY'\nimport json,random,os\ntr=set(json.loads(l)['image']+json.dumps(json.loads(l).get('instruction')) for l in open('{merged}'))\nout=[]\n"
          + "".join(f"for l in open('{found[n]}'):\n    r=json.loads(l)\n    img=os.path.join('{os.path.dirname(found[n])}', r['image'])\n"
                    f"    if img+json.dumps(r.get('instruction')) not in tr: out.append(dict(r,image=img))\n" for n in ("osatlas_macos", "screen2ax_task") if n in found)
          + f"random.Random(1).shuffle(out)\nopen('{ind}','w').write(''.join(json.dumps(r)+chr(10) for r in out[:300]))\nprint(len(out))\nPY")
    R.stage("make_indomain_eval", mk, env.env, timeout=900, optional=True)
    sets = ([("guirilla_test", gt, os.path.dirname(gt))] if gt else []) + ([("indomain", ind, "")] if os.path.exists(ind) else [])
    for tag, ad in [("v2", f"--adapter {R.RUNS}/ground/adapter")] + ([("v1", f"--adapter {os.environ['NF_GROUND_V1']}")] if os.environ.get("NF_GROUND_V1") else []) + [("base", "")]:
        for name, data, root in sets:
            n, c, e, to = ev(tag, ad, data, root, name)
            R.stage(n, c, e, timeout=to, optional=True)

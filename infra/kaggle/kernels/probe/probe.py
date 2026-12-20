"""Kaggle probe kernel: what does a free T4 (sm75, no bf16) give us for NightFoll training?

Runs as a private script kernel with GPU and internet. Everything it learns goes to /kaggle/working/probe_report.json (rewritten after
every stage, so a crash or a time cut keeps the partial result) and /kaggle/working/logs/*. Models are public Hugging Face repos; there is
no credential in this file or in the kernel. Big files (weights, llama.cpp build) live in /kaggle/temp so the 20 GB output stays small.

Stages, most valuable first (each is time boxed; the global deadline is PROBE_MINUTES, default 80):
  env, install, fla and causal-conv1d kernel micro tests on sm75, fp16 vs bf16 matmul speed, llama.cpp build for sm75 (background),
  fp16 generation sanity, Poodle-4B text SFT and Holo-4B image SFT (1 GPU, then DDP on 2 GPUs), SFT without fla (torch fallback),
  planner eval speed, loyal-6gb teacher throughput.
"""

from __future__ import annotations

import glob
import json
import os
import shutil
import subprocess
import sys
import time
import traceback

T0 = time.time()
DEADLINE = T0 + float(os.environ.get("PROBE_MINUTES", "70")) * 60
WORK = "/kaggle/working"
TEMP = "/kaggle/temp" if os.path.isdir("/kaggle/temp") else "/tmp"
LOGS = f"{WORK}/logs"
REPO = f"{WORK}/repo"
CFG = f"{WORK}/cfg"
RUNS = f"{TEMP}/runs"
for d in (LOGS, CFG, RUNS, f"{TEMP}/hf"):
    os.makedirs(d, exist_ok=True)
ENV = dict(os.environ, HF_HOME=f"{TEMP}/hf", HF_HUB_ENABLE_HF_TRANSFER="0", TOKENIZERS_PARALLELISM="false", PYTHONUNBUFFERED="1",
           PYTHONPATH=f"{REPO}/ml/train")
REPORT: dict = {"started": time.strftime("%Y-%m-%d %H:%M:%S"), "stages": {}}


def save() -> None:
    REPORT["elapsed_min"] = round((time.time() - T0) / 60, 1)
    with open(f"{WORK}/probe_report.json", "w") as f:
        json.dump(REPORT, f, indent=1, default=str)


def left() -> float:
    return DEADLINE - time.time()


def sh(cmd: str, timeout: float, log: str | None = None, env: dict | None = None, cwd: str | None = None) -> tuple[int, str]:
    """Run a shell command, tee to a log file, return (rc, last 40 lines). Never raises."""
    timeout = max(5.0, min(timeout, left()))
    path = f"{LOGS}/{log}.log" if log else None
    try:
        p = subprocess.run(cmd, shell=True, capture_output=True, text=True, timeout=timeout, env=env or ENV, cwd=cwd)
        out = (p.stdout or "") + (p.stderr or "")
        rc = p.returncode
    except subprocess.TimeoutExpired as e:
        out = ((e.stdout or b"").decode() if isinstance(e.stdout, bytes) else (e.stdout or "")) + f"\n[timeout after {timeout:.0f}s]"
        rc = 124
    if path:
        with open(path, "w") as f:
            f.write(out)
    return rc, "\n".join(out.strip().splitlines()[-40:])


def stage(name: str, min_left: float = 60.0):
    def deco(fn):
        def run(*a, **k):
            if left() < min_left:
                REPORT["stages"][name] = {"skipped": "deadline"}
                save()
                return None
            t = time.time()
            try:
                res = fn(*a, **k)
                REPORT["stages"][name] = {"ok": True, "sec": round(time.time() - t, 1), **(res or {})}
            except Exception as e:  # keep going: later stages are independent
                REPORT["stages"][name] = {"ok": False, "sec": round(time.time() - t, 1), "error": repr(e), "trace": traceback.format_exc()[-1500:]}
            save()
            return REPORT["stages"][name]
        return run
    return deco


@stage("env")
def env() -> dict:
    rc, smi = sh("nvidia-smi --query-gpu=name,memory.total,compute_cap,driver_version --format=csv,noheader", 60)
    _, nvcc = sh("nvcc --version | tail -2; which nvcc", 30)
    _, cm = sh("cmake --version | head -1; gcc --version | head -1; nproc; free -g | head -2; df -h /kaggle/working /kaggle/temp /tmp | cat", 30)
    _, pyv = sh("python --version; python -c \"import torch;print(torch.__version__, torch.version.cuda, torch.cuda.is_available(), torch.cuda.device_count())\"", 120)
    _, pips = sh("pip list 2>/dev/null | grep -i -E '^(torch|transformers|peft|trl|accelerate|datasets|triton|flash|fla|causal|kernels|liger|vllm|huggingface)'", 60)
    return {"gpus": smi, "nvcc": nvcc, "host": cm, "python_torch": pyv, "preinstalled": pips}


@stage("code")
def code() -> dict:
    src = None
    for p in glob.glob("/kaggle/input/**/nf_train", recursive=True):
        src = os.path.abspath(os.path.join(p, "..", "..", ".."))
        break
    if not src:
        raise RuntimeError("code dataset not found under /kaggle/input")
    if os.path.exists(REPO):
        shutil.rmtree(REPO)
    shutil.copytree(src, REPO)
    return {"code_from": src}


@stage("install", min_left=120)
def install() -> dict:
    pkgs = ("transformers==5.25.1 peft==0.22.0 trl==1.20.0 accelerate==1.16.0 datasets==5.2.0 flash-linear-attention==0.6.2 kernels==0.19.3 "
            "pillow pyyaml psutil jsonschema huggingface_hub safetensors sentencepiece")
    rc, tail = sh(f"pip install -q {pkgs}", 900, "pip_install")
    _, ver = sh("python - <<'PY'\nimport torch, transformers, peft, trl, triton\n"
                "print('torch', torch.__version__, 'cuda', torch.version.cuda, 'avail', torch.cuda.is_available(), 'n', torch.cuda.device_count(), torch.cuda.get_device_capability(0))\n"
                "print('transformers', transformers.__version__, 'peft', peft.__version__, 'trl', trl.__version__, 'triton', triton.__version__)\n"
                "from nf_train.modeling import fast_path_report; print('fast paths', fast_path_report())\nPY", 300, "versions")
    return {"pip_rc": rc, "pip_tail": tail[-800:], "versions": ver}


MICRO = r'''
import json, time, torch
res = {"cc": torch.cuda.get_device_capability(0)}
dev = "cuda"
def bench(f, n=5):
    f(); torch.cuda.synchronize(); t = time.time()
    for _ in range(n): f()
    torch.cuda.synchronize(); return (time.time() - t) / n
# matmul speed: fp16 tensor cores vs bf16 (no hardware bf16 on sm75)
for dt in (torch.float16, torch.bfloat16, torch.float32):
    try:
        a = torch.randn(4096, 4096, device=dev, dtype=dt); b = torch.randn(4096, 4096, device=dev, dtype=dt)
        s = bench(lambda: a @ b); res[f"matmul_4096_{str(dt)[6:]}_tflops"] = round(2 * 4096**3 / s / 1e12, 2)
    except Exception as e:
        res[f"matmul_{dt}"] = repr(e)[:200]
# Gated DeltaNet kernels with grouped value heads (Holo-4B: 16 k heads, 32 v heads): fla Triton vs the torch reference
B, H, HV, K, V = 1, 16, 32, 128, 128
try:
    import fla
    from fla.ops.gated_delta_rule import chunk_gated_delta_rule
    from transformers.models.qwen3_5.modeling_qwen3_5 import torch_chunk_gated_delta_rule
    res["fla_version"] = getattr(fla, "__version__", "?")
    REF = getattr(torch_chunk_gated_delta_rule, '__wrapped__', torch_chunk_gated_delta_rule)  # the decorated one dispatches to fla itself
    def mk(T, dt=torch.float16):
        q = torch.randn(B, T, H, K, device=dev, dtype=dt); k = torch.randn(B, T, H, K, device=dev, dtype=dt); v = torch.randn(B, T, HV, V, device=dev, dtype=dt)
        g = -torch.rand(B, T, HV, device=dev, dtype=torch.float32) * 0.5; beta = torch.rand(B, T, HV, device=dev, dtype=dt)
        return q, k, v, g, beta
    q, k, v, g, beta = mk(512)
    o_fla, st = chunk_gated_delta_rule(q, k, v, g, beta, use_qk_l2norm_in_kernel=True, output_final_state=True)
    o_ref, st_ref = REF(q, k, v, g, beta, use_qk_l2norm_in_kernel=True, output_final_state=True)
    res["gva_state_shape_fla"] = list(st.shape); res["gva_state_shape_ref"] = list(st_ref.shape)
    res["fla_vs_torch_max_abs_diff_T512"] = float((o_fla.float() - o_ref.float()).abs().max()); res["fla_fp16_ok"] = True
    q, k, v, g, beta = mk(2048)
    for t_ in (q, k, v, beta): t_.requires_grad_(True)
    def fwd_bwd(fn):
        def f():
            o, _ = fn(q, k, v, g, beta, use_qk_l2norm_in_kernel=True); o.float().sum().backward()
        return f
    res["fla_fwd_bwd_T2048_s"] = round(bench(fwd_bwd(chunk_gated_delta_rule), 3), 4)
    res["torch_ref_fwd_bwd_T2048_s"] = round(bench(fwd_bwd(REF), 2), 4)
except Exception as e:
    res["fla_error"] = repr(e)[:600]
# causal-conv1d: the pip package, the hub kernel, and the torch fallback
try:
    import causal_conv1d; res["causal_conv1d_pip"] = causal_conv1d.__version__
except Exception as e:
    res["causal_conv1d_pip"] = "missing: " + repr(e)[:120]
try:
    from kernels import get_kernel
    k_ = get_kernel("kernels-community/causal-conv1d", version=1)
    x = torch.randn(1, 8192, 4096, device=dev, dtype=torch.float16); w = torch.randn(8192, 4, device=dev, dtype=torch.float16)
    k_.causal_conv1d_fn(x, w, None, activation="silu"); res["causal_conv1d_hub_kernel_ok"] = True
except Exception as e:
    res["causal_conv1d_hub_kernel_ok"] = False; res["causal_conv1d_hub_error"] = repr(e)[:400]
print(json.dumps(res))
'''

LLAMA_BUILD = r'''#!/usr/bin/env bash
# Background: patched llama.cpp for loyal-6gb, CUDA arch 75 only, plus the GGUF. All under /kaggle/temp.
set -u
trap 'echo "EXIT $?"' EXIT
T=${TEMP_DIR}; mkdir -p $T/llama; cd $T/llama
echo "[t=$(date +%s)] start"
python - <<'PY'
import os
from huggingface_hub import snapshot_download
p = snapshot_download("LoyalAI/loyal-6gb", allow_patterns=["runtime/*", "*.md", "config.json"], local_dir=os.environ["TEMP_DIR"] + "/llama/loyal-6gb")
print(p, os.listdir(p + "/runtime"))
PY
git clone --quiet https://github.com/ggml-org/llama.cpp src && cd src || exit 11
git checkout --quiet "$(cat ../loyal-6gb/runtime/llama-cpp-base-commit.txt)" || exit 12
git apply ../loyal-6gb/runtime/llama-cpp-explicit-post.patch || exit 13
echo "[t=$(date +%s)] patch applied, cmake"
# CUDA 13 + cmake 3.31: FindCUDAToolkit may not find libcuda (CUDA::cuda_driver). Point it at a stub, else fall back to GGML_CUDA_NO_VMM (drops the driver link).
STUB=$(find /usr/local/cuda* -name libcuda.so -path '*stubs*' 2>/dev/null | head -1)
echo "libcuda stub: ${STUB:-none}"
CM="-DGGML_CUDA=ON -DCMAKE_CUDA_ARCHITECTURES=75 -DLLAMA_CURL=OFF -DCMAKE_BUILD_TYPE=Release"
OK=0
if [ -n "$STUB" ]; then
  cmake -B build $CM -DCUDAToolkit_ROOT=/usr/local/cuda -DCUDA_cuda_driver_LIBRARY=$STUB -DCMAKE_LIBRARY_PATH=$(dirname $STUB) > ../cmake.log 2>&1 && OK=1 && echo CMAKE_STUB_OK
fi
if [ $OK = 0 ]; then
  rm -rf build; echo "retry with GGML_CUDA_NO_VMM"
  cmake -B build $CM -DGGML_CUDA_NO_VMM=ON > ../cmake2.log 2>&1 || exit 14
fi
cmake --build build -j4 --target llama-server > ../build.log 2>&1 || exit 15
test -x build/bin/llama-server && echo "[t=$(date +%s)] BUILD_OK" || exit 16
cd .. && python - <<'PY'
import os
from huggingface_hub import hf_hub_download, list_repo_files
fs = [f for f in list_repo_files("LoyalAI/loyal-6gb") if f.endswith(".gguf")]
print(fs)
for f in fs:
    hf_hub_download("LoyalAI/loyal-6gb", f, local_dir=os.environ["TEMP_DIR"] + "/llama/loyal-6gb")
PY
echo "[t=$(date +%s)] GGUF_OK"
'''


@stage("micro_kernels", min_left=120)
def micro() -> dict:
    with open(f"{CFG}/micro.py", "w") as f:
        f.write(MICRO)
    rc, tail = sh(f"python {CFG}/micro.py", 600, "micro")
    try:
        return {"rc": rc, **json.loads(tail.strip().splitlines()[-1])}
    except Exception:
        return {"rc": rc, "tail": tail}


@stage("llama_build_start", min_left=300)
def llama_build_start() -> dict:
    with open(f"{CFG}/build_llama.sh", "w") as f:
        f.write(LLAMA_BUILD)
    env = dict(ENV, TEMP_DIR=TEMP)
    log = open(f"{LOGS}/llama_build_driver.log", "w")
    subprocess.Popen(["bash", f"{CFG}/build_llama.sh"], stdout=log, stderr=subprocess.STDOUT, env=env, start_new_session=True)
    return {"started": True}


def write_cfg(name: str, cfg: dict) -> str:
    import yaml

    p = f"{CFG}/{name}.yaml"
    with open(p, "w") as f:
        yaml.safe_dump(cfg, f)
    return p


def sft_cfg(task: str, base: str, out: str, data: dict, steps: int, batch: int, accum: int, lora_r: int = 32, **train) -> dict:
    t = {"lr": 1e-4, "max_steps": steps, "per_device_batch": batch, "grad_accum": accum, "eval_steps": 10_000, "save_steps": 10_000, "logging_steps": 2,
         "dtype": "float16", "attn": "sdpa", "workers": 1, "load_best": False, "max_runtime_s": 900}
    t.update(train)
    return {"task": task, "base_model": base, "output_dir": out, "data": data, "lora": {"r": lora_r, "alpha": 2 * lora_r, "dropout": 0.05}, "train": t,
            "preflight": {"require_cuda": True, "vram_check": False, "min_free_disk_gb": 5, "min_free_ram_gb": 3, "params_b": 4.7}}


def run_sft(label: str, cfg: dict, gpus: str = "0", ddp: bool = False, no_fla: bool = False, timeout: float = 900) -> dict:
    p = write_cfg(label, cfg)
    env = dict(ENV, CUDA_VISIBLE_DEVICES=gpus)
    if no_fla:  # a stub package that fails to import makes transformers use its torch reference path
        stub = f"{CFG}/nofla"
        os.makedirs(f"{stub}/fla", exist_ok=True)
        with open(f"{stub}/fla/__init__.py", "w") as f:
            f.write("raise ImportError('fla hidden for the fallback benchmark')\n")
        env["PYTHONPATH"] = f"{stub}:{env['PYTHONPATH']}"
    n = len(gpus.split(","))
    launcher = f"torchrun --standalone --nproc_per_node {n} -m nf_train.sft" if ddp else "python -m nf_train.sft"
    t = time.time()
    rc, tail = sh(f"{launcher} --config {p}", timeout, label, env=env, cwd=f"{REPO}/ml/train")
    res: dict = {"rc": rc, "wall_s": round(time.time() - t, 1)}
    mp = os.path.join(cfg["output_dir"], "metrics.json")
    if os.path.exists(mp):
        m = json.load(open(mp))
        res.update({k: m.get(k) for k in ("steps", "sec_per_step_median", "sec_per_sample", "samples_per_step", "peak_vram_gb", "peak_reserved_gb", "tokens_per_s",
                                           "last_train_loss", "nan_loss", "world_size", "first_steps_s", "stop_reason")})
    else:
        res["tail"] = tail[-1200:]
        if "out of memory" in tail.lower():
            res["oom"] = True
    return res


def plan_data(full_prob: float = 0.25, distractors: tuple = (6, 22), max_len: int = 6144) -> dict:
    sys.path.insert(0, f"{REPO}/ml/train")
    from nf_train import nf_commands
    from nf_train.common import write_jsonl

    rows = [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(300, 0))]
    p = f"{TEMP}/plan.jsonl"
    write_jsonl(p, rows)
    return {"sources": {"nf": p}, "weights": {"nf": 1}, "total": 160, "max_val": 0, "full_tools_prob": full_prob, "distractors": list(distractors), "max_len": max_len}


@stage("gen_check_fp16", min_left=240)
def gen_check() -> dict:
    out = {}
    for m in ("Hcompany/Holo-3.1-4B",):
        rc, tail = sh(f"python scripts/gen_check.py --model {m} --dtype float16", 900, "gen_check", cwd=f"{REPO}/ml/train")
        out[m] = {"rc": rc, "tail": tail[-600:]}
    return out


@stage("ground_data", min_left=200)
def ground_data() -> dict:
    d = f"{TEMP}/smoke_hf"
    rc, tail = sh(f"python scripts/make_smoke_hf.py --out {d} --n-train 160 --n-val 8 --n-plan 100", 600, "ground_data", cwd=f"{REPO}/ml/train")
    return {"rc": rc, "tail": tail[-300:], "dir": d}


GROUND = {"root": f"{TEMP}/smoke_hf", "train": [f"{TEMP}/smoke_hf/ground.jsonl"], "val_frac": 0.0, "max_val": 0, "max_pixels": 1003520, "max_len": 3072,
          "scale_jitter": 0.2}


@stage("sft_plan_1gpu", min_left=300)
def sft_plan_1gpu() -> dict:
    cfg = sft_cfg("plan", "LoyalAI/Underdog-Poodle-4B", f"{RUNS}/plan1", plan_data(), 14, 1, 4)
    return run_sft("sft_plan_1gpu", cfg, "0")


@stage("sft_plan_1gpu_full_tools", min_left=300)
def sft_plan_1gpu_full() -> dict:  # worst case: every example carries the full 50-tool prompt (about 4.1k tokens)
    cfg = sft_cfg("plan", "LoyalAI/Underdog-Poodle-4B", f"{RUNS}/plan1f", plan_data(1.0), 6, 1, 4)
    return run_sft("sft_plan_1gpu_full_tools", cfg, "0")


@stage("sft_ground_1gpu", min_left=300)
def sft_ground_1gpu() -> dict:
    res = run_sft("sft_ground_1gpu", sft_cfg("ground", "Hcompany/Holo-3.1-4B", f"{RUNS}/ground1", dict(GROUND), 14, 1, 4), "0")
    if res.get("oom") or res.get("rc") not in (0, None):
        g = dict(GROUND, max_pixels=501760, max_len=2048)  # retry at half the pixels so we still learn the speed
        res["retry_half_pixels"] = run_sft("sft_ground_1gpu_half", sft_cfg("ground", "Hcompany/Holo-3.1-4B", f"{RUNS}/ground1h", g, 14, 1, 4), "0")
    return res


@stage("sft_plan_trim_1gpu", min_left=300)
def sft_plan_trim_1gpu() -> dict:  # trimmed tool lists (gold plus 6..12 distractors): the T4 recipe
    cfg = sft_cfg("plan", "LoyalAI/Underdog-Poodle-4B", f"{RUNS}/plan_t1", plan_data(0.0, (6, 12), 2400), 24, 1, 4, logging_steps=1)
    return run_sft("sft_plan_trim_1gpu", cfg, "0")


@stage("sft_plan_trim_ddp2", min_left=300)
def sft_plan_trim_ddp2() -> dict:
    cfg = sft_cfg("plan", "LoyalAI/Underdog-Poodle-4B", f"{RUNS}/plan_t2", plan_data(0.0, (6, 12), 2400), 24, 1, 2, logging_steps=1)
    return run_sft("sft_plan_trim_ddp2", cfg, "0,1", ddp=True)


@stage("sft_plan_trim_no_fla", min_left=240)
def sft_plan_trim_no_fla() -> dict:
    cfg = sft_cfg("plan", "LoyalAI/Underdog-Poodle-4B", f"{RUNS}/plan_tn", plan_data(0.0, (6, 12), 2400), 10, 1, 4, logging_steps=1)
    return run_sft("sft_plan_trim_no_fla", cfg, "0", no_fla=True)


VLLM = r'''
import json, sys, time
from vllm import LLM, SamplingParams
sys.path.insert(0, sys.argv[1])
from nf_train import nf_commands
from nf_train.data_plan import render_sft
import random
from transformers import AutoTokenizer
tok = AutoTokenizer.from_pretrained("LoyalAI/Underdog-Poodle-4B")
rows = [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(120, 1))]
prompts = [render_sft(tok, r, random.Random(i), 1.0)[0] for i, r in enumerate(rows)]  # full 50-tool catalogue, as in serving
t = time.time()
llm = LLM("LoyalAI/Underdog-Poodle-4B", dtype="float16", max_model_len=6144, gpu_memory_utilization=0.88, enable_prefix_caching=True, enforce_eager=True)
load = time.time() - t
sp = SamplingParams(temperature=0, max_tokens=160)
llm.generate(prompts[:4], sp)
t = time.time(); outs = llm.generate(prompts, sp); dt = time.time() - t
print(json.dumps({"load_s": round(load, 1), "n": len(prompts), "gen_s": round(dt, 1), "sec_per_row": round(dt / len(prompts), 3), "sample": outs[0].outputs[0].text[:200]}))
'''


@stage("vllm_probe", min_left=400)
def vllm_probe() -> dict:
    with open(f"{CFG}/vllm_probe.py", "w") as f:
        f.write(VLLM)
    rc, tail = sh("python -m venv /tmp/vllm_env && /tmp/vllm_env/bin/pip install -q vllm==0.35.0 pyyaml jsonschema pillow 2>&1 | tail -3", 900, "vllm_install")
    if rc != 0:
        return {"install_rc": rc, "tail": tail[-500:]}
    rc, tail = sh(f"/tmp/vllm_env/bin/python {CFG}/vllm_probe.py {REPO}/ml/train", 900, "vllm_run", env=dict(ENV, CUDA_VISIBLE_DEVICES="0"))
    return {"install_rc": 0, "rc": rc, "tail": tail[-900:]}


@stage("eval_plan_speed", min_left=240)
def eval_plan_speed() -> dict:
    rc, tail = sh(f"python -m nf_train.eval_plan --base LoyalAI/Underdog-Poodle-4B --data {TEMP}/plan.jsonl --split train --limit 12 --batch-size 1 --dtype float16 "
                  f"--out {RUNS}/eval_plan.json", 900, "eval_plan", cwd=f"{REPO}/ml/train")
    out: dict = {"rc": rc}
    if os.path.exists(f"{RUNS}/eval_plan.json"):
        r = json.load(open(f"{RUNS}/eval_plan.json"))
        out.update({k: r.get(k) for k in ("n", "exact", "valid", "wrong_action", "sec_per_sample")})
    else:
        out["tail"] = tail[-600:]
    return out


@stage("eval_ground_speed", min_left=240)
def eval_ground_speed() -> dict:
    rc, tail = sh(f"python -m nf_train.eval_ground --base Hcompany/Holo-3.1-4B --data {TEMP}/smoke_hf/ground.jsonl --root {TEMP}/smoke_hf --limit 16 --batch-size 4 "
                  f"--dtype float16 --out {RUNS}/eval_ground.json", 900, "eval_ground", cwd=f"{REPO}/ml/train")
    out: dict = {"rc": rc}
    if os.path.exists(f"{RUNS}/eval_ground.json"):
        r = json.load(open(f"{RUNS}/eval_ground.json"))
        out.update({k: r.get(k) for k in ("n", "accuracy", "parse_fail_rate", "sec_per_sample")})
    else:
        out["tail"] = tail[-600:]
    return out


@stage("teacher_probe", min_left=240)
def teacher_probe() -> dict:
    d = f"{TEMP}/llama"
    drv = open(f"{LOGS}/llama_build_driver.log").read() if os.path.exists(f"{LOGS}/llama_build_driver.log") else ""
    waited = 0
    while "GGUF_OK" not in drv and left() > 200 and waited < 420:
        time.sleep(20); waited += 20
        drv = open(f"{LOGS}/llama_build_driver.log").read()
        if "\nEXIT " in drv and "GGUF_OK" not in drv:  # the build script ended with an error (trap prints EXIT <rc>)
            break
    res: dict = {"waited_s": waited, "driver_tail": drv[-500:]}
    for n in ("cmake.log", "cmake2.log", "build.log"):
        if os.path.exists(f"{d}/{n}"):
            shutil.copy(f"{d}/{n}", f"{LOGS}/llama_{n}")
    server = f"{d}/src/build/bin/llama-server"
    res["build_ok"] = os.path.exists(server)
    ggufs = glob.glob(f"{d}/loyal-6gb/*.gguf")
    if not (res["build_ok"] and ggufs):
        return res
    srv = subprocess.Popen([server, "--model", ggufs[0], "--alias", "loyal", "--ctx-size", "49152", "-np", "8", "--gpu-layers", "99", "--flash-attn", "on", "--jinja",
                            "--reasoning-budget", "0", "--temp", "1.0", "--top-p", "0.95", "--top-k", "20", "--min-p", "0", "--host", "127.0.0.1", "--port", "8080"],
                           stdout=open(f"{LOGS}/llama_server.log", "w"), stderr=subprocess.STDOUT, env=dict(ENV, CUDA_VISIBLE_DEVICES="0"), start_new_session=True)
    try:
        ok = False
        for _ in range(60):
            rc, _o = sh("curl -sf http://127.0.0.1:8080/health", 10)
            if rc == 0:
                ok = True
                break
            if srv.poll() is not None:
                break
            time.sleep(5)
        res["server_up"] = ok
        if ok:
            t = time.time()
            rc, tail = sh(f"python -m nf_train.teacher_gen --target 20 --max-requests 8 --workers 8 --out {RUNS}/teacher_probe.jsonl", min(900, left() - 60), "teacher_gen",
                          cwd=f"{REPO}/ml/train")
            res.update({"gen_rc": rc, "gen_wall_s": round(time.time() - t, 1), "gen_tail": tail[-900:]})
            _, thr = sh(f"grep -E 'tokens per second|eval time' {LOGS}/llama_server.log | tail -12", 20)
            res["server_throughput_lines"] = thr
            if os.path.exists(f"{RUNS}/teacher_probe.jsonl"):
                shutil.copy(f"{RUNS}/teacher_probe.jsonl", f"{WORK}/teacher_probe.jsonl")
        else:
            res["server_log_tail"] = open(f"{LOGS}/llama_server.log").read()[-1200:]
    finally:
        srv.terminate()
    return res


def main() -> None:
    env()
    if (code() or {}).get("ok") is not True:
        save()
        return
    install()
    llama_build_start()
    sft_plan_trim_1gpu()
    sft_plan_trim_ddp2()
    sft_plan_trim_no_fla()
    eval_plan_speed()
    vllm_probe()
    teacher_probe()
    REPORT["finished"] = time.strftime("%Y-%m-%d %H:%M:%S")
    save()
    print(json.dumps(REPORT, indent=1, default=str)[:6000])


if __name__ == "__main__":
    main()

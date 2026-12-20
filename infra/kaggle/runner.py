"""Shared runner for NightFoll Kaggle GPU kernels (and any plain Linux box with CUDA GPUs).

A kernel script is three lines:

    import glob; exec(open(glob.glob("/kaggle/input/**/infra/kaggle/runner.py", recursive=True)[0]).read())
    run_job("ab")      # jobs are defined in infra/kaggle/jobs.py

The same runner works off Kaggle (rented box): set NF_WORK (outputs, default /kaggle/working or ./work), NF_REPO (a checkout of this repo) and
NF_INPUT (a directory that plays the role of /kaggle/input, with the data folders inside). Nothing here reads credentials.

Contract:
- Fail fast: any stage that exits non-zero stops the job, kills parallel siblings, writes status.json with the error and exits non-zero (no idle GPU).
- Everything lands in NF_WORK: status.json (rewritten after each stage), logs/<stage>.log, runs/<name>/ (adapters, metrics, checkpoints).
- Resumable: a stage with a done marker (NF_WORK/done/<stage>) is skipped; SFT stages use train.resume=true so a cut session continues from the newest checkpoint
  when the same NF_WORK is present again (rented box). On Kaggle a cut session keeps /kaggle/working as the kernel output.
- Time guard: NF_BUDGET_MIN (default 700 on Kaggle's 12 h limit) stops launching stages that would overrun; sft stages also get train.max_runtime_s.
"""

from __future__ import annotations

import glob
import json
import os
import shutil
import signal
import subprocess
import sys
import threading
import time
import traceback

T0 = time.time()
KAGGLE = os.path.isdir("/kaggle/working")
WORK = os.environ.get("NF_WORK", "/kaggle/working" if KAGGLE else os.path.abspath("work"))
INPUT = os.environ.get("NF_INPUT", "/kaggle/input")
TEMP = os.environ.get("NF_TEMP", "/kaggle/temp" if os.path.isdir("/kaggle/temp") else "/tmp/nf")
BUDGET_S = float(os.environ.get("NF_BUDGET_MIN", "700")) * 60
LOGS, RUNS, DONE = f"{WORK}/logs", f"{WORK}/runs", f"{WORK}/done"
for _d in (LOGS, RUNS, DONE, TEMP, f"{TEMP}/hf"):
    os.makedirs(_d, exist_ok=True)
STATUS: dict = {"started": time.strftime("%Y-%m-%d %H:%M:%S"), "stages": {}, "job": None}
CHILDREN: list[subprocess.Popen] = []
_LOCK = threading.Lock()


def left() -> float:
    return BUDGET_S - (time.time() - T0)


def save() -> None:
    STATUS["elapsed_min"] = round((time.time() - T0) / 60, 1)
    with _LOCK:
        tmp = f"{WORK}/status.json.tmp"
        with open(tmp, "w") as f:
            json.dump(STATUS, f, indent=1, default=str)
        os.replace(tmp, f"{WORK}/status.json")


def find(pattern: str) -> str | None:
    """First match of a glob below INPUT (Kaggle mounts differ between /kaggle/input/<slug> and /kaggle/input/{datasets,notebooks}/<user>/<slug>)."""
    hits = sorted(glob.glob(f"{INPUT}/**/{pattern}", recursive=True))
    return hits[0] if hits else None


def code_root() -> str:
    if os.environ.get("NF_REPO"):
        return os.environ["NF_REPO"]
    nf = find("nf_train")
    if not nf:
        raise RuntimeError(f"code dataset not found under {INPUT}")
    root = os.path.abspath(os.path.join(nf, "..", "..", ".."))
    dst = f"{WORK}/repo"
    if not os.path.exists(dst):
        shutil.copytree(root, dst)
    return dst


class Env:
    """Paths and environment shared by the stages of one job."""

    def __init__(self) -> None:
        self.repo = code_root()
        self.train = f"{self.repo}/ml/train"
        self.env = dict(os.environ, HF_HOME=f"{TEMP}/hf", HF_HUB_ENABLE_HF_TRANSFER="0", TOKENIZERS_PARALLELISM="false", PYTHONUNBUFFERED="1",
                        PYTHONPATH=f"{self.train}:{self.repo}/ml/autoresearch", TRITON_CACHE_DIR=f"{TEMP}/triton", PYTORCH_CUDA_ALLOC_CONF="expandable_segments:True")
        self.ngpu = int(subprocess.run("nvidia-smi -L | wc -l", shell=True, capture_output=True, text=True).stdout.strip() or 0)


def pip_install(env: Env, extra: str = "") -> None:
    pins = open(f"{env.repo}/infra/kaggle/pins.txt").read().split() if os.path.exists(f"{env.repo}/infra/kaggle/pins.txt") else []
    cmd = f"pip install -q {' '.join(pins)} {extra}"
    stage("pip_install", cmd, env.env, timeout=1200)


class Fail(RuntimeError):
    pass


def _kill_children() -> None:
    for p in CHILDREN:
        if p.poll() is None:
            try:
                os.killpg(p.pid, signal.SIGTERM)
            except Exception:
                pass


def stage(name: str, cmd: str, env: dict, *, timeout: float = 3600, cwd: str | None = None, optional: bool = False, force: bool = False) -> int:
    """Run one shell command as a stage. Skipped when its done marker exists. Raises Fail on error unless optional."""
    marker = f"{DONE}/{name}"
    if os.path.exists(marker) and not force:
        STATUS["stages"][name] = {"skipped": "done marker"}
        save()
        return 0
    if left() < 120:
        STATUS["stages"][name] = {"skipped": "time budget"}
        save()
        raise Fail(f"time budget exhausted before {name}")
    t = time.time()
    log = f"{LOGS}/{name}.log"
    STATUS["stages"][name] = {"running": True, "cmd": cmd[:300]}
    save()
    with open(log, "w") as lf:
        p = subprocess.Popen(cmd, shell=True, stdout=lf, stderr=subprocess.STDOUT, env=env, cwd=cwd, start_new_session=True)
        CHILDREN.append(p)
        try:
            rc = p.wait(timeout=min(timeout, max(left() - 60, 60)))
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGTERM)
            time.sleep(5)
            rc = 124
    tail = "\n".join(open(log).read().splitlines()[-25:])
    STATUS["stages"][name] = {"rc": rc, "sec": round(time.time() - t, 1), **({"tail": tail[-1500:]} if rc else {})}
    save()
    if rc == 0:
        open(marker, "w").write(time.strftime("%F %T"))
    elif not optional:
        raise Fail(f"stage {name} failed rc={rc}")
    return rc


def parallel(stages: list[tuple[str, str, dict]], timeout: float = 36000) -> None:
    """Run (name, cmd, env) stages at the same time (one per GPU). The first failure kills the others and fails the job."""
    procs = []
    todo = [s for s in stages if not os.path.exists(f"{DONE}/{s[0]}")]
    for name, cmd, env in todo:
        lf = open(f"{LOGS}/{name}.log", "w")
        p = subprocess.Popen(cmd, shell=True, stdout=lf, stderr=subprocess.STDOUT, env=env, start_new_session=True)
        CHILDREN.append(p)
        procs.append((name, p, time.time()))
        STATUS["stages"][name] = {"running": True, "cmd": cmd[:300]}
    save()
    deadline = time.time() + min(timeout, max(left() - 60, 60))
    failed = None
    while procs and not failed:
        time.sleep(10)
        for item in list(procs):
            name, p, t = item
            rc = p.poll()
            if rc is None:
                continue
            procs.remove(item)
            tail = "\n".join(open(f"{LOGS}/{name}.log").read().splitlines()[-25:])
            STATUS["stages"][name] = {"rc": rc, "sec": round(time.time() - t, 1), **({"tail": tail[-1500:]} if rc else {})}
            if rc == 0:
                open(f"{DONE}/{name}", "w").write(time.strftime("%F %T"))
            else:
                failed = name
        save()
        if time.time() > deadline:
            failed = failed or "timeout"
    if failed:
        _kill_children()
        raise Fail(f"parallel stage {failed} failed or timed out")


def no_fla(env: dict, cfg_dir: str) -> dict:
    """Environment in which `import fla` fails, so transformers uses its PyTorch Gated DeltaNet path (measured as fast as fla for SFT on a T4)."""
    stub = f"{cfg_dir}/nofla"
    os.makedirs(f"{stub}/fla", exist_ok=True)
    with open(f"{stub}/fla/__init__.py", "w") as f:
        f.write("raise ImportError('fla hidden: torch fallback')\n")
    return dict(env, PYTHONPATH=f"{stub}:{env.get('PYTHONPATH', '')}")


def sft_cmd(env: Env, config: str, run: str, overrides: dict | None = None, ddp_gpus: int = 0) -> str:
    """Command for nf_train.sft with output under NF_WORK/runs/<run> and resume on."""
    ov = {"output_dir": f"{RUNS}/{run}", "train.resume": "true", "train.max_runtime_s": int(max(left() - 900, 600))}
    ov.update(overrides or {})
    args = " ".join(f"{k}={v}" for k, v in ov.items())
    launcher = f"torchrun --standalone --nproc_per_node {ddp_gpus} -m nf_train.sft" if ddp_gpus > 1 else "python -m nf_train.sft"
    return f"cd {env.train} && {launcher} --config {config} {args}"


def finish(ok: bool, err: str = "") -> None:
    STATUS["finished"] = time.strftime("%Y-%m-%d %H:%M:%S")
    STATUS["ok"] = ok
    if err:
        STATUS["error"] = err
    save()
    print(json.dumps(STATUS, indent=1, default=str)[:4000])


def run_job(name: str) -> None:
    STATUS["job"] = name
    ok, err = True, ""
    try:
        env = Env()
        sys.path.insert(0, f"{env.repo}/infra/kaggle")
        import importlib

        jobs = importlib.import_module("jobs")
        getattr(jobs, name)(sys.modules[__name__], env)
    except Fail as e:
        ok, err = False, str(e)
    except Exception:
        ok, err = False, traceback.format_exc()[-2000:]
    _kill_children()
    finish(ok, err)
    if not ok:
        sys.exit(1)

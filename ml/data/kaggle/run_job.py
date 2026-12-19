#!/usr/bin/env python3
"""Run one data job inside a Kaggle CPU kernel: fetch from Hugging Face, convert, pack, write /kaggle/working/<job>/.

  python3 run_job.py <job>            (jobs are listed in JOBS below; the kernel stub only calls this file)
  NF_HOST=vast python3 run_job.py <job>   on the Vast.ai box (see ml/data/vast/run_job.sh): work in /workspace/data/work,
                                      output /workspace/data/<job>, 12 workers, every step resumable
Pipeline: pip install deps -> copy ml/data from the attached dataset varadarajborkar/nightfoll-data-code ->
fetch.py --host kaggle -> converters (they drop eval-leaking images using eval_hashes.jsonl) -> convert/pack.py
(long side 1536, JPEG q85, sharded to fit the 20 GB kernel output). No credentials are used or needed.
"""
from __future__ import annotations

import glob
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

SRC = Path(__file__).resolve().parents[1]          # .../ml/data inside the attached dataset
HOST = os.environ.get("NF_HOST") or ("kaggle" if Path("/kaggle").exists() else "vast")
VAST = HOST == "vast"
WORK = Path("/workspace/data/run_code" if VAST else "/tmp/nf")          # writable copy of the code
ROOT = Path("/workspace/data/work" if VAST else "/tmp/nfdata")       # raw + extracted + processed (scratch)
OUT_ROOT = Path("/workspace/data" if VAST else "/kaggle/working")   # kept output (Kaggle: about 20 GB cap)
PROCS = os.environ.get("NF_PROCS", "4")             # converter and packer processes
HAS_PROCS = {"groundcua.py"}                         # converters that accept --procs
WORKERS = os.environ.get("NF_WORKERS", "12" if VAST else "")

G = "grounding"
T = "trajectories"
JOBS: dict[str, dict] = {
    "groundcua": {"fetch": ["groundcua"], "convert": [["groundcua.py"]], "pack": [(f"{G}/groundcua.jsonl", "groundcua", "0/1")]},
    "guiset": {"fetch": ["osatlas_macos", "screen2ax_task"], "convert": [["osatlas.py"], ["screen2ax.py"]],
               "pack": [(f"{G}/osatlas_macos.jsonl", "osatlas_macos", "0/1"), (f"{G}/screen2ax_task.jsonl", "screen2ax_task", "0/1")]},
    "guirilla": {"fetch": ["guirilla_task", "guirilla_test", "uground_8k"],
                 "convert": [["guirilla.py", "--split", "train"], ["guirilla.py", "--split", "test"], ["uground8k.py"]],
                 "pack": [(f"{G}/guirilla_train.jsonl", "guirilla_train", "0/1"), (f"{G}/guirilla_test.jsonl", "guirilla_test", "0/1"),
                          (f"{G}/uground_8k.jsonl", "uground_8k", "0/1")]},
    "guirilla_train": {"fetch": ["guirilla_task"], "convert": [["guirilla.py", "--split", "train"]],
                       "pack": [(f"{G}/guirilla_train.jsonl", "guirilla_train", "0/1")]},
    "videocua": {"fetch": ["videocua"], "convert": [["videocua.py"]], "pack": [(f"{T}/videocua.jsonl", "videocua", "0/1")]},
    "navideocua": {"fetch": ["videocua"], "convert": [["newaction/videocua_na.py"]],
                   "pack": [("newaction/videocua_na.jsonl", "videocua_na", "0/1")]},
    "nightwatch": {"fetch": ["nightwatch_desktop"], "convert": [["nightwatch.py"]], "pack": [("state/nightwatch_desktop.jsonl", "nightwatch_desktop", "0/1")]},
}
for i in range(4):  # AgentNet: each shard downloads the dataset again (about 20 min) and keeps a quarter of the rows
    JOBS[f"agentnet{i}"] = {"fetch": ["agentnet_meta", "agentnet_images"], "convert": [["agentnet.py", "--shard", f"{i}/4"]],
                            "pack": [(f"{T}/agentnet.jsonl", "agentnet", f"{i}/4")], "env": {"NF_ENTRY_SHARD": f"{i}/4"}}


def sh(cmd: list[str], log: Path) -> int:
    print("+", " ".join(cmd), flush=True)
    with open(log, "a") as lf:
        r = subprocess.run(cmd, stdout=lf, stderr=subprocess.STDOUT)
    print(f"  rc={r.returncode}", flush=True)
    return r.returncode


def main() -> None:
    job = sys.argv[1]
    cfg = JOBS[job]
    os.environ.update(cfg.get("env", {}))
    out = OUT_ROOT / job
    out.mkdir(parents=True, exist_ok=True)
    log = out / "job.log"
    t0 = time.time()
    status = {"job": job, "steps": []}

    def step(name: str, rc: int) -> None:
        status["steps"].append({"step": name, "rc": rc, "sec": round(time.time() - t0)})
        (out / "status.json").write_text(json.dumps(status, indent=1))
        if rc != 0:
            print(f"step {name} failed, see {log}", flush=True)
            shutil.copy(log, out / "job.failed.log") if log.exists() else None
            sys.exit(1)

    print(subprocess.run(f"df -h {ROOT.parent} {OUT_ROOT} | cat; nproc; free -m | head -2", shell=True, capture_output=True, text=True).stdout, flush=True)
    step("pip", sh([sys.executable, "-m", "pip", "install", "-q", "huggingface_hub", "hf_xet", "httpx", "pyyaml", "pillow", "imagehash",
                    "pyarrow", "numpy", "opencv-python-headless"], log))
    shutil.rmtree(WORK, ignore_errors=True)
    shutil.copytree(SRC, WORK / "ml/data", ignore=shutil.ignore_patterns("__pycache__"))
    ROOT.mkdir(parents=True, exist_ok=True)
    eh = next(iter(glob.glob(str(SRC.parents[1] / "eval_hashes.jsonl")) + glob.glob("/kaggle/input/**/eval_hashes.jsonl", recursive=True)), None)
    if VAST and not eh and Path("/workspace/data/eval_hashes.jsonl").exists():
        eh = "/workspace/data/eval_hashes.jsonl"
    if eh:
        shutil.copy(eh, ROOT / "eval_hashes.jsonl")
    py = sys.executable
    step("fetch", sh([py, str(WORK / "ml/data/fetch.py"), "--host", HOST, "--root", str(ROOT), "--no-sha", "--only", ",".join(cfg["fetch"]),
                    *(["--workers", WORKERS] if WORKERS else [])], log))
    step("df_after_fetch", sh(["df", "-h", str(ROOT)], log))
    for c in cfg["convert"]:
        step("convert " + " ".join(c), sh([py, "-I", str(WORK / "ml/data/convert" / c[0]), "--root", str(ROOT), *(["--procs", PROCS] if c[0] in HAS_PROCS else []), *c[1:]], log))
    for rows, name, shard in cfg["pack"]:
        tag = name if shard == "0/1" else f"{name}_shard{shard.replace('/', 'of')}"
        step("pack " + tag, sh([py, "-I", str(WORK / "ml/data/convert/pack.py"), "--root", str(ROOT), "--rows", str(ROOT / "processed" / rows),
                                "--name", name, "--out", str(out), "--shard", shard, "--procs", PROCS], log))
    for p in (ROOT / "processed").rglob("*.card.json"):
        shutil.copy(p, out / p.name)
    status["done_sec"] = round(time.time() - t0)
    (out / "status.json").write_text(json.dumps(status, indent=1))
    print("done", json.dumps(status), flush=True)


if __name__ == "__main__":
    main()

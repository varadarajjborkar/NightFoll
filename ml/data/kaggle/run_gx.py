#!/usr/bin/env python3
"""Run one grounding-v2 data job in a Kaggle CPU kernel: converters in ml/data/convert/groundx/.

  python3 run_gx.py <job>      the kernel stub only calls this file; jobs are listed in JOBS below.

Each job downloads parquet shards (ungated, no credentials), converts, filters, leak-checks against eval_hashes.jsonl of the code
dataset (ScreenSpot-v2, ScreenSpot-Pro, UI-Vision, OSWorld-G, AgentNetBench, GUIrilla test, the 520-row dev slice and the 300-row
in-domain eval) and writes /kaggle/working/<job>/{gx_<name>.jsonl, gx_<name>.card.json, images/<ab>/<hash>.jpg, status.json, job.log}.
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

SRC = Path(__file__).resolve().parents[1]
OUT_ROOT = Path("/kaggle/working")
ROOT = Path("/tmp/nfgx")
WORK = Path("/tmp/nf_gx")
JOBS: dict[str, list[str]] = {
    "gxgroundcua": ["{PY} -I {GX}/gx_groundcua_inst.py --root {ROOT} --out {OUT} --job gxgroundcua --scratch {ROOT}/dl --target-rows 15000 --per-image 3"],
    "gxintentloc": ["{PY} -I {GX}/gx_intentloc.py --root {ROOT} --out {OUT} --job gxintentloc --scratch {ROOT}/dl --target-rows 15000"],
    "gxmolmopoint": ["{PY} -I {GX}/gx_molmopoint.py --root {ROOT} --out {OUT} --job gxmolmopoint --scratch {ROOT}/dl --target-rows 15000 --per-image 4"],
    "gxshowui": ["{PY} -I {GX}/gx_showui_desktop.py --root {ROOT} --out {OUT} --job gxshowui --scratch {ROOT}/dl"],
    "gxosatlaswin": ["{PY} -I {GX}/gx_osatlas_desktop.py --root {ROOT} --out {OUT} --job gxosatlaswin --platform windows --scratch {ROOT}/dl --target-rows 15000 --per-image 4"],
    "gxosatlaslinux": ["{PY} -I {GX}/gx_osatlas_desktop.py --root {ROOT} --out {OUT} --job gxosatlaslinux --platform linux --scratch {ROOT}/dl --target-rows 8000 --per-image 8"],
    # AgentNet click steps with their low-level description; reads the packed shards attached as kernel sources, images stay there
    "gxagentnet": ["{PY} -I {GX}/gx_agentnet_click.py --root {ROOT} --out {OUT} --job gxagentnet --shards {AGENTNET} --per-traj 3 --cap macos=15000,windows=3000"],
}
EXTRA_PIP = ["pyarrow", "pillow", "numpy", "huggingface_hub", "hf_xet", "imagehash"]


def main() -> None:
    job = sys.argv[1]
    out = OUT_ROOT / job
    out.mkdir(parents=True, exist_ok=True)
    log = out / "job.log"
    status = {"job": job, "steps": []}
    t0 = time.time()

    def run(cmd: str) -> None:
        print("+", cmd, flush=True)
        with open(log, "a") as lf:
            r = subprocess.run(cmd, shell=True, stdout=lf, stderr=subprocess.STDOUT)
        status["steps"].append({"cmd": cmd[:200], "rc": r.returncode, "sec": round(time.time() - t0)})
        (out / "status.json").write_text(json.dumps(status, indent=1))
        if r.returncode:
            shutil.copy(log, out / "job.failed.log")
            sys.exit(1)

    run(f"{sys.executable} -m pip install -q {' '.join(EXTRA_PIP)}")
    shutil.rmtree(WORK, ignore_errors=True)
    shutil.copytree(SRC, WORK / "ml/data", ignore=shutil.ignore_patterns("__pycache__"))
    ROOT.mkdir(parents=True, exist_ok=True)
    eh = SRC.parents[1] / "eval_hashes.jsonl"
    if not eh.exists():
        import glob
        eh = Path(next(iter(glob.glob("/kaggle/input/**/eval_hashes.jsonl", recursive=True)), ""))
    shutil.copy(eh, ROOT / "eval_hashes.jsonl")
    import glob
    shards = sorted(set(glob.glob("/kaggle/input/*/agentnet[0-3]/agentnet.jsonl") + glob.glob("/kaggle/input/*/*/agentnet[0-3]/agentnet.jsonl")
                        + glob.glob("/kaggle/input/*/*/*/agentnet[0-3]/agentnet.jsonl")))
    sub = {"AGENTNET": " ".join(shards), "PY": sys.executable, "GX": str(WORK / "ml/data/convert/groundx"), "OUT": str(out), "ROOT": str(ROOT)}
    for c in JOBS[job]:
        run(c.format(**sub))
    shutil.rmtree(ROOT / "dl", ignore_errors=True)
    status["done_sec"] = round(time.time() - t0)
    (out / "status.json").write_text(json.dumps(status, indent=1))
    print("done", json.dumps(status), flush=True)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Run one new-action data job in a Kaggle CPU kernel (or on the Vast box with NF_HOST=vast): see ml/data/convert/newaction/.

  python3 run_na.py <job>      the kernel stub only calls this file; jobs are listed in JOBS below.

A job is a list of command lines run in order. Placeholders: {PY} interpreter, {NA} converter folder, {OUT} output folder
(/kaggle/working/<job>, or /workspace/data/<job> on Vast), {ROOT} scratch, {META} meta_data_merged.jsonl of the code dataset,
{SPEC} spec folder, {AGENTNET} packed agentnet.jsonl files found in the attached nfdata-agentnet0..3 kernel outputs.
No credentials are used. Output: rows jsonl, <name>.card.json, status.json, job.log (small; images stay in the source kernels
unless the job has its own pack step).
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
VAST = os.environ.get("NF_HOST") == "vast" or not Path("/kaggle").exists()
OUT_ROOT = Path("/workspace/data" if VAST else "/kaggle/working")
ROOT = Path("/workspace/data/work_na" if VAST else "/tmp/nfna")
WORK = Path("/workspace/data/run_code_na" if VAST else "/tmp/nf_na")

PACK = "{PY} -I {CONV}/pack.py --root {ROOT} --rows {ROOT}/processed/newaction/{name}.jsonl --name {name} --out {OUT} --procs 4"
LEAK = "{PY} -I {NA}/na_leak.py --root {ROOT} --rows {OUT}/{name}.jsonl --image-root {OUT}"
JOBS: dict[str, list[str]] = {
    # AgentNet rows are cut from the packed shards (images stay there); the leak pass hashes only the screenshots the rows use
    "naagentnet": ["{PY} -I {NA}/agentnet_na.py --shards {AGENTNET} --meta {META} --out {OUT}",
                   "{PY} -I {NA}/na_leak.py --root {ROOT} --rows {OUT}/agentnet_na.jsonl " + "{IMGJOBS}"],
    # DragOn (capped, balanced over four domains) and GUI-Drag, both Apache-2.0 and ungated
    "nadrag": ["{PY} -I {NA}/dragon.py --root {ROOT} --images 5000 --per-image 4",
               PACK.replace("{name}", "dragon_na"), LEAK.replace("{name}", "dragon_na")],
    # GUI-Drag is its own kernel: its first run died on one cut connection in the 8.9 GB zip after 70 minutes and took DragOn down with it
    "naguidrag": ["{PY} -I {NA}/guidrag.py --root {ROOT} --max-images 12000",
                  PACK.replace("{name}", "guidrag_na"), LEAK.replace("{name}", "guidrag_na")],
    # web human data: MolmoWeb (ODC-BY) scroll at a point and drags, WebChain (CC BY 4.0) hovers and drags; both read parquet shards by range request
    "namolmo": ["{PY} -I {NA}/molmoweb_na.py --root {ROOT} --plan allenai/MolmoWeb-HumanSkills:0-3,allenai/MolmoWeb-HumanTrajs:0-1 --max-rows 14000",
                PACK.replace("{name}", "molmoweb_na"), LEAK.replace("{name}", "molmoweb_na")],
    # leak pass for the VideoCUA new-action rows (the run_job.py path has none): reads the attached nfdata-navideocua output, writes the filtered rows
    "naleakvideocua": ["cp {VCUA}/videocua_na.jsonl {OUT}/videocua_na.jsonl",
                       "{PY} -I {NA}/na_leak.py --root {ROOT} --rows {OUT}/videocua_na.jsonl --image-job navideocua={VCUA} --procs 4"],
    # GUIAct web-multi (Apache-2.0 Hub): hover and select_text; downloads the 5.6 GB train images parquet once
    "naguiact": ["{PY} -I {NA}/guiact_na.py --root {ROOT} --max-select-images 6000",
                 PACK.replace("{name}", "guiact_na"), LEAK.replace("{name}", "guiact_na")],
    # ScreenDrag test split (licence unstated, experimental): ui_drag with a recorded path; 505 episodes, about 200 MB of first frames
    "nascreendrag": ["{PY} -I {NA}/screendrag_na.py --root {ROOT}",
                     PACK.replace("{name}", "screendrag_na"), LEAK.replace("{name}", "screendrag_na")],
    # GUI-Odyssey small mobile mix (CC BY 4.0): all long presses (hold imputed) and 1,500 swipes with their recorded path, platform android
    "naodyssey": ["{PY} -I {NA}/odyssey_na.py --root {ROOT} --max-scroll 1500",
                  PACK.replace("{name}", "odyssey_na"), LEAK.replace("{name}", "odyssey_na")],
    "nawebchain": ["{PY} -I {NA}/webchain_na.py --root {ROOT} --parts 0-11",
                   PACK.replace("{name}", "webchain_na"), LEAK.replace("{name}", "webchain_na")],
}
EXTRA_PIP = ["pyarrow", "pillow", "numpy", "huggingface_hub", "hf_xet", "httpx", "opencv-python-headless", "imagehash"]


def main() -> None:
    job = sys.argv[1]
    out = OUT_ROOT / job
    out.mkdir(parents=True, exist_ok=True)
    log = out / "job.log"
    status = {"job": job, "steps": []}
    t0 = time.time()

    def run(cmd: str) -> int:
        print("+", cmd, flush=True)
        with open(log, "a") as lf:
            r = subprocess.run(cmd, shell=True, stdout=lf, stderr=subprocess.STDOUT)
        print(f"  rc={r.returncode}", flush=True)
        status["steps"].append({"cmd": cmd[:200], "rc": r.returncode, "sec": round(time.time() - t0)})
        (out / "status.json").write_text(json.dumps(status, indent=1))
        if r.returncode:
            shutil.copy(log, out / "job.failed.log")
            sys.exit(1)
        return r.returncode

    run(f"{sys.executable} -m pip install -q {' '.join(EXTRA_PIP)}")
    shutil.rmtree(WORK, ignore_errors=True)
    shutil.copytree(SRC, WORK / "ml/data", ignore=shutil.ignore_patterns("__pycache__"))
    ROOT.mkdir(parents=True, exist_ok=True)
    shards = sorted(set(glob.glob("/kaggle/input/*/agentnet[0-3]/agentnet.jsonl") + glob.glob("/kaggle/input/*/*/agentnet[0-3]/agentnet.jsonl")
                        + glob.glob("/kaggle/input/*/*/*/agentnet[0-3]/agentnet.jsonl")))
    meta = next(iter(glob.glob(str(SRC.parents[1] / "meta_data_merged.jsonl")) + glob.glob("/kaggle/input/**/meta_data_merged.jsonl", recursive=True)), "")
    eh = next(iter(glob.glob(str(SRC.parents[1] / "eval_hashes.jsonl")) + glob.glob("/kaggle/input/**/eval_hashes.jsonl", recursive=True)), "")
    if eh:
        shutil.copy(eh, ROOT / "eval_hashes.jsonl")
    sub = {"PY": f"{sys.executable}", "NA": str(WORK / "ml/data/convert/newaction"), "OUT": str(out), "ROOT": str(ROOT),
           "CONV": str(WORK / "ml/data/convert"), "META": meta,
           "IMGJOBS": " ".join(f"--image-job {Path(p).parent.name}={Path(p).parent}" for p in shards), "SPEC": str(WORK / "ml/data/spec"),
           "VCUA": str(Path(next(iter(glob.glob("/kaggle/input/**/navideocua/videocua_na.jsonl", recursive=True)), "/x/y")).parent), "AGENTNET": " ".join(shards)}
    print(subprocess.run("df -h /tmp /kaggle/working | cat; nproc; free -m | head -2", shell=True, capture_output=True, text=True).stdout, flush=True)
    for c in JOBS[job]:
        run(c.format(**sub))
    for p in ROOT.rglob("*.card.json"):
        shutil.copy(p, out / p.name)
    status["done_sec"] = round(time.time() - t0)
    (out / "status.json").write_text(json.dumps(status, indent=1))
    print("done", json.dumps(status), flush=True)


if __name__ == "__main__":
    main()

"""Planner steps on the box with the training supervisor: the GPU drill and the supervised continuation from the W adapter.

    python scripts/planner_followup.py drill    [--work /workspace/train/work_drill]
    python scripts/planner_followup.py continue [--work /workspace/train/work_plan04]

Both start from the config the W run used (work_plan03/cfg/plan03.yaml, 52-tool code tree) and change only what is listed here.

drill: 20 steps from the W adapter on 200 rows with `supervisor.drill_nan_at_step=6`, snapshots every 2 steps, logging every step. Pass = the run exits 0 and
supervisor_log.jsonl holds exactly one rollback. Writes drill_result.json; exit code 0 only on a pass.

continue: one supervised epoch from the W adapter: peak lr 1e-4, ask-first share raised (negatives 0.25 and when2call 0.15 of the mix, the rest scaled down),
supervisor on (eval every 30 steps, also at step 0, dev_n 150, dev rows from the NightFoll sources only, wrong_action_weight 1.0, patience 3). The dev rows are validation rows of the training
sources; the sealed suite is excluded by the config's hash files, so it is never a dev row. If the best evaluation is step 0, W stays (result.json says so); otherwise the best adapter
is scored on sealed, held-out and pointer rows with `ab_eval run` (URL-normalised scoring, raw outputs saved).
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys

import yaml

TRAIN = "/workspace/train/code30/ml/train"
W_ADAPTER = "/workspace/train/work_plan03/runs/plan03/adapter"
PLAN03_CFG = "/workspace/train/work_plan03/cfg/plan03.yaml"
AB = "/workspace/train/input/ab"
POINTER_DEV = "/workspace/train/input/planner03/dev_pointer.jsonl"
BASE = "LoyalAI/Underdog-Poodle-4B"
ASK_FIRST_WEIGHTS = {"nightfoll": 0.23, "pointer": 0.22, "negatives": 0.25, "when2call": 0.15, "toolace": 0.06, "hermes": 0.05, "glaive": 0.04}


def run(cmd: list[str], log: str, env: dict | None = None) -> int:
    print("+", " ".join(cmd), flush=True)
    with open(log, "w") as f:
        return subprocess.call(cmd, stdout=f, stderr=subprocess.STDOUT, env=env, cwd=TRAIN)


def base_cfg(work: str, name: str) -> dict:
    cfg = yaml.safe_load(open(PLAN03_CFG))
    cfg["output_dir"] = f"{work}/runs/{name}"
    cfg["init_adapter"] = W_ADAPTER
    return cfg


def env_for() -> dict:
    return dict(os.environ, PYTHONPATH=TRAIN, USE_HUB_KERNELS="NO", HF_HUB_OFFLINE="0", PYTHONUNBUFFERED="1", CUDA_VISIBLE_DEVICES="0", TOKENIZERS_PARALLELISM="false")


def drill(work: str) -> int:
    os.makedirs(f"{work}/cfg", exist_ok=True)
    os.makedirs(f"{work}/logs", exist_ok=True)
    cfg = base_cfg(work, "drill")
    cfg["data"]["total"] = 200
    cfg["data"]["max_val"] = 40
    cfg["train"].update({"max_steps": 20, "logging_steps": 1, "eval_steps": 1000, "save_steps": 1000, "resume": False})
    cfg["supervisor"] = {"enabled": True, "snapshot_every": 2, "drill_nan_at_step": 6}
    cp = f"{work}/cfg/drill.yaml"
    yaml.safe_dump(cfg, open(cp, "w"))
    rc = run(["python", "-m", "nf_train.sft", "--config", cp], f"{work}/logs/drill.log", env_for())
    log = f"{cfg['output_dir']}/supervisor_log.jsonl"
    events = [json.loads(line) for line in open(log)] if os.path.exists(log) else []
    rollbacks = [e for e in events if e.get("event") == "rollback" or e.get("action") == "rollback" or e.get("kind") == "rollback"]
    ok = rc == 0 and len(rollbacks) == 1
    res = {"rc": rc, "rollbacks": len(rollbacks), "events": [e.get("event") or e.get("action") for e in events][:40], "pass": ok}
    json.dump(res, open(f"{work}/drill_result.json", "w"), indent=1)
    print(json.dumps(res))
    return 0 if ok else 1


def cont(work: str) -> int:
    os.makedirs(f"{work}/cfg", exist_ok=True)
    os.makedirs(f"{work}/logs", exist_ok=True)
    os.makedirs(f"{work}/results", exist_ok=True)
    cfg = base_cfg(work, "plan04")
    cfg["data"]["weights"] = {k: v for k, v in ASK_FIRST_WEIGHTS.items() if k in cfg["data"]["sources"]}
    cfg["train"].update({"lr": 1.0e-4, "epochs": 1, "resume": True, "save_steps": 30, "eval_steps": 1000})
    cfg["supervisor"] = {"enabled": True, "eval_every": 30, "eval_at_start": True, "dev_n": 150, "dev_sources": ["nightfoll"], "wrong_action_weight": 1.0, "patience": 3, "min_delta": 0.01}
    cp = f"{work}/cfg/plan04.yaml"
    yaml.safe_dump(cfg, open(cp, "w"))
    rc = run(["python", "-m", "nf_train.sft", "--config", cp], f"{work}/logs/plan04_sft.log", env_for())
    out = cfg["output_dir"]
    rep = json.load(open(f"{out}/supervisor_report.json")) if os.path.exists(f"{out}/supervisor_report.json") else {}
    res = {"sft_rc": rc, "best_step": rep.get("best_step"), "best_metric": rep.get("best_metric"), "stop_reason": rep.get("stop_reason"), "weights": cfg["data"]["weights"]}
    res["w_stays"] = rc != 0 or rep.get("best_step") in (0, None)
    if not res["w_stays"]:
        sets = ["--set", f"sealed={AB}/sealed_test.jsonl", "--set", f"heldout={AB}/heldout_phrasing.jsonl", "--set", f"pointer={POINTER_DEV}"]
        res["eval_rc"] = run(["python", "-m", "nf_train.ab_eval", "run", "--arm", "W2", "--base", BASE, "--adapter", f"{out}/adapter", *sets, "--dtype", "bfloat16",
                              "--batch-size", "8", "--out", f"{work}/results/W2.json"], f"{work}/logs/eval_W2.log", env_for())
    json.dump(res, open(f"{work}/result.json", "w"), indent=1)
    print(json.dumps(res))
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["drill", "continue"])
    ap.add_argument("--work", default=None)
    a = ap.parse_args(argv)
    if a.cmd == "drill":
        return drill(a.work or "/workspace/train/work_drill")
    return cont(a.work or "/workspace/train/work_plan04")


if __name__ == "__main__":
    sys.exit(main())

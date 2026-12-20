"""Autoresearch driver (after karpathy/autoresearch): fixed time budget, sealed metric, results.tsv, keep or revert.

The driving agent edits ONLY `experiment_<task>.yaml` (a small override file, see program.md), then calls

    python run.py run --task ground -m "lr 2e-4, r 32"

which runs one experiment: LoRA SFT for exactly --budget-s seconds, the sealed frozen metric, one results.tsv row,
and keep or revert. A run is kept only if its metric beats the best kept run by more than --min-delta. A discarded
run restores `experiment_<task>.yaml` from the best kept version (the analogue of `git reset` in the original).

Other commands:  seal (human or coordinator, once), verify, status, auto (unattended list of candidate overrides).
Everything the agent must not touch (this file, frozen_eval.py, nf_train, the base configs, the frozen set) is hashed
in <frozen dir>/SEALED.json; `run` refuses to start if any hash differs.
"""

from __future__ import annotations

import argparse
import copy
import datetime as dt
import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import time
from pathlib import Path

import yaml

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
TRAIN = REPO / "ml" / "train"
SEAL_NAME = "SEALED.json"   # lives inside the frozen dir, excluded from its own digest
DEFAULT_WORK = Path(os.environ.get("NF_AUTORESEARCH_WORK", "~/nightfoll-data/runs/autoresearch")).expanduser()
DEFAULT_FROZEN = Path(os.environ.get("NF_FROZEN_DIR", HERE / "frozen"))
DEFAULT_BUDGET_S = 900
COLUMNS = ["run_id", "time_utc", "task", "metric", "ci_lo", "ci_hi", "n", "peak_vram_gb", "train_s", "steps", "status", "config_hash", "description"]

# Dotted keys the agent may set. Dict-valued entries (mixes) are replaced as a whole. Everything else is refused.
ALLOWED = {
    "ground": {
        "lora.r", "lora.alpha", "lora.dropout", "lora.train_merger",
        "train.lr", "train.weight_decay", "train.max_grad_norm", "train.per_device_batch", "train.grad_accum",
        "train.warmup_frac", "train.final_lr_frac", "train.ckpt_every_n_layers", "train.seed",
        "data.scale_jitter", "data.point_jitter", "data.platform_weights", "data.max_samples",
    },
    "plan": {
        "lora.r", "lora.alpha", "lora.dropout",
        "train.lr", "train.weight_decay", "train.max_grad_norm", "train.per_device_batch", "train.grad_accum",
        "train.warmup_frac", "train.final_lr_frac", "train.seed",
        "data.weights", "data.total", "data.full_tools_prob",
    },
}
DICT_LEAVES = {"data.platform_weights", "data.weights"}


class Refused(RuntimeError):
    pass


# ---------------------------------------------------------------- hashing and sealing
def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def code_files() -> list[Path]:
    fs = [HERE / "run.py", HERE / "frozen_eval.py", HERE / "build_frozen_set.py", REPO / "spec" / "versions" / "tools.0.3.2.json"]
    fs += sorted((HERE / "base").glob("*.yaml"))
    fs += sorted((TRAIN / "nf_train").glob("*.py"))
    return [f for f in fs if f.exists()]


def frozen_digest(frozen: Path) -> dict:
    """One digest over every file under the frozen dir (relative path and content), plus file count."""
    h = hashlib.sha256()
    n = 0
    for p in sorted(frozen.rglob("*")):
        if p.is_file() and p.name != SEAL_NAME:
            h.update(str(p.relative_to(frozen)).encode() + b"\0" + sha256_file(p).encode() + b"\n")
            n += 1
    return {"files": n, "digest": h.hexdigest()}


def make_seal(frozen: Path) -> dict:
    if not (frozen / "ground_val.jsonl").exists() and not (frozen / "plan_val.jsonl").exists():
        raise Refused(f"no frozen set in {frozen}: run build_frozen_set.py first")
    return {
        "sealed_utc": dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds"),
        "code": {str(f.relative_to(REPO)): sha256_file(f) for f in code_files()},
        "frozen": frozen_digest(frozen),
    }


def verify_seal(frozen: Path, seal_path: Path | None = None) -> None:
    seal_path = seal_path or frozen / SEAL_NAME
    if not seal_path.exists():
        raise Refused(f"{seal_path} missing: run `python run.py seal` once before any experiment")
    seal = json.loads(seal_path.read_text())
    bad = []
    now = {str(f.relative_to(REPO)): sha256_file(f) for f in code_files()}
    for k, v in seal["code"].items():
        if now.get(k) != v:
            bad.append(k)
    for k in now:
        if k not in seal["code"]:
            bad.append(f"{k} (not in the seal)")
    fd = frozen_digest(frozen)
    if fd != seal["frozen"]:
        bad.append(f"frozen set in {frozen} (files {fd['files']} vs sealed {seal['frozen']['files']})")
    if bad:
        raise Refused("sealed files changed, refusing to run: " + "; ".join(bad))


def make_readonly(paths: list[Path]) -> None:
    for p in paths:
        p.chmod(p.stat().st_mode & ~(stat.S_IWUSR | stat.S_IWGRP | stat.S_IWOTH))


# ---------------------------------------------------------------- config
def deep_merge(a: dict, b: dict) -> dict:
    out = copy.deepcopy(a)
    for k, v in b.items():
        if isinstance(v, dict) and isinstance(out.get(k), dict):
            out[k] = deep_merge(out[k], v)
        else:
            out[k] = copy.deepcopy(v)
    return out


def leaf_paths(d: dict, prefix: str = "") -> list[str]:
    out = []
    for k, v in d.items():
        key = f"{prefix}{k}"
        if isinstance(v, dict) and key not in DICT_LEAVES:
            out += leaf_paths(v, key + ".")
        else:
            out.append(key)
    return out


def validate_experiment(task: str, exp: dict) -> None:
    if not isinstance(exp, dict):
        raise Refused("experiment file must be a YAML mapping of overrides")
    bad = [p for p in leaf_paths(exp) if p not in ALLOWED[task]]
    if bad:
        raise Refused(f"not allowed to set {bad}; allowed keys: {sorted(ALLOWED[task])}")


def config_hash(exp: dict) -> str:
    return hashlib.sha256(json.dumps(exp, sort_keys=True).encode()).hexdigest()[:10]


def load_yaml(p: Path) -> dict:
    return yaml.safe_load(p.read_text()) or {}


def build_config(base: dict, exp: dict, run_dir: Path, budget_s: int) -> dict:
    cfg = deep_merge(base, exp)
    cfg["output_dir"] = str(run_dir / "out")
    t = cfg.setdefault("train", {})
    t["time_budget_s"] = budget_s
    t["max_runtime_s"] = budget_s + 120          # backstop only; the budget callback ends the run first
    t["load_best"] = False
    t["eval_steps"] = t["save_steps"] = 10 ** 9   # no mid-run eval or checkpoints: the sealed metric is the only judge
    t.setdefault("report_to", "none")
    cfg.setdefault("data", {})["max_val"] = 0
    return cfg


# ---------------------------------------------------------------- results.tsv
def read_results(path: Path) -> list[dict]:
    if not path.exists():
        return []
    lines = path.read_text().splitlines()
    if not lines:
        return []
    head = lines[0].split("\t")
    return [dict(zip(head, ln.split("\t"))) for ln in lines[1:] if ln.strip()]


def append_result(path: Path, row: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    new = not path.exists()
    with open(path, "a") as f:
        if new:
            f.write("\t".join(COLUMNS) + "\n")
        f.write("\t".join(str(row.get(c, "")).replace("\t", " ").replace("\n", " ") for c in COLUMNS) + "\n")


def best_kept(rows: list[dict], task: str) -> dict | None:
    kept = [r for r in rows if r["task"] == task and r["status"] in ("keep", "baseline") and r["metric"] not in ("", "None")]
    return max(kept, key=lambda r: float(r["metric"])) if kept else None


def decide(metric: float | None, best: float | None, min_delta: float) -> str:
    if metric is None:
        return "crash"
    if best is None:
        return "baseline"
    return "keep" if metric > best + min_delta else "discard"


# ---------------------------------------------------------------- one experiment
def sh(cmd: list[str], log: Path, timeout: float, env: dict) -> int:
    with open(log, "ab") as f:
        try:
            return subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, timeout=timeout, env=env, cwd=TRAIN).returncode
        except subprocess.TimeoutExpired:
            f.write(f"\n[run.py] killed after {timeout:.0f}s\n".encode())
            return 124


def run_experiment(a: argparse.Namespace) -> dict:
    task = a.task
    work = Path(a.work).expanduser()
    frozen = Path(a.frozen_dir).expanduser()
    verify_seal(frozen, Path(a.seal) if a.seal else None)
    exp_path = Path(a.exp_dir) / f"experiment_{task}.yaml"
    exp = load_yaml(exp_path) if exp_path.exists() else {}
    validate_experiment(task, exp)
    results = work / "results.tsv"
    rows = read_results(results)
    h = config_hash(exp)
    if any(r["task"] == task and r["config_hash"] == h and r["status"] != "crash" for r in rows):
        raise Refused(f"config {h} was already run (see results.tsv); change experiment_{task}.yaml")
    base_path = Path(a.base_config) if a.base_config else HERE / "base" / f"{task}.yaml"
    base = load_yaml(base_path)

    run_id = f"{task}-{len(rows):03d}-{h}"
    run_dir = work / "runs" / run_id
    run_dir.mkdir(parents=True, exist_ok=True)
    cfg = build_config(base, exp, run_dir, a.budget_s)
    (run_dir / "config.yaml").write_text(yaml.safe_dump(cfg, sort_keys=False))
    (run_dir / "experiment.yaml").write_text(yaml.safe_dump(exp, sort_keys=False))
    log = run_dir / "run.log"
    env = dict(os.environ, PYTHONPATH=f"{TRAIN}{os.pathsep}{os.environ.get('PYTHONPATH', '')}", TOKENIZERS_PARALLELISM="false")

    t0 = time.time()
    rc = sh([sys.executable, "-m", "nf_train.sft", "--config", str(run_dir / "config.yaml")], log, a.budget_s + a.overhead_s, env)
    out = run_dir / "out"
    train_metrics = json.loads((out / "metrics.json").read_text()) if (out / "metrics.json").exists() else {}
    metric = ci = None
    n = ""
    if rc == 0 and (out / "adapter").exists():
        eval_cmd = [sys.executable, str(HERE / "frozen_eval.py"), "--task", task, "--base", cfg["base_model"], "--adapter", str(out / "adapter"),
                    "--train-ids", str(out / "train_ids.txt"), "--out", str(run_dir / "metric.json"), "--frozen-dir", str(frozen), "--dtype", a.eval_dtype]
        rc2 = sh(eval_cmd, log, a.eval_timeout_s, env)
        mp = run_dir / "metric.json"
        if mp.exists():
            m = json.loads(mp.read_text())
            if rc2 == 0 and m.get("metric") is not None:
                metric, ci, n = float(m["metric"]), m["ci95"], m["n"]
    best = best_kept(rows, task)
    status = decide(metric, float(best["metric"]) if best else None, a.min_delta)

    best_dir = work / "best" / task
    if status in ("keep", "baseline"):
        if best_dir.exists():
            shutil.rmtree(best_dir)           # keep only the best checkpoint
        best_dir.mkdir(parents=True)
        shutil.copytree(out / "adapter", best_dir / "adapter")
        shutil.copy(run_dir / "experiment.yaml", best_dir / "experiment.yaml")
        shutil.copy(run_dir / "config.yaml", best_dir / "config.yaml")
    else:
        # revert: the agent's file goes back to the best kept version (empty if there is none yet)
        src = best_dir / "experiment.yaml"
        exp_path.write_text(src.read_text() if src.exists() else "{}\n")
    shutil.rmtree(out / "adapter", ignore_errors=True)    # adapters of non-best runs are not kept
    for p in out.glob("checkpoint-*"):
        shutil.rmtree(p, ignore_errors=True)

    row = {"run_id": run_id, "time_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"), "task": task,
           "metric": "" if metric is None else f"{metric:.4f}", "ci_lo": "" if ci is None else f"{ci[0]:.4f}", "ci_hi": "" if ci is None else f"{ci[1]:.4f}",
           "n": n, "peak_vram_gb": f"{train_metrics.get('peak_vram_gb', 0):.1f}", "train_s": f"{train_metrics.get('wall_s', time.time() - t0):.0f}",
           "steps": train_metrics.get("steps", ""), "status": status, "config_hash": h, "description": a.m}
    append_result(results, row)
    print(json.dumps(row))
    return row


def auto(a: argparse.Namespace) -> None:
    """Unattended: apply each candidate (a dict of overrides) on top of the best kept config, run, keep or revert."""
    cands = yaml.safe_load(Path(a.candidates).read_text()) or []
    work = Path(a.work).expanduser()
    exp_path = Path(a.exp_dir) / f"experiment_{a.task}.yaml"
    for i, c in enumerate(cands):
        best_exp = work / "best" / a.task / "experiment.yaml"
        cur = load_yaml(best_exp) if best_exp.exists() else {}
        exp_path.write_text(yaml.safe_dump(deep_merge(cur, c.get("overrides", {})), sort_keys=False))
        a.m = c.get("description", f"candidate {i}")
        try:
            run_experiment(a)
        except Refused as e:
            print(f"[auto] skipped candidate {i}: {e}")
            exp_path.write_text(yaml.safe_dump(cur, sort_keys=False))


def status(a: argparse.Namespace) -> None:
    rows = read_results(Path(a.work).expanduser() / "results.tsv")
    for r in rows:
        print("\t".join(r[c] for c in ("run_id", "metric", "status", "description")))
    b = best_kept(rows, a.task)
    print(f"best {a.task}: {b['metric']} ({b['run_id']})" if b else f"no kept run for {a.task} yet")


def main(argv=None) -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", choices=["seal", "verify", "run", "auto", "status"])
    ap.add_argument("--task", choices=["ground", "plan"], default="ground")
    ap.add_argument("-m", default="", help="one line description of the experiment")
    ap.add_argument("--budget-s", type=int, default=DEFAULT_BUDGET_S, help="fixed training wall clock per run (default 15 min)")
    ap.add_argument("--min-delta", type=float, default=0.005, help="a run is kept only if it beats the best by more than this")
    ap.add_argument("--work", default=str(DEFAULT_WORK))
    ap.add_argument("--frozen-dir", default=str(DEFAULT_FROZEN))
    ap.add_argument("--candidates", default="", help="auto: YAML list of {description, overrides}")
    # harness knobs for tests and CPU runs; the real runs use the defaults
    ap.add_argument("--base-config", default="")
    ap.add_argument("--exp-dir", default=str(HERE), help="where experiment_<task>.yaml lives")
    ap.add_argument("--seal-file", dest="seal", default="", help="default: SEALED.json inside the frozen dir")
    ap.add_argument("--lock", action="store_true", help="seal: also chmod the sealed code and frozen files read only")
    ap.add_argument("--eval-dtype", default="bfloat16")
    ap.add_argument("--overhead-s", type=int, default=600, help="allowance for model load and adapter save on top of the budget")
    ap.add_argument("--eval-timeout-s", type=int, default=1800)
    a = ap.parse_args(argv)
    try:
        if a.cmd == "seal":
            frozen = Path(a.frozen_dir).expanduser()
            seal = make_seal(frozen)
            sp = Path(a.seal) if a.seal else frozen / SEAL_NAME
            sp.write_text(json.dumps(seal, indent=1, sort_keys=True) + "\n")
            if a.lock:
                make_readonly(code_files() + [p for p in frozen.rglob("*") if p.is_file()])
            print(f"sealed {len(seal['code'])} code files and {seal['frozen']['files']} frozen files -> {sp}")
        elif a.cmd == "verify":
            verify_seal(Path(a.frozen_dir).expanduser(), Path(a.seal) if a.seal else None)
            print("seal ok")
        elif a.cmd == "run":
            run_experiment(a)
        elif a.cmd == "auto":
            auto(a)
        else:
            status(a)
    except Refused as e:
        print(f"REFUSED: {e}", file=sys.stderr)
        sys.exit(2)


if __name__ == "__main__":
    main()

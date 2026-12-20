"""Ground follow-up on the box: score the kept checkpoints on the dev slice, pick one, and run one stop-adjust-continue round if the run is under-trained.

    python scripts/ground_followup.py --work /workspace/train/work_ground --base Hcompany/Holo-3.1-4B [--phase curve|cont|all]

Inputs (made earlier): work/keep/step-N/ (adapter copies kept by the snapshot loop), work/keep/final/, work/dev_ground.jsonl, work/fresh_ground.jsonl (build_ground_dev.py).
Phases: `curve` scores the kept checkpoints and writes the verdict (keep/decision.json, under_trained true or false); `cont` runs the saturation test when the verdict says under-trained
(skipped otherwise), then picks the best adapter; `all` does both. Output: work/keep/curve.json (step, train loss, val loss, dev accuracy per kept checkpoint), work/keep/decision.json, work/chosen_adapter/.

Decision rule, fixed before any dev number was seen:
  points = the kept checkpoint nearest to steps 300, 600, 900, 1200, plus the final adapter; dev accuracy = point-in-box click accuracy on the dev slice
  (the trainer's validation rows plus held-out screenshots from the training sources; never ScreenSpot-v2 or another eval set).
  1. UNDER-TRAINED if the last point is the best and beats the previous point by at least 1.0 accuracy point. Then (phase `cont`, after the GPU drill passed) the saturation test:
     continue from the final adapter at 0.5x LR (cosine to 0) for 400 steps on fresh rows with the training supervisor on (eval every 50 steps, dev_n 200), score the result
     on the same dev slice, and the choice is the best of all points. A gain of more than 1 point over the final adapter means the model was not saturated and more unseen data should follow; otherwise it is saturated and gets no more steps.
  2. Otherwise the choice is the best point (earliest among ties).
  Only the chosen adapter gets the other eval sets (guirilla_test, in-domain); selection never looks at them.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import subprocess
import sys

TARGETS = (300, 600, 900, 1200)
BASE_LR = 1.0e-4


def sh(cmd: list[str], env: dict | None = None, log: str | None = None) -> int:
    print("+", " ".join(cmd), flush=True)
    f = open(log, "w") if log else None
    try:
        return subprocess.call(cmd, env=env, stdout=f, stderr=subprocess.STDOUT if f else None)
    finally:
        if f:
            f.close()


def pick_points(keep: str) -> list[tuple[str, str]]:
    steps = sorted(int(d.split("-")[1]) for d in os.listdir(keep) if d.startswith("step-") and os.path.exists(f"{keep}/{d}/DONE"))
    chosen: list[int] = []
    for t in TARGETS:
        if steps:
            n = min(steps, key=lambda s: abs(s - t))
            if n not in chosen:
                chosen.append(n)
    pts = [(f"step-{n}", f"{keep}/step-{n}") for n in sorted(chosen)]
    if os.path.exists(f"{keep}/final/DONE"):
        pts.append(("final", f"{keep}/final"))
    return pts


def loss_at(keep: str, tag: str, final_steps: int, metrics: dict) -> tuple[int, float | None, float | None, int | None]:
    """(step, train loss, val loss, step of that val loss)."""
    if tag == "final":
        step = final_steps
        src = sorted((d for d in os.listdir(keep) if d.startswith("step-")), key=lambda d: int(d.split("-")[1]))
        hist = json.load(open(f"{keep}/{src[-1]}/trainer_state.json"))["log_history"] if src else []
    else:
        step = int(tag.split("-")[1])
        hist = json.load(open(f"{keep}/{tag}/trainer_state.json"))["log_history"]
    tl = [h["loss"] for h in hist if "loss" in h and step - 50 < h.get("step", 0) <= step]
    ev = [h for h in hist if "eval_loss" in h and h.get("step", 0) <= step]
    val, vstep = (ev[-1]["eval_loss"], ev[-1]["step"]) if ev else (None, None)
    if tag == "final" and metrics.get("eval_loss") is not None:
        val, vstep = metrics["eval_loss"], final_steps
    train = sum(tl) / len(tl) if tl else metrics.get("last_train_loss")
    return step, train, val, vstep


def boot_diff(a: list[bool], b: list[bool], n: int = 2000, seed: int = 0) -> list[float]:
    rng = random.Random(seed)
    d = [int(y) - int(x) for x, y in zip(a, b)]
    m = len(d)
    means = sorted(sum(d[rng.randrange(m)] for _ in range(m)) / m for _ in range(n))
    return [means[int(0.025 * n)], means[int(0.975 * n) - 1]]


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--work", default="/workspace/train/work_ground")
    ap.add_argument("--code", default="/workspace/train/code/ml/train")
    ap.add_argument("--base", default="Hcompany/Holo-3.1-4B")
    ap.add_argument("--phase", choices=["curve", "cont", "all"], default="all")
    a = ap.parse_args(argv)
    W, K = a.work, f"{a.work}/keep"
    dev = f"{W}/dev_ground.jsonl"
    part = {json.loads(l)["id"]: json.loads(l)["dev_part"] for l in open(dev)}
    env = dict(os.environ, PYTHONPATH=a.code, USE_HUB_KERNELS="NO", HF_HUB_OFFLINE="0", PYTHONUNBUFFERED="1", CUDA_VISIBLE_DEVICES="0")
    metrics = json.load(open(f"{W}/runs/ground/metrics.json")) if os.path.exists(f"{W}/runs/ground/metrics.json") else {}
    final_steps = int(metrics.get("steps", 1433))
    hits: dict[str, list[bool]] = {}

    def score(tag: str, adapter: str) -> dict | None:
        out = f"{K}/dev_{tag}.json"
        if not os.path.exists(out):
            rc = sh(["python", "-m", "nf_train.eval_ground", "--base", a.base, "--adapter", adapter, "--data", dev, "--out", out, "--batch-size", "8", "--dtype", "bfloat16"],
                    env, f"{K}/dev_{tag}.log")
            if rc or not os.path.exists(out):
                return None
        r = json.load(open(out))
        rows = r["per_row"]
        hits[tag] = [x["hit"] for x in rows]
        acc = {p: [x["hit"] for x in rows if part.get(x["id"]) == p] for p in ("val", "heldout")}
        return {"dev_acc": r["accuracy"], "dev_acc_val": sum(acc["val"]) / max(1, len(acc["val"])), "dev_acc_heldout": sum(acc["heldout"]) / max(1, len(acc["heldout"])),
                "parse_fail": r["parse_fail_rate"], "n": r["n"]}

    curve = []
    for tag, d in pick_points(K):
        s = score(tag, d)
        step, tr, va, vs = loss_at(K, tag, final_steps, metrics)
        if s:
            curve.append({"tag": tag, "step": step, "train_loss": tr, "val_loss": va, "val_loss_step": vs, **s, "adapter": d})
            json.dump({"points": curve}, open(f"{K}/curve.json", "w"), indent=1)
    if not curve:
        raise SystemExit("no kept checkpoint could be scored")
    accs = [p["dev_acc"] for p in curve]
    under = len(curve) >= 2 and curve[-1]["tag"] == "final" and accs[-1] == max(accs) and accs[-1] - accs[-2] >= 0.01
    decision: dict = {"under_trained": bool(under), "rule": "last point best and >= 1.0 point over the previous one -> saturation test (400 steps at 0.5x LR on fresh rows, supervisor on); else best point"}
    if len(curve) >= 2:
        decision["last_vs_prev_paired_ci95"] = boot_diff(hits[curve[-2]["tag"]], hits[curve[-1]["tag"]])
    if a.phase == "curve":
        json.dump(decision, open(f"{K}/verdict.json", "w"), indent=1)
        print(json.dumps(decision, indent=1))
        return decision
    if under and os.path.exists(f"{W}/fresh_ground.jsonl"):
        import yaml

        cfg = yaml.safe_load(open(f"{W}/cfg/ground.yaml"))
        n_rows = sum(1 for _ in open(f"{W}/fresh_ground.jsonl"))
        steps = min(400, int(n_rows * 0.98 / (cfg["train"]["per_device_batch"] * cfg["train"]["grad_accum"])))
        cfg.update({"output_dir": f"{W}/runs/ground_cont", "init_adapter": curve[-1]["adapter"]})
        cfg["data"]["train"] = [f"{W}/fresh_ground.jsonl"]
        cfg["data"]["skip_log"] = f"{W}/skipped_over_length_cont.tsv"
        cfg["train"].update({"lr": BASE_LR * 0.5, "scheduler": "cosine", "resume": True, "max_runtime_s": 6000, "max_steps": steps, "save_steps": 100, "logging_steps": 5})
        cfg["supervisor"] = {"enabled": True, "eval_every": 50, "eval_at_start": True, "dev_n": 200, "patience": 3, "min_delta": 0.01}
        os.makedirs(f"{W}/cfg", exist_ok=True)
        yaml.safe_dump(cfg, open(f"{W}/cfg/ground_cont.yaml", "w"))
        rc = sh(["python", "-m", "nf_train.sft", "--config", f"{W}/cfg/ground_cont.yaml"], dict(env, PYTORCH_CUDA_ALLOC_CONF="expandable_segments:True"), f"{W}/logs/ground_cont_sft.log")
        decision["continuation"] = {"rc": rc, "rows": n_rows, "steps": steps, "lr": BASE_LR * 0.5}
        ad = f"{W}/runs/ground_cont/adapter"
        if rc == 0 and os.path.exists(f"{ad}/adapter_model.safetensors"):
            s = score("cont", ad)
            if s:
                curve.append({"tag": "cont", "step": final_steps + steps, "train_loss": None, "val_loss": None, "val_loss_step": None, **s, "adapter": ad})
                json.dump({"points": curve}, open(f"{K}/curve.json", "w"), indent=1)
                decision["cont_vs_final_paired_ci95"] = boot_diff(hits["final"], hits["cont"])
                decision["saturated"] = (s["dev_acc"] - curve[-2]["dev_acc"]) <= 0.01
    accs = [p["dev_acc"] for p in curve]
    best = curve[accs.index(max(accs))]
    decision.update({"chosen": best["tag"], "chosen_step": best["step"], "chosen_dev_acc": best["dev_acc"], "chosen_adapter": best["adapter"]})
    os.makedirs(f"{W}/chosen_adapter", exist_ok=True)
    for f in ("adapter_model.safetensors", "adapter_config.json"):
        sh(["cp", f"{best['adapter']}/{f}", f"{W}/chosen_adapter/{f}"])
    if best["tag"] != "final":  # the other eval sets only for the chosen adapter, and only if the job's own evals did not already cover it
        for name, data, root in (("guirilla_test", "/workspace/train/ginput/guirilla/guirilla_test.jsonl", "/workspace/train/ginput/guirilla"),
                                 ("indomain", "/workspace/train/tmp_g/indomain_eval.jsonl", "")):
            if os.path.exists(data):
                sh(["python", "-m", "nf_train.eval_ground", "--base", a.base, "--adapter", f"{W}/chosen_adapter", "--data", data, "--root", root, "--limit", "500",
                    "--out", f"{W}/results/ground_eval_chosen_{name}.json"],
                   env, f"{K}/chosen_{name}.log")
    json.dump(decision, open(f"{K}/decision.json", "w"), indent=1)
    print(json.dumps(decision, indent=1))
    return decision


if __name__ == "__main__":
    main()

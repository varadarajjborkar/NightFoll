import json

import yaml

from nf_train import nf_commands
from nf_train.common import write_jsonl


def _cfg(tmp_path, tiny_dir, task, data):
    return {"task": task, "base_model": tiny_dir, "output_dir": str(tmp_path / "out"), "data": data, "lora": {"r": 4, "alpha": 8},
            "train": {"lr": 1e-4, "max_steps": 2, "per_device_batch": 2, "grad_accum": 1, "num_generations": 2, "max_completion_length": 12,
                      "dtype": "float32", "use_vllm": False, "attn": "eager", "logging_steps": 1, "save_steps": 100, "gradient_checkpointing": False,
                      "log_completions": False},
            "preflight": {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1}}


def test_ground_grpo_cpu_smoke(tiny_dir, ground_jsonl, tmp_path):
    from nf_train import grpo

    cfg = _cfg(tmp_path, tiny_dir, "ground", {"train": [ground_jsonl], "max_pixels": 100_000, "val_frac": 0.0, "max_samples": 8})
    p = tmp_path / "c.yaml"
    p.write_text(yaml.safe_dump(cfg))
    m = grpo.main(["--config", str(p)])
    assert m["steps"] == 2 and m["last_reward"] is not None


def test_plan_grpo_cpu_smoke(tiny_dir, tmp_path):
    from nf_train import grpo

    rows = [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(40, 1))]
    write_jsonl(tmp_path / "nf.jsonl", rows)
    cfg = _cfg(tmp_path, tiny_dir, "plan", {"sources": {"nf": str(tmp_path / "nf.jsonl")}, "weights": {"nf": 1}, "total": 8, "full_tools_prob": 0.0})
    cfg["train"]["max_completion_length"] = 16
    p = tmp_path / "c.yaml"
    p.write_text(yaml.safe_dump(cfg))
    m = grpo.main(["--config", str(p)])
    assert m["steps"] == 2


def test_eval_runners_cpu(tiny_dir, ground_jsonl, tmp_path):
    from nf_train import eval_ground, eval_plan

    r = eval_ground.main(["--base", tiny_dir, "--data", ground_jsonl, "--out", str(tmp_path / "g.json"), "--limit", "4", "--max-pixels", "100000", "--batch-size", "2", "--dtype", "float32"])
    assert r["n"] == 4 and 0 <= r["accuracy"] <= 1
    rows = [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(60, 2))]
    write_jsonl(tmp_path / "nf.jsonl", rows)
    r = eval_plan.main(["--base", tiny_dir, "--data", str(tmp_path / "nf.jsonl"), "--split", "train", "--out", str(tmp_path / "p.json"), "--limit", "4", "--batch-size", "2", "--dtype", "float32", "--full-tools-prob", "0"])
    assert r["n"] == 4 and "exact" in r

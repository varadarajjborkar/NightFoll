"""GRPO (TRL GRPOTrainer, vLLM colocate) for nf-ground and nf-plan with verifiable rewards.

    python -m nf_train.grpo --config configs/ground_grpo.yaml [key=value ...]

Starts from the SFT adapter (`init_adapter`) on top of the base model and keeps training the same
LoRA. No KL term and no reference model (beta 0), group-normalized advantages: prompts whose samples
all agree get zero advantage, so use `nf_train.difficulty` first to drop prompts the model always or
never solves, which saves most of the compute.
"""

from __future__ import annotations

import argparse
import json
import os
import time
from typing import Any

import torch

from . import preflight
from .common import load_config, set_seed
from .data_ground import drop_frozen, grpo_dataset, load_rows, split_by_app
from .data_plan import drop_excluded, exclusion_hashes, grpo_rows, load_planner_rows, mix
from .modeling import fast_path_report, load_model, load_processor
from .rewards import ground_click_reward, ground_format_reward, planner_exact_reward, planner_format_reward
from .runtime import GuardCallback, expand, peak_vram_gb, write_metrics
from .supervisor import Supervisor, build_dev_rows


def build_dataset(cfg: dict[str, Any], processor):
    d = cfg["data"]
    seed = cfg["train"].get("seed", 0)
    if cfg["task"] == "ground":
        rows = drop_frozen(load_rows([expand(p) for p in d["train"]], expand(d.get("root", ""))))
        if d.get("val"):
            val_rows = {r.id for r in load_rows([expand(p) for p in d["val"]], expand(d.get("root", "")))}
            rows = [r for r in rows if r.id not in val_rows]
        else:
            rows, _ = split_by_app(rows, d.get("val_frac", 0.05), seed)  # same held-out apps as SFT
        if d.get("keep_ids"):  # output of nf_train.difficulty
            with open(expand(d["keep_ids"])) as f:
                keep = {line.strip() for line in f if line.strip()}
            rows = [r for r in rows if r.id in keep]
        import random

        random.Random(seed).shuffle(rows)
        return grpo_dataset(rows, d["max_pixels"], d.get("max_samples")), [ground_click_reward, ground_format_reward]
    tok = processor.tokenizer if hasattr(processor, "tokenizer") else processor
    parts = {n: load_planner_rows([expand(p)], "train") for n, p in d["sources"].items()}
    if d.get("exclude_git_ref") or d.get("exclude_hashes_file"):
        h = exclusion_hashes(d.get("exclude_git_ref"), d.get("exclude_hashes_file"))
        for k in parts:
            parts[k], _ = drop_excluded(parts[k], h)
    rows = mix(parts, d["weights"], d["total"], seed)
    if d.get("keep_ids"):
        with open(expand(d["keep_ids"])) as f:
            keep = {line.strip() for line in f if line.strip()}
        rows = [r for r in rows if r["id"] in keep]
    from datasets import Dataset

    return Dataset.from_list(grpo_rows(tok, rows, seed, d.get("full_tools_prob", 0.15))), [planner_exact_reward, planner_format_reward]


def main(argv: list[str] | None = None) -> dict[str, Any]:
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", required=True)
    ap.add_argument("overrides", nargs="*")
    a = ap.parse_args(argv)
    cfg = load_config(a.config, a.overrides)
    t = cfg["train"]
    out = expand(cfg["output_dir"])
    os.makedirs(out, exist_ok=True)
    set_seed(t.get("seed", 0))
    pf = cfg.get("preflight", {})
    print(preflight.run(out, min_free_disk_gb=pf.get("min_free_disk_gb", 30), min_free_ram_gb=pf.get("min_free_ram_gb", 4), require_cuda=pf.get("require_cuda", True)).text())
    print("fast paths:", fast_path_report())

    from peft import PeftModel
    from trl import GRPOConfig, GRPOTrainer

    base = expand(cfg["base_model"])
    processor = load_processor(base, cfg["data"].get("max_pixels") if cfg["task"] == "ground" else None)
    dataset, reward_funcs = build_dataset(cfg, processor)
    print(f"GRPO prompts: {len(dataset)}")

    model = load_model(base, dtype=t.get("dtype", "bfloat16"), attn=t.get("attn", "sdpa"), gradient_checkpointing=t.get("gradient_checkpointing", True))
    if cfg.get("init_adapter"):
        model = PeftModel.from_pretrained(model, expand(cfg["init_adapter"]), is_trainable=True)
    else:
        from .modeling import add_lora

        l = cfg.get("lora", {})
        model = add_lora(model, r=l.get("r", 64), alpha=l.get("alpha", 128), dropout=0.0)

    guard = GuardCallback(out, t.get("max_runtime_s"), pf.get("stop_free_disk_gb", 5.0))
    use_vllm = t.get("use_vllm", True) and torch.cuda.is_available()
    args = GRPOConfig(
        output_dir=out,
        learning_rate=t.get("lr", 1e-5),
        per_device_train_batch_size=t.get("per_device_batch", 8),
        gradient_accumulation_steps=t.get("grad_accum", 2),
        num_generations=t.get("num_generations", 8),
        max_completion_length=t.get("max_completion_length", 32),
        temperature=t.get("temperature", 1.0),
        top_p=t.get("top_p", 0.95),
        beta=t.get("beta", 0.0),
        loss_type=t.get("loss_type", "dapo"),
        scale_rewards=t.get("scale_rewards", "group"),
        mask_truncated_completions=t.get("mask_truncated", True),
        num_iterations=t.get("num_iterations", 1),
        epsilon=t.get("epsilon", 0.2),
        epsilon_high=t.get("epsilon_high", 0.28),
        reward_weights=t.get("reward_weights"),
        max_steps=t.get("max_steps", -1),
        num_train_epochs=t.get("epochs", 1),
        warmup_steps=t.get("warmup", 0.05),
        lr_scheduler_type=t.get("scheduler", "constant_with_warmup"),
        max_grad_norm=t.get("max_grad_norm", 1.0),
        bf16=t.get("dtype", "bfloat16") == "bfloat16" and torch.cuda.is_available(),
        fp16=t.get("dtype", "bfloat16") == "float16" and torch.cuda.is_available(),
        use_vllm=use_vllm,
        vllm_mode="colocate",
        vllm_gpu_memory_utilization=t.get("vllm_gpu_memory_utilization", 0.3),
        vllm_enable_sleep_mode=t.get("vllm_sleep", True),
        vllm_max_model_length=t.get("vllm_max_model_length", 4096),
        chat_template_kwargs={"enable_thinking": False},
        logging_steps=t.get("logging_steps", 5),
        log_completions=t.get("log_completions", True),
        num_completions_to_print=2,
        save_strategy="steps",
        save_steps=t.get("save_steps", 50),
        save_total_limit=2,
        remove_unused_columns=False,
        report_to=t.get("report_to", "none"),
        seed=t.get("seed", 0),
        use_cpu=not torch.cuda.is_available(),
    )
    # optional supervisor: GRPO watches the mean reward (a drop is the divergence signal) and the grad norm; the dev metric uses the SFT validation rows
    sup = Supervisor.from_cfg(cfg, out, defaults={"signal_key": "reward", "signal_higher_better": True})
    trainer = GRPOTrainer(model=model, reward_funcs=reward_funcs, args=args, train_dataset=dataset, processing_class=processor, callbacks=[guard] + ([sup] if sup else []))
    if sup:
        mp = cfg["data"].get("max_pixels", 0) if cfg["task"] == "ground" else 0
        sup.attach(trainer, sup.make_evaluator(processor, build_dev_rows(cfg), max_pixels=mp) if (sup.c.eval_every or sup.c.eval_at_start) else None)
    t0 = time.time()
    trainer.train()
    wall = time.time() - t0
    sup_summary = sup.finalize(trainer.model) if sup else None
    final = os.path.join(out, "adapter")
    trainer.save_model(final)
    hist = [h for h in trainer.state.log_history if "reward" in h]
    metrics = {"task": cfg["task"], "stage": "grpo", "wall_s": wall, "peak_vram_gb": peak_vram_gb(), "stop_reason": guard.stop_reason or (sup.stop_reason if sup else None) or "complete",
               "steps": trainer.state.global_step, "first_reward": hist[0]["reward"] if hist else None, "last_reward": hist[-1]["reward"] if hist else None,
               "adapter": final}
    if sup_summary:
        metrics["supervisor"] = sup_summary
    write_metrics(out, metrics)
    print(json.dumps(metrics, indent=1))
    return metrics


if __name__ == "__main__":
    main()

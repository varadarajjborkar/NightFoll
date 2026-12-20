"""LoRA SFT for nf-ground (image + instruction -> click point) and nf-plan (messages + tools -> tool calls).

    python -m nf_train.sft --config configs/ground_sft.yaml [key=value ...]

Completion-only loss. Only LoRA adapters are saved (save_total_limit=2). The wall-clock budget
(`train.max_runtime_s`) and a disk watchdog stop the run cleanly; the final adapter is always written.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import time
from typing import Any

import torch
from transformers import TrainerCallback

from . import preflight
from .common import load_config, set_seed
from .data_ground import GroundSFTDataset, balance_platforms, drop_frozen, load_rows, split_by_app
from .data_plan import drop_excluded, exclusion_hashes, load_planner_rows, mix, render_sft
from .modeling import add_lora, count_trainable, fast_path_report, load_model, load_processor
from .runtime import GuardCallback, StepTimer, expand, peak_vram_gb, write_metrics
from .suffixloss import SuffixLossMixin, suffix_ce_loss
from .supervisor import Supervisor
from .timebudget import BudgetTrainer, TimeBudget


def _suffix_labels(input_ids: torch.Tensor, attention_mask: torch.Tensor, n_answer: list[int], answer_ids: list[list[int]], padding_side: str = "left") -> torch.Tensor:
    """Labels = input ids on the last n_answer non-pad tokens of each row, -100 elsewhere.

    Left padding (default) puts every answer at the end of the batch tensor, which is what the suffix-only loss needs.
    """
    labels = torch.full_like(input_ids, -100)
    for i in range(input_ids.size(0)):
        end = input_ids.size(1) if padding_side == "left" else int(attention_mask[i].sum())
        n = n_answer[i]
        seg = input_ids[i, end - n : end].tolist()
        if seg != answer_ids[i]:
            raise ValueError("answer tokens do not form a clean suffix (tokenization boundary merge?); check the prompt end and answer start")
        labels[i, end - n : end] = input_ids[i, end - n : end]
    return labels


class GroundCollator:
    """Left-padded image batches with an answer-only label suffix.

    An over-length example never raises (one bad row must not kill a paid run): it is dropped from its batch, counted
    (`n_skipped`, one `skip_over_length` line per drop) and, when `skip_log` is set, its id is appended there. If every
    row of a batch is over-length, the first one is kept with its image shrunk until it fits (answers are 0..1000
    normalised, so the label stays valid). The answer tokens are never truncated.
    """

    def __init__(self, processor, max_len: int = 4096, skip_log: str | None = None):
        self.p = processor
        self.tok = processor.tokenizer
        self.tok.padding_side = "left"
        self.max_len = max_len
        self.skip_log = skip_log
        self.n_skipped = 0

    def _encode(self, batch: list[dict[str, Any]]):
        texts, imgs, ans_ids = [], [], []
        for b in batch:
            prompt = self.p.apply_chat_template(b["messages"], add_generation_prompt=True, tokenize=False, enable_thinking=False)
            texts.append(prompt + b["answer"] + "<|im_end|>")
            imgs.append(b["image"])
            ans_ids.append(self.tok(b["answer"] + "<|im_end|>", add_special_tokens=False)["input_ids"])
        self.tok.padding_side = "left"
        return self.p(text=texts, images=imgs, padding=True, return_tensors="pt"), ans_ids

    def _note_skip(self, b: dict[str, Any], n_tokens: int) -> None:
        self.n_skipped += 1
        print(f"skip_over_length id={b.get('id')} tokens={n_tokens} max_len={self.max_len} skipped_in_this_worker={self.n_skipped}", flush=True)
        if self.skip_log:
            try:
                with open(self.skip_log, "a") as f:
                    f.write(f"{b.get('id')}\t{n_tokens}\n")
            except OSError:
                pass

    def _shrink_to_fit(self, b: dict[str, Any]) -> dict[str, Any]:
        from PIL import Image

        b = dict(b)
        for _ in range(8):
            enc, _ = self._encode([b])
            if enc["input_ids"].size(1) <= self.max_len:
                return b
            w, h = b["image"].size
            b["image"] = b["image"].resize((max(56, int(w * 0.8)), max(56, int(h * 0.8))), Image.LANCZOS)
        raise ValueError(f"cannot fit example {b.get('id')} in max_len {self.max_len} even after shrinking its image")

    def __call__(self, batch: list[dict[str, Any]]) -> dict[str, torch.Tensor]:
        enc, ans_ids = self._encode(batch)
        if enc["input_ids"].size(1) > self.max_len:
            keep = []
            for b in batch:
                n = self._encode([b])[0]["input_ids"].size(1)
                if n > self.max_len:
                    self._note_skip(b, n)
                else:
                    keep.append(b)
            if not keep:
                keep = [self._shrink_to_fit(batch[0])]
            batch = keep
            enc, ans_ids = self._encode(batch)
        enc["labels"] = _suffix_labels(enc["input_ids"], enc["attention_mask"], [len(a) for a in ans_ids], ans_ids)
        return dict(enc)


class PlanDataset:
    def __init__(self, rows: list[dict[str, Any]], tokenizer, full_prob: float, seed: int = 0, max_len: int = 6144,
                 distractors: tuple[int, int] = (6, 22)):
        self.tok = tokenizer
        self.distractors = tuple(distractors)
        self.full_prob = full_prob
        self.seed = seed
        self.rows = []
        dropped = 0
        rng = random.Random(seed)
        for r in rows:  # length filter once, using the same rendering as training
            p, c = render_sft(tokenizer, r, random.Random(f"{seed}:{r['id']}"), full_prob, distractors=self.distractors)
            if len(tokenizer(p + c)["input_ids"]) > max_len:
                dropped += 1
                continue
            self.rows.append(r)
        if dropped:
            print(f"[plan] dropped {dropped} rows over {max_len} tokens")
        self.epoch = 0

    def __len__(self) -> int:
        return len(self.rows)

    def __getitem__(self, i: int) -> dict[str, Any]:
        r = self.rows[i]
        # deterministic per (row, epoch) tool subset so runs are reproducible
        prompt, completion = render_sft(self.tok, r, random.Random(f"{self.seed}:{self.epoch}:{r['id']}"), self.full_prob, distractors=self.distractors)
        return {"prompt": prompt, "completion": completion, "id": r["id"]}


class PlanCollator:
    def __init__(self, tokenizer):
        self.tok = tokenizer
        self.tok.padding_side = "left"

    def __call__(self, batch: list[dict[str, Any]]) -> dict[str, torch.Tensor]:
        texts = [b["prompt"] + b["completion"] for b in batch]
        comp_ids = [self.tok(b["completion"], add_special_tokens=False)["input_ids"] for b in batch]
        self.tok.padding_side = "left"
        enc = self.tok(texts, padding=True, return_tensors="pt", add_special_tokens=False)
        enc["labels"] = _suffix_labels(enc["input_ids"], enc["attention_mask"], [len(c) for c in comp_ids], comp_ids)
        return dict(enc)


def write_train_ids(out_dir: str, train_ds) -> None:
    """train_ids.txt: one id per training row, plus `app:<platform>:<app>` keys. The frozen metric checks both for leaks."""
    lines = []
    for r in train_ds.rows:
        if isinstance(r, dict):
            lines.append(str(r["id"]))
        else:
            lines.append(str(r.id))
            lines.append(f"app:{r.platform}:{r.app or r.id}")
    with open(os.path.join(out_dir, "train_ids.txt"), "w") as f:
        f.write("\n".join(sorted(set(lines))) + "\n")


def build_data(cfg: dict[str, Any], processor):
    d = cfg["data"]
    task = cfg["task"]
    seed = cfg["train"].get("seed", 0)
    if task == "ground":
        paths = [expand(p) for p in d["train"]]
        rows = drop_frozen(load_rows(paths, expand(d.get("root", ""))))
        if d.get("val"):
            val_rows = load_rows([expand(p) for p in d["val"]], expand(d.get("root", "")))
            tr_rows = rows
        else:
            tr_rows, val_rows = split_by_app(rows, d.get("val_frac", 0.05), seed)
        if d.get("platform_weights"):
            tr_rows = balance_platforms(tr_rows, d["platform_weights"], seed)
        if d.get("max_samples"):
            random.Random(seed).shuffle(tr_rows)
            tr_rows = tr_rows[: d["max_samples"]]
        val_rows = val_rows[: d.get("max_val", 600)]
        mp = d["max_pixels"]
        return (GroundSFTDataset(tr_rows, mp, d.get("scale_jitter", 0.3), d.get("point_jitter", 0.0), seed),
                GroundSFTDataset(val_rows, mp, 0.0, 0.0, seed), GroundCollator(processor, d.get("max_len", 4096), d.get("skip_log")))
    # planner
    tok = processor.tokenizer if hasattr(processor, "tokenizer") else processor
    parts = {}
    for name, path in d["sources"].items():
        parts[name] = load_planner_rows([expand(path)], "train")
    val_all = []
    for name, path in d["sources"].items():
        val_all += load_planner_rows([expand(path)], "val")
    if d.get("exclude_git_ref") or d.get("exclude_hashes_file"):
        hashes = exclusion_hashes(d.get("exclude_git_ref"), d.get("exclude_hashes_file"))
        for k in parts:
            parts[k], n = drop_excluded(parts[k], hashes)
            if n:
                print(f"[plan] excluded {n} sealed-test collisions from {k}")
        val_all, _ = drop_excluded(val_all, hashes)
    tr = mix(parts, d["weights"], d["total"], seed)
    val = random.Random(seed).sample(val_all, min(len(val_all), d.get("max_val", 600)))
    # data.full_tools_prob and data.distractors [lo, hi] set how many tools a NightFoll row carries (A/B option: 0.0 and [6, 12] cut the mean prompt from about 2.2k to 1k tokens)
    kw = dict(full_prob=d.get("full_tools_prob", 0.25), max_len=d.get("max_len", 6144), distractors=tuple(d.get("distractors", (6, 22))))
    return (PlanDataset(tr, tok, seed=seed, **kw), PlanDataset(val, tok, seed=seed + 1, **kw), PlanCollator(tok))


class EpochCallback(TrainerCallback):
    """Lets PlanDataset draw a fresh deterministic tool subset each epoch."""

    def __init__(self, ds):
        self.ds = ds

    def on_epoch_begin(self, args, state, control, **kw):
        if hasattr(self.ds, "epoch"):
            self.ds.epoch = int(state.epoch or 0)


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
    est = preflight.estimate_lora_sft_vram_gb(pf.get("params_b", 4.7), cfg.get("data", {}).get("max_pixels", 0) if cfg["task"] == "ground" else 0,
                                              True, pf.get("seq_len", 2600))
    rep = preflight.run(out, min_free_disk_gb=pf.get("min_free_disk_gb", 30), min_free_ram_gb=pf.get("min_free_ram_gb", 4),
                        est_vram_gb=est if torch.cuda.is_available() and pf.get("vram_check", True) else None, require_cuda=pf.get("require_cuda", True))
    print(rep.text())
    print("fast paths:", fast_path_report())

    from transformers import Trainer, TrainingArguments

    base = expand(cfg["base_model"])
    max_pixels = cfg.get("data", {}).get("max_pixels")
    processor = load_processor(base, max_pixels if cfg["task"] == "ground" else None)
    train_ds, val_ds, collator = build_data(cfg, processor)
    sup = Supervisor.from_cfg(cfg, out)  # optional training supervisor (cfg `supervisor:` block); None when off, so old configs behave as before
    if sup:
        sup.prepare_data(train_ds)
        collator = sup.wrap_collator(collator)
    print(f"train examples {len(train_ds)}, val examples {len(val_ds)}")

    model = load_model(base, dtype=t.get("dtype", "bfloat16"), attn=t.get("attn", "sdpa"), gradient_checkpointing=t.get("gradient_checkpointing", True),
                       ckpt_every_n_layers=t.get("ckpt_every_n_layers", 1), device_map=t.get("device_map"))
    l = cfg["lora"]
    if cfg.get("init_adapter"):  # warm start: continue training an earlier LoRA adapter (same rank, same base)
        from peft import PeftModel

        model = PeftModel.from_pretrained(model, expand(cfg["init_adapter"]), is_trainable=True)
    else:
        model = add_lora(model, r=l.get("r", 64), alpha=l.get("alpha", 128), dropout=l.get("dropout", 0.05), train_merger=l.get("train_merger", False))
    tr, tot = count_trainable(model)
    print(f"trainable {tr/1e6:.1f}M of {tot/1e6:.1f}M")

    guard = GuardCallback(out, t.get("max_runtime_s"), pf.get("stop_free_disk_gb", 5.0))
    # time_budget_s: fixed wall-clock training budget (autoresearch). LR follows elapsed time; epochs are open ended.
    budget = TimeBudget(t["time_budget_s"], t.get("warmup_frac", 0.03), t.get("final_lr_frac", 0.0)) if t.get("time_budget_s") else None
    args = TrainingArguments(
        output_dir=out,
        per_device_train_batch_size=t.get("per_device_batch", 1),
        per_device_eval_batch_size=t.get("per_device_eval_batch", 1),
        gradient_accumulation_steps=t.get("grad_accum", 16),
        learning_rate=t.get("lr", 1e-4),
        num_train_epochs=t.get("epochs", 1000 if budget is not None else 1),
        max_steps=t.get("max_steps", -1),
        warmup_steps=t.get("warmup", 0.03),
        lr_scheduler_type=t.get("scheduler", "cosine"),
        weight_decay=t.get("weight_decay", 0.0),
        max_grad_norm=t.get("max_grad_norm", 1.0),
        bf16=t.get("dtype", "bfloat16") == "bfloat16" and torch.cuda.is_available(),
        fp16=t.get("dtype", "bfloat16") == "float16" and torch.cuda.is_available(),  # T4 (sm75) path: fp16 base, fp32 LoRA, GradScaler
        logging_steps=t.get("logging_steps", 10),
        eval_strategy="steps" if len(val_ds) else "no",
        eval_steps=t.get("eval_steps", 200),
        save_strategy="steps",
        save_steps=t.get("save_steps", 200),
        save_total_limit=2,
        save_only_model=not t.get("resume", False),  # resume needs the optimizer state; LoRA states are small
        load_best_model_at_end=bool(len(val_ds)) and t.get("load_best", True) and not (sup and sup.c.select_best),  # the supervisor picks the best adapter by task metric instead
        metric_for_best_model="eval_loss",
        greater_is_better=False,
        dataloader_num_workers=t.get("workers", 2),
        remove_unused_columns=False,
        report_to=t.get("report_to", "none"),
        seed=t.get("seed", 0),
        use_cpu=not torch.cuda.is_available(),
        include_num_input_tokens_seen=True,
        ddp_find_unused_parameters=False,
    )
    timer = StepTimer()
    callbacks = [guard, EpochCallback(train_ds), timer] + ([sup] if sup else [])
    kw = dict(model=model, args=args, train_dataset=train_ds, eval_dataset=val_ds if len(val_ds) else None, data_collator=collator)
    suffix = t.get("suffix_loss", True)  # lm_head and CE on the answer tokens only (left padded batches); False = full HF loss
    if suffix:
        kw["compute_loss_func"] = suffix_ce_loss
    extra: dict[str, Any] = {}
    if budget is not None:
        cls = type("SuffixBudgetTrainer", (SuffixLossMixin, BudgetTrainer), {}) if suffix else BudgetTrainer
        callbacks, extra = callbacks + [budget], {"budget": budget}
    else:
        cls = type("SuffixTrainer", (SuffixLossMixin, Trainer), {}) if suffix else Trainer
    if sup:
        cls = sup.wrap_trainer_class(cls)
    trainer = cls(**kw, callbacks=callbacks, **extra)
    if sup:
        sup.attach(trainer, sup.make_evaluator(processor, val_ds.rows, max_pixels=max_pixels or 0, val_ds=val_ds, collator=collator))
    write_train_ids(out, train_ds)
    t0 = time.time()
    resume = None
    if t.get("resume", False):  # long Kaggle or laptop jobs: continue from the newest checkpoint-N after a cut session or reboot
        from transformers.trainer_utils import get_last_checkpoint

        resume = get_last_checkpoint(out)
        print("resuming from", resume)
    trainer.train(resume_from_checkpoint=resume)
    wall = time.time() - t0
    sup_summary = sup.finalize(trainer.model) if sup else None  # final eval, load the best adapter by task metric, curves and report
    final = os.path.join(out, "adapter")
    trainer.save_model(final)
    metrics: dict[str, Any] = {"task": cfg["task"], "base_model": cfg["base_model"], "wall_s": wall, "peak_vram_gb": peak_vram_gb(),
                               "stop_reason": guard.stop_reason or (sup.stop_reason if sup else None) or ("time_budget" if budget is not None and budget.stopped else "complete"),
                               "train_examples": len(train_ds), "adapter": final, "steps": trainer.state.global_step}
    losses = [h["loss"] for h in trainer.state.log_history if "loss" in h]
    if losses:
        metrics["last_train_loss"] = sum(losses[-5:]) / len(losses[-5:])
    if len(val_ds):
        ev = trainer.evaluate()
        metrics["eval_loss"] = ev.get("eval_loss")
    if sup_summary:
        metrics["supervisor"] = sup_summary
    if torch.cuda.is_available():
        metrics["peak_reserved_gb"] = torch.cuda.max_memory_reserved() / 1e9
    world = int(os.environ.get("WORLD_SIZE", "1"))
    metrics["world_size"] = world
    metrics.update(timer.summary(args.per_device_train_batch_size * args.gradient_accumulation_steps * world))
    metrics["nan_loss"] = any(l != l or abs(l) == float("inf") for l in losses)
    tokens = getattr(trainer.state, "num_input_tokens_seen", 0)
    metrics["tokens_seen"] = int(tokens or 0)
    if tokens:
        metrics["tokens_per_s"] = tokens / max(wall, 1e-9)
    write_metrics(out, metrics)
    print(json.dumps(metrics, indent=1))
    return metrics


if __name__ == "__main__":
    main()

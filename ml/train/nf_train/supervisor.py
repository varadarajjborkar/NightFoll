"""Training supervisor: watch a run, step in when it diverges or stalls, and pick the checkpoint by behaviour.

Large runs are not fire-and-forget. OLMo, PaLM and BLOOM all watched their loss curves, and when a spike or NaN appeared
they stopped, went back to an earlier good checkpoint, lowered the learning rate or skipped the offending data, and
carried on (see docs/training-dynamics.md for the sources). This module automates that for our small runs. It is a
TrainerCallback configured from a `supervisor:` block in the YAML config and is off by default.

    supervisor:
      enabled: true
      eval_every: 150        # steps between task-metric evaluations (point-in-box accuracy, planner exact match)
      patience: 3            # evaluations without improvement before the LR is cut

What it does, in order of importance:

1. Divergence guard. EMAs of the logged loss and grad norm. A loss above ema*(1+spike_k) for `spike_logs` consecutive logs,
   a grad norm far above its EMA, a non-finite loss or grad norm, or a grad norm above a hard cap restores the last good
   snapshot (LoRA weights and optimizer state), multiplies the learning rate by `lr_backoff` and goes on. The data window
   between the snapshot and the spike is not revisited (the data stream keeps moving forward, as in PaLM); its example ids
   are written to `skipped_windows.jsonl`. After `max_rollbacks` rollbacks the run stops with a clear report.
2. Task-metric validation every `eval_every` steps on a fixed dev subset, plus validation loss per data source. The best
   adapter by the task metric is kept in `<output_dir>/best_metric/adapter`, outside `save_total_limit`, and is what the
   run ends with (`select_best`).
3. Plateau and overfit logic on the task metric: ReduceLROnPlateau (patience, factor, at most `max_lr_reductions`), then
   early stop; a metric that keeps falling while train loss keeps falling is flagged as overfitting and stops the run
   with the best checkpoint; flat-and-high losses or a metric still rising at the end are reported as underfitting.
4. Behaviour probes (nf_train.probes) at every evaluation, saved verbatim to `probes/step-N.jsonl`.
5. A decisions log (`supervisor_log.jsonl`), `curves.jsonl`, and `nf_train.curves` to turn them into a PNG and a table.

The schedule position is not rewound on a rollback: the skipped window still counts toward the schedule, so the cosine
decay and `state.global_step` stay in step with the data stream. Only the learning-rate scale changes.
"""

from __future__ import annotations

import copy
import dataclasses
import json
import math
import os
import shutil
import time
from collections import defaultdict
from dataclasses import dataclass, field
from typing import Any

import torch
from transformers import TrainerCallback

# ------------------------------------------------------------------ config


@dataclass
class SupervisorConfig:
    enabled: bool = False
    # signal the divergence guard watches: the training loss (lower is better) or, for GRPO, the mean reward (higher is better)
    signal_key: str = "loss"
    signal_higher_better: bool = False
    ema_decay: float = 0.9
    min_logs: int = 5               # logs before the EMAs are trusted
    spike_k: float = 0.5            # spike when the signal is worse than its EMA by this fraction ...
    spike_z: float = 3.0            # ... and by this many running standard deviations
    spike_logs: int = 2             # consecutive logs needed
    grad_spike_ratio: float = 10.0  # grad_norm above ratio * its EMA for grad_spike_logs consecutive logs (clipping makes a single one harmless)
    grad_spike_logs: int = 2
    grad_cap: float = 1000.0        # a single grad norm above this is an immediate rollback
    nonfinite_grad_logs: int = 1    # consecutive non-finite grad norms (fp16 GradScaler skipped steps); use 3 under fp16, where a few skips are normal
    lr_backoff: float = 0.5
    max_rollbacks: int = 3
    cooldown_logs: int = 3          # logs after a rollback during which only non-finite values trigger
    snapshot_every: int = 0         # steps between good-state snapshots; 0 = use train.save_steps
    persist_good: bool = False      # also write the last good LoRA weights to <output_dir>/supervisor/good_state.pt
    skip_ids_file: str | None = None  # skipped_windows ids from an earlier run: drop those rows from the training set
    # task-metric validation
    eval_every: int = 0             # 0 = no task evaluations (guard only)
    eval_at_start: bool = False
    dev_n: int = 200
    dev_sources: list[str] | None = None   # planner: keep dev rows whose source starts with one of these (None = all)
    eval_batch_size: int = 8
    max_new_tokens: int | None = None      # None: 24 for the grounder, 160 for the planner
    full_tools_prob: float = 1.0           # planner dev set: 1.0 renders the full 50-tool catalogue, as in serving
    wrong_action_weight: float = 0.5       # planner task metric = exact - weight * wrong_action
    # grounder standing evals: extra sets scored at every evaluation (e.g. ScreenSpot-v2 and a ScreenSpot-Pro subset). Each entry:
    # {name, data (jsonl path), root (optional image root), n (even subset size), max_pixels (optional), weight (default 1.0)}.
    # With extra_in_metric the task metric is the weighted mean of the dev accuracy (weight dev_weight) and the extra accuracies, so the
    # selection and the plateau/overfit rules see a regression on ScreenSpot even when the in-domain dev slice still rises.
    extra_sets: list[dict] | None = None
    extra_in_metric: bool = True
    dev_weight: float = 1.0
    source_loss: bool = True
    source_loss_n: int = 60                # rows per source for the per-source validation loss
    # plateau / overfit
    patience: int = 3
    min_delta: float = 0.01
    lr_factor: float = 0.5
    max_lr_reductions: int = 2
    overfit_drop: float = 0.02             # train loss must also have fallen by this fraction since the best evaluation
    select_best: bool = True
    # probes
    probes: bool = True
    probe_file: str | None = None
    probe_images_dir: str | None = None
    max_probes: int | None = None          # use only the first N probes (tests, quick drills)
    # drills (verify the guard on a real run: poison the weights at a given step and watch the rollback)
    drill_nan_at_step: int | None = None

    @classmethod
    def from_dict(cls, d: dict[str, Any] | None) -> "SupervisorConfig":
        d = dict(d or {})
        known = {f.name for f in dataclasses.fields(cls)}
        bad = sorted(set(d) - known)
        if bad:
            raise ValueError(f"unknown supervisor settings {bad}; known: {sorted(known)}")
        return cls(**d)


# ------------------------------------------------------------------ pure logic: divergence


class DivergenceMonitor:
    """EMAs of the logged signal and grad norm. `update` returns a reason string when a rollback is warranted."""

    def __init__(self, c: SupervisorConfig):
        self.c = c
        self.ema: float | None = None
        self.var = 0.0
        self.gema: float | None = None
        self.n = 0
        self.ng = 0
        self.streak = 0
        self.gstreak = 0
        self.nonfinite = 0
        self.cooldown = 0
        self.last: dict[str, Any] = {}

    @property
    def healthy(self) -> bool:
        return self.n >= 1 and self.streak == 0 and self.gstreak == 0 and self.nonfinite == 0

    @property
    def suspect(self) -> bool:
        return self.streak > 0 or self.gstreak > 0 or self.nonfinite > 0

    def reset_after_rollback(self) -> None:
        self.streak = self.gstreak = self.nonfinite = 0
        self.cooldown = self.c.cooldown_logs

    def state(self) -> dict[str, Any]:
        return {"ema": self.ema, "std": math.sqrt(max(self.var, 0.0)), "grad_ema": self.gema}

    def update(self, x: float | None, grad_norm: float | None) -> str | None:
        c = self.c
        if x is not None and not math.isfinite(x):
            self.nonfinite += 1
            self.last = {"value": x, "grad_norm": grad_norm}
            return "nonfinite_loss"
        gn_bad = grad_norm is not None and not math.isfinite(grad_norm)
        if gn_bad:
            self.nonfinite += 1
            self.last = {"value": x, "grad_norm": grad_norm}
            if self.nonfinite >= c.nonfinite_grad_logs:
                return "nonfinite_grad"
            return None
        self.nonfinite = 0
        if self.cooldown > 0:
            self.cooldown -= 1
            if not self._worse(x):  # still-bad values must not drag the EMA up while detection is paused
                self._ema_update(x, grad_norm)
            return None
        reason = None
        if grad_norm is not None and grad_norm > c.grad_cap:
            self.gstreak += 1
            reason = "grad_cap"
        elif grad_norm is not None and self.gema is not None and self.ng >= c.min_logs and grad_norm > self.gema * c.grad_spike_ratio:
            self.gstreak += 1
            if self.gstreak >= c.grad_spike_logs:
                reason = "grad_spike"
        else:
            self.gstreak = 0
        if x is not None and self.ema is not None and self.n >= c.min_logs:
            if self._worse(x):
                self.streak += 1
                if self.streak >= c.spike_logs and reason is None:
                    reason = "loss_spike" if not c.signal_higher_better else "reward_drop"
            else:
                self.streak = 0
        self.last = {"value": x, "ema": self.ema, "std": math.sqrt(max(self.var, 0.0)), "grad_norm": grad_norm, "grad_ema": self.gema}
        if reason is None and self.streak == 0 and self.gstreak == 0:
            self._ema_update(x, grad_norm)  # spiking logs never enter the EMAs
        return reason

    def _worse(self, x: float | None) -> bool:
        """Is x worse than the EMA by more than spike_k (relative) and spike_z running standard deviations?"""
        if x is None or self.ema is None or self.n < self.c.min_logs:
            return False
        dev = (self.ema - x) if self.c.signal_higher_better else (x - self.ema)
        return dev > max(self.c.spike_k * abs(self.ema), self.c.spike_z * math.sqrt(max(self.var, 0.0)))

    def _ema_update(self, x: float | None, g: float | None) -> None:
        d = self.c.ema_decay
        if x is not None:
            if self.ema is None:
                self.ema = x
            else:
                self.var = d * self.var + (1 - d) * (x - self.ema) ** 2
                self.ema = d * self.ema + (1 - d) * x
            self.n += 1
        if g is not None:
            self.gema = g if self.gema is None else d * self.gema + (1 - d) * g
            self.ng += 1


# ------------------------------------------------------------------ pure logic: task metric, plateau, overfit


class MetricController:
    """Decisions from the task metric (higher is better): best checkpoint, LR reduction, early stop, over/underfitting flags."""

    def __init__(self, c: SupervisorConfig):
        self.c = c
        self.history: list[dict[str, Any]] = []
        self.best: float | None = None
        self.best_step: int | None = None
        self.ref: float | None = None   # metric at the last real improvement (more than min_delta)
        self.bad = 0
        self.reductions = 0

    def state_dict(self) -> dict[str, Any]:
        return {"history": self.history, "best": self.best, "best_step": self.best_step, "ref": self.ref, "bad": self.bad, "reductions": self.reductions}

    def load_state_dict(self, s: dict[str, Any]) -> None:
        for k, v in s.items():
            setattr(self, k, v)

    def update(self, step: int, metric: float, train_loss: float | None = None, val_loss: float | None = None) -> dict[str, Any]:
        c = self.c
        self.history.append({"step": step, "metric": metric, "train_loss": train_loss, "val_loss": val_loss})
        is_best = self.best is None or metric > self.best
        if is_best:
            self.best, self.best_step = metric, step
        if self.ref is None or metric > self.ref + c.min_delta:
            self.ref = metric
            self.bad = 0
        else:
            self.bad += 1
        out: dict[str, Any] = {"action": "none", "is_best": is_best, "reason": "", "bad_evals": self.bad}
        h = self.history
        p = c.patience
        if len(h) >= p + 1 and self.best_step is not None:
            last = h[-p:]
            tl_best = next((e["train_loss"] for e in h if e["step"] == self.best_step), None)
            falling = all(e["metric"] < self.best - c.min_delta for e in last)
            train_falls = tl_best is not None and train_loss is not None and train_loss < tl_best * (1 - c.overfit_drop)
            if falling and train_falls:
                out.update(action="stop_overfit", reason=f"task metric below its best ({self.best:.4f} at step {self.best_step}) by more than {c.min_delta} for {p} evaluations while train loss fell {tl_best:.4f} -> {train_loss:.4f}")
                return out
        if self.bad >= p:
            if self.reductions < c.max_lr_reductions:
                self.reductions += 1
                self.bad = 0
                self.ref = max(self.ref, metric)
                out.update(action="reduce_lr", reason=f"no improvement over {self.ref:.4f} (min_delta {c.min_delta}) for {p} evaluations; reduction {self.reductions} of {c.max_lr_reductions}")
            else:
                out.update(action="stop_plateau", reason=f"no improvement for {p} evaluations after {self.reductions} learning-rate reductions")
        return out

    def assess(self, first_train_loss: float | None = None) -> dict[str, Any]:
        """End-of-run reading of the curves. Heuristics, reported as advice, never acted on automatically."""
        h = self.history
        flags: dict[str, Any] = {"overfit": False, "underfit": False, "advice": []}
        if len(h) >= 3:
            last3 = h[-3:]
            tl = [e["train_loss"] for e in last3 if e["train_loss"] is not None]
            vl = [e["val_loss"] for e in last3 if e["val_loss"] is not None]

            def flat(v: list[float]) -> bool:
                return len(v) == 3 and (max(v) - min(v)) / max(abs(v[0]), 1e-9) < 0.03

            rising = h[-1]["step"] == self.best_step and h[-1]["metric"] > h[-2]["metric"] + self.c.min_delta / 2
            high = first_train_loss is not None and tl and tl[-1] > 0.6 * first_train_loss
            if rising:
                flags["underfit"] = True
                flags["advice"].append("the task metric was still rising at the end: continue from this adapter on unseen rows at 0.5x the peak LR, or train longer")
            if flat(tl) and (not vl or flat(vl)) and high:
                flags["underfit"] = True
                flags["advice"].append("train and validation loss are flat and still high: raise the LoRA rank (or alpha), or check the data and label noise, in the next run")
        best_i = next((i for i, e in enumerate(h) if e["step"] == self.best_step), None)
        if best_i is not None and best_i < len(h) - 1:
            later = h[best_i + 1:]
            tb = h[best_i]["train_loss"]
            if len(later) >= self.c.patience and all(e["metric"] < self.best - self.c.min_delta for e in later[-self.c.patience:]) and tb and later[-1]["train_loss"] and later[-1]["train_loss"] < tb * (1 - self.c.overfit_drop):
                flags["overfit"] = True
                flags["advice"].append(f"overfitting after step {self.best_step}: use the best_metric adapter, and in the next run shorten the schedule or add data variety")
        return flags


# ------------------------------------------------------------------ LR and state helpers


def _scheduler_core(sched):
    return getattr(sched, "scheduler", sched)


def scale_lr(optimizer, lr_scheduler, factor: float) -> None:
    """Multiply the whole LR curve by `factor`: scheduler base LRs, current group LRs and initial LRs."""
    sched = _scheduler_core(lr_scheduler) if lr_scheduler is not None else None
    if sched is not None and hasattr(sched, "base_lrs"):
        sched.base_lrs = [b * factor for b in sched.base_lrs]
        if hasattr(sched, "_last_lr"):
            sched._last_lr = [x * factor for x in sched._last_lr]
    for g in optimizer.param_groups:
        g["lr"] = g["lr"] * factor
        if "initial_lr" in g:
            g["initial_lr"] = g["initial_lr"] * factor


def clone_cpu(obj):
    if torch.is_tensor(obj):
        return obj.detach().to("cpu", copy=True)
    if isinstance(obj, dict):
        return {k: clone_cpu(v) for k, v in obj.items()}
    if isinstance(obj, (list, tuple)):
        return type(obj)(clone_cpu(v) for v in obj)
    return copy.deepcopy(obj)


@dataclass
class Snapshot:
    step: int
    params: dict[str, torch.Tensor]
    opt: dict[str, Any]
    loss_ema: float | None = None

    @classmethod
    def take(cls, step: int, model, optimizer, loss_ema: float | None) -> "Snapshot":
        params = {n: p.detach().to("cpu", copy=True) for n, p in model.named_parameters() if p.requires_grad}
        return cls(step, params, clone_cpu(optimizer.state_dict()), loss_ema)

    def restore(self, model, optimizer) -> None:
        lrs = [(g["lr"], g.get("initial_lr")) for g in optimizer.param_groups]
        with torch.no_grad():
            for n, p in model.named_parameters():
                if p.requires_grad and n in self.params:
                    p.copy_(self.params[n].to(p.device, p.dtype))
        optimizer.load_state_dict(copy.deepcopy(self.opt))
        for g, (lr, init) in zip(optimizer.param_groups, lrs):  # keep the current (already scaled) LR curve, restore only weights and moments
            g["lr"] = lr
            if init is not None:
                g["initial_lr"] = init

    def nbytes(self) -> int:
        total = sum(t.numel() * t.element_size() for t in self.params.values())
        for s in self.opt.get("state", {}).values():
            total += sum(v.numel() * v.element_size() for v in s.values() if torch.is_tensor(v))
        return total


def _san(obj):
    """JSON-safe copy: non-finite floats become the strings 'nan' / 'inf' (plain json would write bare NaN)."""
    if isinstance(obj, float) and not math.isfinite(obj):
        return str(obj)
    if isinstance(obj, dict):
        return {k: _san(v) for k, v in obj.items()}
    if isinstance(obj, (list, tuple)):
        return [_san(v) for v in obj]
    return obj


def _finite_params(model) -> bool:
    return all(bool(torch.isfinite(p).all()) for p in model.parameters() if p.requires_grad)


# ------------------------------------------------------------------ per-source validation loss


@torch.no_grad()
def per_source_loss(model, ds, collator, n_per_source: int = 60, batch_size: int = 2) -> dict[str, dict[str, float]]:
    """Token-mean answer cross-entropy per data source (`source` field of each row) on an evenly spaced subset of `ds`."""
    import torch.nn.functional as F

    from .suffixloss import answer_window

    groups: dict[str, list[int]] = defaultdict(list)
    for i, r in enumerate(ds.rows):
        groups[str(r.source if hasattr(r, "source") else r.get("source", "?"))].append(i)
    out: dict[str, dict[str, float]] = {}
    dev = next(model.parameters()).device
    for src, idx in sorted(groups.items()):
        idx = idx[:: max(1, len(idx) // max(1, n_per_source))][:n_per_source]
        tot, cnt = 0.0, 0
        for j in range(0, len(idx), batch_size):
            batch = dict(collator([ds[i] for i in idx[j : j + batch_size]]))
            batch.pop("nf_ids", None)
            labels = batch.pop("labels")
            k = answer_window(labels)
            logits = model(**{kk: v.to(dev) for kk, v in batch.items()}, logits_to_keep=k + 1).logits
            tgt = labels[:, -k:].to(logits.device)
            pred = logits[:, :-1, :].float()
            tot += float(F.cross_entropy(pred.reshape(-1, pred.size(-1)), tgt.reshape(-1), ignore_index=-100, reduction="sum"))
            cnt += int((tgt != -100).sum())
        out[src] = {"loss": tot / max(1, cnt), "rows": len(idx), "tokens": cnt}
    return out


# ------------------------------------------------------------------ task evaluators


def _even_subset(rows: list, n: int) -> list:
    if n <= 0 or len(rows) <= n:
        return list(rows)
    stride = len(rows) / n
    return [rows[int(i * stride)] for i in range(n)]


def combine_metric(dev_acc: float, dev_weight: float, extra: dict[str, float], weights: dict[str, float]) -> float:
    """Weighted mean of the dev accuracy and the extra-set accuracies (weights default to 1.0)."""
    num = dev_acc * dev_weight + sum(acc * weights.get(k, 1.0) for k, acc in extra.items())
    den = dev_weight + sum(weights.get(k, 1.0) for k in extra)
    return num / den if den else dev_acc


class TaskEvaluator:
    """Generation-based dev metric plus behaviour probes. `run` returns a dict with `metric` (higher is better)."""

    def __init__(self, task: str, c: SupervisorConfig, proc, dev_rows: list, *, max_pixels: int = 0, val_ds=None, collator=None, out_dir: str = "."):
        self.task, self.c, self.proc, self.out_dir = task, c, proc, out_dir
        self.max_pixels = max_pixels
        self.val_ds, self.collator = val_ds, collator
        if task == "plan" and c.dev_sources:
            dev_rows = [r for r in dev_rows if any(str(r.get("source", "")).startswith(p) for p in c.dev_sources)]
        self.dev_rows = _even_subset(dev_rows, c.dev_n)
        self.probes = self._load_probes()[: c.max_probes] if c.probes else []
        self.extra: list[tuple[dict, list]] = []
        if task == "ground" and c.extra_sets:
            from .data_ground import load_rows
            from .runtime import expand

            for spec in c.extra_sets:
                rows = load_rows([expand(spec["data"])], expand(spec.get("root", "")))
                self.extra.append((spec, _even_subset(rows, int(spec.get("n", 0)))))

    def _load_probes(self) -> list[dict[str, Any]]:
        from . import probes as P

        if self.task == "plan":
            return P.load_planner_probes(self.c.probe_file)
        rows = P.load_ground_probes(self.c.probe_file)[: self.c.max_probes]
        root = self.c.probe_images_dir or os.path.join(self.out_dir, "probe_images")
        return P.ensure_ground_images(rows, root)

    def run(self, model, step: int, out_dir: str) -> dict[str, Any]:
        from . import probes as P

        c = self.c
        was_training = model.training
        cfg_obj = getattr(model, "config", None)
        old_cache = getattr(cfg_obj, "use_cache", None)
        model.eval()
        try:
            if cfg_obj is not None:
                cfg_obj.use_cache = True
        except Exception:
            pass
        t0 = time.time()
        res: dict[str, Any] = {"step": step}
        try:
            if self.task == "ground":
                from .eval_ground import evaluate

                r = evaluate(model, self.proc, self.dev_rows, self.max_pixels, c.eval_batch_size)
                res.update(metric=r["accuracy"], accuracy=r["accuracy"], parse_fail_rate=r["parse_fail_rate"], n=r["n"], by_platform=r["by_platform"], by_source=r["by_source"])
                if self.extra:
                    accs, wts = {}, {}
                    for spec, rows in self.extra:
                        er = evaluate(model, self.proc, rows, int(spec.get("max_pixels") or self.max_pixels), c.eval_batch_size)
                        accs[spec["name"]] = er["accuracy"]
                        wts[spec["name"]] = float(spec.get("weight", 1.0))
                    res["extra"] = accs
                    if c.extra_in_metric:
                        res["metric"] = combine_metric(r["accuracy"], c.dev_weight, accs, wts)
            else:
                from .eval_plan import evaluate

                r = evaluate(model, self.proc, self.dev_rows, c.eval_batch_size, c.max_new_tokens or 160, c.full_tools_prob)
                clar = [x["exact"] for x in r["per_row"] if x["kind"] == "clarify"]
                res.update(metric=r["exact"] - c.wrong_action_weight * r["wrong_action"], exact=r["exact"], wrong_action=r["wrong_action"], valid=r["valid"],
                           clarify_ok=(sum(clar) / len(clar)) if clar else None, n=r["n"], by_source=r["by_source"])
                os.makedirs(os.path.join(out_dir, "evals"), exist_ok=True)
                with open(os.path.join(out_dir, "evals", f"step-{step}.json"), "w") as f:
                    json.dump({"per_row": r["per_row"], "failures": r["failures"]}, f, ensure_ascii=False)
            if c.source_loss and self.val_ds is not None and self.collator is not None:
                sl = per_source_loss(model, self.val_ds, self.collator, c.source_loss_n, 2)
                res["source_loss"] = sl
                toks = sum(v["tokens"] for v in sl.values())
                res["val_loss"] = sum(v["loss"] * v["tokens"] for v in sl.values()) / toks if toks else None
            if self.probes:
                if self.task == "plan":
                    recs, summ = P.run_planner_probes(model, self.proc, self.probes, c.full_tools_prob, c.eval_batch_size, c.max_new_tokens or 160)
                else:
                    recs, summ = P.run_ground_probes(model, self.proc, self.probes, self.max_pixels, 4)
                P.write_probe_outputs(out_dir, step, recs)
                res["probes"] = summ
        finally:
            model.train(was_training)
            try:
                if cfg_obj is not None and old_cache is not None:
                    cfg_obj.use_cache = old_cache
            except Exception:
                pass
            if torch.cuda.is_available():
                torch.cuda.empty_cache()
        res["eval_s"] = round(time.time() - t0, 1)
        return res


def build_dev_rows(cfg: dict[str, Any]) -> list:
    """Dev rows for a trainer that has no validation split of its own (GRPO): the same held-out apps or val rows SFT validates on."""
    from .data_ground import drop_frozen, load_rows, split_by_app
    from .data_plan import drop_excluded, exclusion_hashes, load_planner_rows
    from .runtime import expand

    d = cfg["data"]
    seed = cfg["train"].get("seed", 0)
    if cfg["task"] == "ground":
        if d.get("val"):
            return load_rows([expand(p) for p in d["val"]], expand(d.get("root", "")))
        rows = drop_frozen(load_rows([expand(p) for p in d["train"]], expand(d.get("root", ""))))
        return split_by_app(rows, d.get("val_frac", 0.05), seed)[1]
    val: list = []
    for p in d["sources"].values():
        val += load_planner_rows([expand(p)], "val")
    if d.get("exclude_git_ref") or d.get("exclude_hashes_file"):
        val, _ = drop_excluded(val, exclusion_hashes(d.get("exclude_git_ref"), d.get("exclude_hashes_file")))
    return val


# ------------------------------------------------------------------ trainer plumbing: batch ids


class IdTaggingCollator:
    """Adds `nf_ids` (the example ids of the batch) to the collated batch; `IdCaptureMixin` strips them before the model sees them."""

    def __init__(self, inner):
        self.inner = inner

    def __getattr__(self, name):  # n_skipped etc.
        return getattr(self.inner, name)

    def __call__(self, batch):
        out = self.inner(batch)
        out["nf_ids"] = [str(b.get("id", "?")) for b in batch]
        return out


class IdCaptureMixin:
    """Trainer mixin: pops `nf_ids` from each micro-batch and hands them to the supervisor (training batches only)."""

    _nf_supervisor: "Supervisor | None" = None

    def _prepare_inputs(self, inputs):
        ids = inputs.pop("nf_ids", None) if hasattr(inputs, "pop") else None
        if ids is not None and self._nf_supervisor is not None and self.model.training:
            self._nf_supervisor.record_ids(int(self.state.global_step) + 1, ids)
        return super()._prepare_inputs(inputs)


# ------------------------------------------------------------------ the supervisor


class Supervisor(TrainerCallback):
    def __init__(self, c: SupervisorConfig, out_dir: str, task: str, *, eval_steps_hint: int = 0, logging_steps: int = 10):
        self.c = c
        self.out = out_dir
        self.task = task
        self.mon = DivergenceMonitor(c)
        self.ctrl = MetricController(c)
        self.evaluator: TaskEvaluator | None = None
        self.trainer = None
        self.snap_every = c.snapshot_every or eval_steps_hint or 100
        self.good: list[Snapshot] = []
        self.pending: Snapshot | None = None
        self.n_rollbacks = 0
        self.lr_scale = 1.0
        self.stop_reason: str | None = None
        self.ids: dict[int, list[str]] = {}
        self.skipped: list[dict[str, Any]] = []
        self.first_loss: float | None = None
        self.last_eval_step: int | None = None
        self.best_flags: dict[str, Any] | None = None
        self.drill_done = False
        self._last_snap_step: int | None = None
        self.t0 = time.time()
        os.makedirs(out_dir, exist_ok=True)

    # ---- wiring (called from sft.py / grpo.py)

    @classmethod
    def from_cfg(cls, cfg: dict[str, Any], out_dir: str, defaults: dict[str, Any] | None = None) -> "Supervisor | None":
        c = SupervisorConfig.from_dict({**(defaults or {}), **(cfg.get("supervisor") or {})})
        if not c.enabled:
            return None
        t = cfg.get("train", {})
        return cls(c, out_dir, cfg["task"], eval_steps_hint=int(t.get("save_steps", 0) or 0), logging_steps=int(t.get("logging_steps", 10)))

    def prepare_data(self, ds) -> int:
        """Drop rows listed in `skip_ids_file` (ids of a skipped window from an earlier run)."""
        if not self.c.skip_ids_file:
            return 0
        with open(os.path.expanduser(self.c.skip_ids_file)) as f:
            bad = set()
            for line in f:
                line = line.strip()
                if line:
                    bad.update(json.loads(line).get("ids", []) if line.startswith("{") else [line])
        before = len(ds.rows)
        ds.rows = [r for r in ds.rows if str(r.id if hasattr(r, "id") else r["id"]) not in bad]
        self.log("data_filter", 0, reason=f"dropped {before - len(ds.rows)} rows listed in skip_ids_file")
        return before - len(ds.rows)

    def wrap_collator(self, collator):
        return IdTaggingCollator(collator)

    def wrap_trainer_class(self, cls):
        return type("Supervised" + cls.__name__, (IdCaptureMixin, cls), {})

    def attach(self, trainer, evaluator: TaskEvaluator | None = None) -> None:
        self.trainer = trainer
        if hasattr(trainer, "_nf_supervisor") or isinstance(trainer, IdCaptureMixin):
            trainer._nf_supervisor = self
        self.evaluator = evaluator

    def make_evaluator(self, proc, dev_rows: list, *, max_pixels: int = 0, val_ds=None, collator=None) -> TaskEvaluator | None:
        if not self.c.eval_every and not self.c.eval_at_start:
            return None
        if int(os.environ.get("WORLD_SIZE", "1")) > 1:
            self.log("warn", 0, reason="task evaluations are skipped under multi-GPU (WORLD_SIZE > 1); the divergence guard still runs")
            return None
        return TaskEvaluator(self.task, self.c, proc, dev_rows, max_pixels=max_pixels, val_ds=val_ds, collator=collator, out_dir=self.out)

    # ---- logging

    def log(self, event: str, step: int, **fields: Any) -> None:
        rec = {"t": round(time.time() - self.t0, 1), "step": step, "event": event, **fields}
        with open(os.path.join(self.out, "supervisor_log.jsonl"), "a", encoding="utf-8") as f:
            rec = _san(rec)
            f.write(json.dumps(rec, ensure_ascii=False, default=str) + "\n")
        print("[supervisor] " + json.dumps(rec, ensure_ascii=False, default=str), flush=True)

    def _curve(self, rec: dict[str, Any]) -> None:
        with open(os.path.join(self.out, "curves.jsonl"), "a", encoding="utf-8") as f:
            f.write(json.dumps(_san(rec), default=str) + "\n")

    def record_ids(self, step: int, ids: list[str]) -> None:
        self.ids.setdefault(step, []).extend(ids)
        old = step - 4 * max(self.snap_every, 50)
        for s in [k for k in self.ids if k < old]:
            del self.ids[s]

    def _state_path(self) -> str:
        return os.path.join(self.out, "supervisor_state.json")

    def _save_state(self) -> None:
        s = {"n_rollbacks": self.n_rollbacks, "lr_scale": self.lr_scale, "controller": self.ctrl.state_dict(), "first_loss": self.first_loss,
             "last_eval_step": self.last_eval_step, "stop_reason": self.stop_reason}
        tmp = self._state_path() + ".tmp"
        with open(tmp, "w") as f:
            json.dump(s, f, default=str)
        os.replace(tmp, self._state_path())

    # ---- callbacks

    def on_train_begin(self, args, state, control, model=None, optimizer=None, lr_scheduler=None, **kw):
        if state.global_step > 0:  # resumed after a crash or a cut session: reload counters, keep a LR backoff that happened after the checkpoint
            self._resume(args, state, optimizer, lr_scheduler)
        elif self.c.eval_at_start and self.evaluator is not None and model is not None:
            self._run_eval(model, state, control, optimizer, lr_scheduler)
        return control

    def _resume(self, args, state, optimizer, lr_scheduler) -> None:
        if not os.path.exists(self._state_path()):
            return
        with open(self._state_path()) as f:
            s = json.load(f)
        self.n_rollbacks = s.get("n_rollbacks", 0)
        self.ctrl.load_state_dict(s.get("controller", {}))
        self.first_loss = s.get("first_loss")
        self.last_eval_step = s.get("last_eval_step")
        ckpt_scale = 1.0
        ck = os.path.join(args.output_dir, f"checkpoint-{state.global_step}", "supervisor_state.json")
        if os.path.exists(ck):
            with open(ck) as f:
                ckpt_scale = json.load(f).get("lr_scale", 1.0)
        target = min(s.get("lr_scale", 1.0), ckpt_scale)
        self.lr_scale = ckpt_scale
        if optimizer is not None and target < ckpt_scale:
            scale_lr(optimizer, lr_scheduler, target / ckpt_scale)
            self.lr_scale = target
        self.log("resume", state.global_step, reason="supervisor state reloaded", lr_scale=self.lr_scale, rollbacks=self.n_rollbacks)

    def on_step_begin(self, args, state, control, model=None, optimizer=None, **kw):
        if not self.good and optimizer is not None and model is not None:
            s = Snapshot.take(state.global_step, model, optimizer, self.mon.ema)
            self.good.append(s)
            self.log("snapshot", state.global_step, reason="initial good state", mb=round(s.nbytes() / 1e6, 1))
            if state.global_step > 0 and not optimizer.state_dict().get("state"):
                self.log("warn", state.global_step, reason="resumed without optimizer state (checkpoint saved with save_only_model?): the Adam moments restart cold, "
                         "which causes loss and grad-norm bumps; set train.resume: true from the first run so checkpoints carry optimizer.pt")
        return control

    def on_step_end(self, args, state, control, model=None, optimizer=None, lr_scheduler=None, **kw):
        step = state.global_step
        c = self.c
        if c.drill_nan_at_step is not None and step == c.drill_nan_at_step and not self.drill_done:
            self.drill_done = True
            with torch.no_grad():
                for p in model.parameters():
                    if p.requires_grad:
                        p.fill_(float("nan"))
            self.log("drill", step, reason="trainable weights set to NaN on purpose to exercise the rollback")
        if step % self.snap_every == 0 and self.mon.healthy and self.pending is None and optimizer is not None and _finite_params(model):
            self.pending = Snapshot.take(step, model, optimizer, self.mon.ema)  # becomes the good state after the next healthy log
        if self.evaluator is not None and c.eval_every and step % c.eval_every == 0 and not self.mon.suspect and not control.should_training_stop:
            self._run_eval(model, state, control, optimizer, lr_scheduler)
        return control

    def on_log(self, args, state, control, logs=None, model=None, optimizer=None, lr_scheduler=None, **kw):
        if not logs or self.c.signal_key not in logs or optimizer is None:
            return control
        step = state.global_step
        x = logs.get(self.c.signal_key)
        gn = logs.get("grad_norm")
        x = float(x) if x is not None else None
        gn = float(gn) if gn is not None else None
        if self.first_loss is None and x is not None and math.isfinite(x) and self.c.signal_key == "loss":
            self.first_loss = x
        if gn is not None and not math.isfinite(gn):  # HF's logging_nan_inf_filter replaces a NaN step's loss by an average: do not plot it
            x_plot, gn_plot = None, None
        else:
            x_plot, gn_plot = x, gn
        self._curve({"step": step, "loss": x_plot, "grad_norm": gn_plot, "lr": logs.get("learning_rate"), "epoch": logs.get("epoch"), "lr_scale": self.lr_scale,
                     **({"reward": logs["reward"]} if "reward" in logs else {}), **({"nonfinite": True} if x_plot is None and x is not None else {})})
        reason = self.mon.update(x, gn)
        if reason:
            self._rollback(reason, state, control, model, optimizer, lr_scheduler)
        elif self.pending is not None and self.mon.healthy and step > self.pending.step:
            self.good = (self.good + [self.pending])[-2:]
            self.log("snapshot", self.pending.step, reason="promoted to good state after a healthy log", loss_ema=self.pending.loss_ema,
                     mb=round(self.pending.nbytes() / 1e6, 1))
            if self.c.persist_good:
                self._persist(self.pending)
            self.pending = None
        return control

    def on_evaluate(self, args, state, control, metrics=None, **kw):
        if metrics and "eval_loss" in metrics:
            self._curve({"step": state.global_step, "eval_loss": metrics["eval_loss"]})
        return control

    def on_save(self, args, state, control, **kw):
        ck = os.path.join(args.output_dir, f"checkpoint-{state.global_step}")
        if os.path.isdir(ck):
            self._save_state()
            shutil.copy(self._state_path(), os.path.join(ck, "supervisor_state.json"))
        return control

    # ---- actions

    def _persist(self, snap: Snapshot) -> None:
        d = os.path.join(self.out, "supervisor")
        os.makedirs(d, exist_ok=True)
        tmp = os.path.join(d, "good_state.pt.tmp")
        torch.save({"step": snap.step, "params": snap.params}, tmp)
        os.replace(tmp, os.path.join(d, "good_state.pt"))

    def _rollback(self, reason: str, state, control, model, optimizer, lr_scheduler) -> None:
        step = state.global_step
        info = dict(self.mon.last)
        self.n_rollbacks += 1
        cands = [s for s in self.good if s.step < step]
        if not cands:
            self.log("stop", step, reason=f"{reason} and no good snapshot to return to", detail=info)
            self.stop_reason = "supervisor_no_snapshot"
            control.should_training_stop = True
            return
        snap = cands[-1]
        if len(cands) > 1 and self._last_snap_step == snap.step:
            snap = cands[-2]  # the newest good state was already tried and the run diverged again: go one further back
        self._last_snap_step = snap.step
        snap.restore(model, optimizer)
        ids: list[str] = []
        for s in range(snap.step + 1, step + 1):
            ids += self.ids.get(s, [])
        self.pending = None
        if self.n_rollbacks > self.c.max_rollbacks:
            self.stop_reason = "supervisor_max_rollbacks"
            control.should_training_stop = True
            self.log("stop", step, reason=f"{reason}: rollback limit ({self.c.max_rollbacks}) reached; weights restored to the good state at step {snap.step}",
                     detail=info, restored_step=snap.step, lr_scale=self.lr_scale)
            self._save_state()
            return
        scale_lr(optimizer, lr_scheduler, self.c.lr_backoff)
        self.lr_scale *= self.c.lr_backoff
        self.mon.reset_after_rollback()
        win = {"rollback": self.n_rollbacks, "from_step": snap.step + 1, "to_step": step, "n_ids": len(ids), "ids": ids}
        self.skipped.append(win)
        with open(os.path.join(self.out, "skipped_windows.jsonl"), "a") as f:
            f.write(json.dumps(win) + "\n")
        self.log("rollback", step, reason=reason, detail=info, restored_step=snap.step, lr_scale=self.lr_scale, skipped_steps=[snap.step + 1, step],
                 skipped_ids=len(ids), rollbacks=self.n_rollbacks, note="data window not revisited; schedule position unchanged")
        self._save_state()

    def _run_eval(self, model, state, control, optimizer, lr_scheduler) -> None:
        step = state.global_step
        if self.last_eval_step == step:
            return
        res = self.evaluator.run(model, step, self.out)
        self.last_eval_step = step
        train_loss = self.mon.ema if not self.c.signal_higher_better else None
        d = self.ctrl.update(step, res["metric"], train_loss, res.get("val_loss"))
        brief = {k: v for k, v in res.items() if k not in ("by_source", "by_platform", "source_loss", "probes")}
        self.log("eval", step, metric=round(res["metric"], 4), train_loss_ema=train_loss, **{k: v for k, v in brief.items() if k not in ("step", "metric")},
                 source_loss={k: round(v["loss"], 4) for k, v in (res.get("source_loss") or {}).items()}, probes=res.get("probes"), best=d["is_best"], bad_evals=d["bad_evals"])
        self._curve({"step": step, "metric": res["metric"], "val_loss": res.get("val_loss")})
        if d["is_best"]:
            self._save_best(model, step, res)
            self.best_flags = res.get("probes")
        else:
            self._probe_regression(step, res)
        if d["action"] == "reduce_lr" and optimizer is not None:
            scale_lr(optimizer, lr_scheduler, self.c.lr_factor)
            self.lr_scale *= self.c.lr_factor
            self.log("reduce_lr", step, reason=d["reason"], factor=self.c.lr_factor, lr_scale=self.lr_scale)
        elif d["action"] in ("stop_plateau", "stop_overfit"):
            self.stop_reason = d["action"]
            control.should_training_stop = True
            self.log("stop", step, reason=d["reason"], kind=d["action"], best_step=self.ctrl.best_step, best_metric=self.ctrl.best)
        self._save_state()

    def _probe_regression(self, step: int, res: dict[str, Any]) -> None:
        cur, best = res.get("probes"), self.best_flags
        if not cur or not best:
            return
        watch = ("acts_when_should_ask", "invalid_call", "out_of_screen", "parse_fail", "collapse")
        worse = {k: (best.get(k), cur.get(k)) for k in watch if k in cur and cur[k] is not None and best.get(k) is not None and cur[k] > best[k] + 0.1}
        if worse:
            self.log("warn", step, reason="behaviour probes got worse than at the best checkpoint", flags={k: {"best": v[0], "now": v[1]} for k, v in worse.items()})

    def _save_best(self, model, step: int, res: dict[str, Any]) -> None:
        if not self.c.select_best:
            return
        base = os.path.join(self.out, "best_metric")
        tmp = os.path.join(base, "adapter.tmp")
        shutil.rmtree(tmp, ignore_errors=True)
        os.makedirs(base, exist_ok=True)
        try:
            model.save_pretrained(tmp)
        except Exception as e:  # not a PEFT model: nothing to select
            self.log("warn", step, reason=f"could not save the best adapter: {e}")
            return
        final = os.path.join(base, "adapter")
        shutil.rmtree(final, ignore_errors=True)
        os.replace(tmp, final)
        with open(os.path.join(base, "best.json"), "w") as f:
            json.dump({"step": step, "metric": res["metric"], "probes": res.get("probes")}, f, indent=1, default=str)

    # ---- end of run

    def finalize(self, model, optimizer=None, lr_scheduler=None) -> dict[str, Any]:
        """After trainer.train(): final evaluation, load the best adapter by the task metric, write the report."""
        step = int(self.trainer.state.global_step) if self.trainer is not None else 0
        if self.evaluator is not None and self.last_eval_step != step and self.stop_reason not in ("supervisor_max_rollbacks", "supervisor_no_snapshot") and _finite_params(model):

            class _C:  # a stand-in control: the run is over, a stop request no longer matters
                should_training_stop = False

            class _S:
                global_step = step

            self._run_eval(model, _S, _C, None, None)
        selected = None
        best_dir = os.path.join(self.out, "best_metric", "adapter")
        if self.c.select_best and self.ctrl.best_step is not None and os.path.isdir(best_dir) and self.ctrl.best_step != step:
            try:
                from peft import set_peft_model_state_dict
                from safetensors.torch import load_file

                sd = load_file(os.path.join(best_dir, "adapter_model.safetensors"))
                set_peft_model_state_dict(model, sd)
                selected = self.ctrl.best_step
                self.log("select_best", step, reason=f"final weights replaced by the best adapter by task metric (step {selected}, metric {self.ctrl.best:.4f})")
            except Exception as e:
                self.log("warn", step, reason=f"could not load the best adapter: {e}")
        elif self.ctrl.best_step == step:
            selected = step
        assess = self.ctrl.assess(self.first_loss)
        summary = {"rollbacks": self.n_rollbacks, "lr_scale": self.lr_scale, "stop_reason": self.stop_reason, "best_step": self.ctrl.best_step, "best_metric": self.ctrl.best,
                   "selected_step": selected, "lr_reductions": self.ctrl.reductions, "evals": len(self.ctrl.history), "final_step": step, **assess}
        self.log("report", step, **summary)
        with open(os.path.join(self.out, "supervisor_report.json"), "w") as f:
            json.dump({**summary, "history": self.ctrl.history, "skipped_windows": [{k: v for k, v in w.items() if k != "ids"} for w in self.skipped]}, f, indent=1, default=str)
        self._save_state()
        try:
            from .curves import render

            render(self.out)
        except Exception as e:  # plotting must never fail a run
            self.log("warn", step, reason=f"curve rendering failed: {e}")
        return summary

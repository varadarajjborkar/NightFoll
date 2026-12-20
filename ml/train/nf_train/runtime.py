"""Training-run guards: wall-clock budget, disk watchdog, peak-memory report, metrics file."""

from __future__ import annotations

import json
import os
import shutil
import time
from pathlib import Path
from typing import Any

from transformers import TrainerCallback


class GuardCallback(TrainerCallback):
    """Stop training cleanly on wall-clock budget or low disk. Crash-like conditions set `stop_reason`."""

    def __init__(self, work_dir: str, max_runtime_s: float | None = None, min_free_disk_gb: float = 5.0):
        self.t0 = time.time()
        self.work_dir = work_dir
        self.max_runtime_s = max_runtime_s
        self.min_free_disk_gb = min_free_disk_gb
        self.stop_reason: str | None = None

    def _stop_at(self) -> float | None:
        # absolute wall-clock stop (epoch seconds in a file): fits a launched run under the host hard stop
        try:
            return float(Path(os.environ.get("NF_STOP_AT_FILE", "/workspace/train/STOP_TRAIN_AT")).read_text().split()[0])
        except (OSError, ValueError, IndexError):
            return None

    def _check(self, control):
        at = self._stop_at()
        if at is not None and time.time() > at:
            self.stop_reason = "time_budget"
            control.should_training_stop = True
        if self.max_runtime_s and time.time() - self.t0 > self.max_runtime_s:
            self.stop_reason = "time_budget"
            control.should_training_stop = True
        free = shutil.disk_usage(self.work_dir).free / 1e9
        if free < self.min_free_disk_gb:
            self.stop_reason = "disk_low"
            control.should_training_stop = True
            control.should_save = False  # do not write into a full disk
        return control

    def on_step_end(self, args, state, control, **kw):
        return self._check(control)


class StepTimer(TrainerCallback):
    """Wall time of every optimizer step (after the first `skip`, which pay for Triton autotune and allocator warm-up)."""

    def __init__(self, skip: int = 2):
        self.skip = skip
        self.t_last: float | None = None
        self.times: list[float] = []

    def on_train_begin(self, args, state, control, **kw):
        self.t_last = time.time()

    def on_step_end(self, args, state, control, **kw):
        now = time.time()
        if self.t_last is not None:
            self.times.append(now - self.t_last)
        self.t_last = now

    def summary(self, samples_per_step: int) -> dict[str, Any]:
        t = sorted(self.times[self.skip:])
        if not t:
            return {}
        med = t[len(t) // 2]
        return {"sec_per_step_median": med, "sec_per_step_mean": sum(t) / len(t), "steps_timed": len(t), "samples_per_step": samples_per_step,
                "sec_per_sample": med / max(1, samples_per_step), "first_steps_s": [round(x, 2) for x in self.times[: self.skip]]}


def peak_vram_gb() -> float:
    try:
        import torch

        if torch.cuda.is_available():
            return torch.cuda.max_memory_allocated() / 1e9
    except Exception:
        pass
    return 0.0


def write_metrics(out_dir: str, metrics: dict[str, Any]) -> str:
    Path(out_dir).mkdir(parents=True, exist_ok=True)
    p = os.path.join(out_dir, "metrics.json")
    if int(os.environ.get("RANK", "0")) != 0:  # torchrun: only rank 0 writes
        return p
    with open(p, "w") as f:
        json.dump(metrics, f, indent=1, sort_keys=True)
    return p


def expand(p: str) -> str:
    return os.path.expanduser(os.path.expandvars(p))

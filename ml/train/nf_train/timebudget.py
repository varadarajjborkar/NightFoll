"""Fixed wall-clock training budget, as in Karpathy's autoresearch: every run gets the same number of seconds.

`TimeBudget` starts its clock when training begins, stops training when the budget is spent, and exposes the
elapsed fraction. `BudgetTrainer` drives the learning-rate schedule from that fraction (linear warmup, cosine
decay) instead of from step counts, because with a time budget the number of steps is not known in advance.
"""

from __future__ import annotations

import math
import time

from torch.optim.lr_scheduler import LambdaLR
from transformers import Trainer, TrainerCallback


class TimeBudget(TrainerCallback):
    def __init__(self, seconds: float, warmup_frac: float = 0.03, final_frac: float = 0.0):
        self.seconds = float(seconds)
        self.warmup_frac = warmup_frac
        self.final_frac = final_frac
        self.t0: float | None = None
        self.stopped = False

    def on_train_begin(self, args, state, control, **kw):
        self.t0 = time.time()

    def progress(self) -> float:
        if self.t0 is None:
            return 0.0
        return min(1.0, (time.time() - self.t0) / self.seconds)

    def lr_factor(self, p: float | None = None) -> float:
        p = self.progress() if p is None else p
        if p < self.warmup_frac:
            return max(p / max(self.warmup_frac, 1e-9), 1e-3)
        q = (p - self.warmup_frac) / max(1.0 - self.warmup_frac, 1e-9)
        return self.final_frac + (1.0 - self.final_frac) * 0.5 * (1.0 + math.cos(math.pi * min(q, 1.0)))

    def on_step_end(self, args, state, control, **kw):
        if self.progress() >= 1.0:
            self.stopped = True
            control.should_training_stop = True
        return control


class BudgetTrainer(Trainer):
    """Trainer whose LR follows `budget.lr_factor()` (time based)."""

    def __init__(self, *args, budget: TimeBudget, **kw):
        self._budget = budget
        super().__init__(*args, **kw)

    def create_scheduler(self, num_training_steps: int, optimizer=None):
        opt = optimizer if optimizer is not None else self.optimizer
        self.lr_scheduler = LambdaLR(opt, lambda _step: self._budget.lr_factor())
        return self.lr_scheduler

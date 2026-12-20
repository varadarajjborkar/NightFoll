"""Suffix-only loss: run lm_head and the fp32 cross-entropy on the answer tokens only.

Why: Qwen3.5 has a 248k-token vocabulary. The default causal-LM loss materialises logits for every position and
upcasts them to fp32, so one 4.1k-token planner example (full 50-tool prompt) needs 4.1k x 248k x 4 B = 4.1 GB just
for the upcast (plus the same again for its gradient). The answer is 10 to 300 tokens. With left padding every row
ends with its answer, so the model forward gets `logits_to_keep=K+1` (K = longest answer in the batch) and only
those positions ever reach lm_head. This is a normal model forward, so it also works under DDP.

`SuffixLossMixin` plugs into any HF Trainer. Labels must be -100 everywhere except the answer suffix (see
`sft._suffix_labels` with left padding). Normalisation follows the HF convention: sum over answer tokens divided by
`num_items_in_batch` when the Trainer provides it (gradient accumulation), else a plain mean.
"""

from __future__ import annotations

import torch
import torch.nn.functional as F


def answer_window(labels: torch.Tensor) -> int:
    """K = number of trailing columns that contain every non -100 label (left padded rows)."""
    keep = labels != -100
    if not bool(keep.any()):
        return 1
    first = keep.int().argmax(dim=1)  # first answer column per row (0 for rows without answers)
    first = torch.where(keep.any(dim=1), first, torch.full_like(first, labels.size(1)))
    return int(labels.size(1) - first.min())


def suffix_ce_loss(outputs, labels: torch.Tensor, num_items_in_batch=None, **_) -> torch.Tensor:
    """outputs.logits: [B, K+1, V] for the last K+1 positions. labels: [B, T] full-length."""
    logits = outputs["logits"] if isinstance(outputs, dict) else outputs.logits
    k = logits.size(1) - 1
    tgt = labels[:, -k:].to(logits.device)
    pred = logits[:, :-1, :].float()
    reduction = "sum" if num_items_in_batch is not None else "mean"
    loss = F.cross_entropy(pred.reshape(-1, pred.size(-1)), tgt.reshape(-1), ignore_index=-100, reduction=reduction)
    if num_items_in_batch is not None:
        denom = num_items_in_batch.to(loss.device) if torch.is_tensor(num_items_in_batch) else num_items_in_batch
        loss = loss / denom
    return loss


class SuffixLossMixin:
    """Put first in the MRO: `class T(SuffixLossMixin, Trainer)` and pass `compute_loss_func=suffix_ce_loss`."""

    def compute_loss(self, model, inputs, return_outputs=False, num_items_in_batch=None):
        labels = inputs["labels"]
        k = answer_window(labels)
        inputs = {**inputs, "logits_to_keep": k + 1}
        return super().compute_loss(model, inputs, return_outputs=return_outputs, num_items_in_batch=num_items_in_batch)

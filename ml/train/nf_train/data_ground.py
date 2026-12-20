"""Grounding data: unified JSONL rows -> SFT examples and GRPO prompts.

Unified grounding row (produced by the data workstream, see docs/training-plan.md section 2):

    {"id": str, "image": "relative/or/absolute/path.jpg", "width": int, "height": int,
     "instruction": str,
     "bbox": [x0, y0, x1, y1]          # pixels in the ORIGINAL image
        or "bbox_norm": [x0, y0, x1, y1]   # fractions in [0, 1]
     "platform": "macos|windows|linux|web|android|ios",
     "app": str, "source": str, "split": "train|val|test"}

We convert boxes to Holo's [0, 1000] normalized space. The click target for SFT is the box center
(optionally jittered inside the box). Images are capped to `max_pixels` before they reach the model;
because coordinates are normalized, the cap does not change labels, but it must match serving.
"""

from __future__ import annotations

import hashlib
import os
import random
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterable

from .common import read_jsonl
from .preflight import cap_image_pixels
from .prompts import ground_answer, ground_messages, ground_prompt


@dataclass
class GroundRow:
    id: str
    image: str
    instruction: str
    bbox1000: list[float]
    platform: str = "unknown"
    app: str = ""
    source: str = ""
    split: str = "train"

    @property
    def center1000(self) -> tuple[int, int]:
        x0, y0, x1, y1 = self.bbox1000
        return round((x0 + x1) / 2), round((y0 + y1) / 2)


def to_bbox1000(row: dict[str, Any]) -> list[float]:
    if "bbox_norm" in row:
        b = [float(v) for v in row["bbox_norm"]]
        scale = [1000.0] * 4
    elif "bbox" in row:
        b = [float(v) for v in row["bbox"]]
        w, h = float(row["width"]), float(row["height"])
        scale = [1000.0 / w, 1000.0 / h, 1000.0 / w, 1000.0 / h]
    else:
        raise KeyError(f"row {row.get('id')} has neither bbox nor bbox_norm")
    out = [v * s for v, s in zip(b, scale)]
    x0, y0, x1, y1 = out
    out = [max(0.0, min(1000.0, min(x0, x1))), max(0.0, min(1000.0, min(y0, y1))),
           max(0.0, min(1000.0, max(x0, x1))), max(0.0, min(1000.0, max(y0, y1)))]
    if out[2] - out[0] <= 0 or out[3] - out[1] <= 0:
        raise ValueError(f"row {row.get('id')} has an empty box")
    return out


def load_rows(paths: Iterable[str], root: str = "", *, skip_bad: bool = True) -> list[GroundRow]:
    rows: list[GroundRow] = []
    bad = 0
    for p in paths:
        for r in read_jsonl(p):
            try:
                img = r["image"]
                if root and not os.path.isabs(img):
                    img = str(Path(root) / img)
                rows.append(
                    GroundRow(
                        id=str(r["id"]),
                        image=img,
                        instruction=str(r["instruction"]),
                        bbox1000=to_bbox1000(r),
                        platform=r.get("platform", "unknown"),
                        app=r.get("app", ""),
                        source=r.get("source", ""),
                        split=r.get("split", "train"),
                    )
                )
            except (KeyError, ValueError):
                bad += 1
                if not skip_bad:
                    raise
    if bad:
        print(f"[data_ground] skipped {bad} malformed rows")
    return rows


def frozen_holdout(platform: str | None, app: str | None, row_id: str) -> bool:
    """True if this row belongs to the apps sealed away for the autoresearch frozen metric (1 app in 20).

    The rule is hash based and independent of the training split seed, so ml/autoresearch/build_frozen_set.py
    and every trainer agree on it. Training code always drops these rows: the frozen metric can never be trained on.
    """
    key = f"frozen:{platform or 'unknown'}:{app or row_id}"
    return int(hashlib.sha256(key.encode()).hexdigest()[:8], 16) % 20 == 0


def drop_frozen(rows: list[GroundRow]) -> list[GroundRow]:
    keep = [r for r in rows if not frozen_holdout(r.platform, r.app, r.id)]
    if len(keep) != len(rows):
        print(f"[data_ground] dropped {len(rows) - len(keep)} rows from apps sealed for the frozen metric")
    return keep


def split_by_app(rows: list[GroundRow], val_frac: float = 0.07, seed: int = 0) -> tuple[list[GroundRow], list[GroundRow]]:
    """Hold out whole applications (by hash), never random samples: avoids screen leakage."""
    train, val = [], []
    for r in rows:
        key = f"{seed}:{r.platform}:{r.app or r.id}"
        h = int(hashlib.sha256(key.encode()).hexdigest()[:8], 16) / 0xFFFFFFFF
        (val if h < val_frac else train).append(r)
    return train, val


def balance_platforms(rows: list[GroundRow], weights: dict[str, float], seed: int = 0) -> list[GroundRow]:
    """Resample so platforms appear in the ratio of `weights` (relative), keeping every row of the rarest."""
    rng = random.Random(seed)
    by: dict[str, list[GroundRow]] = {}
    for r in rows:
        by.setdefault(r.platform, []).append(r)
    total_w = sum(weights.get(p, 0.0) for p in by) or 1.0
    # size of the final set is set by the platform that is scarcest relative to its weight
    cap = min(len(v) / (weights.get(p, 1e-9) / total_w) for p, v in by.items() if weights.get(p, 0) > 0)
    out: list[GroundRow] = []
    for p, v in by.items():
        w = weights.get(p, 0.0)
        if w <= 0:
            continue
        k = min(len(v), int(cap * w / total_w))
        out.extend(rng.sample(v, k))
    rng.shuffle(out)
    return out


def load_image(path: str, max_pixels: int, jitter: float = 0.0, rng: random.Random | None = None):
    """Open, convert to RGB, and cap pixels (optionally shrink by a random factor in [1-jitter, 1])."""
    from PIL import Image

    img = Image.open(path).convert("RGB")
    cap = max_pixels
    if jitter > 0:
        r = rng or random
        cap = int(max_pixels * (1.0 - jitter * r.random()))
    w, h = cap_image_pixels(img.width, img.height, cap)
    if (w, h) != img.size:
        img = img.resize((w, h), Image.LANCZOS)
    return img


class GroundSFTDataset:
    """Map-style dataset yielding {'messages', 'image', 'answer'} lazily (images load on access)."""

    def __init__(self, rows: list[GroundRow], max_pixels: int, scale_jitter: float = 0.3, point_jitter: float = 0.0, seed: int = 0):
        self.rows = rows
        self.max_pixels = max_pixels
        self.scale_jitter = scale_jitter
        self.point_jitter = point_jitter
        self.rng = random.Random(seed)

    def __len__(self) -> int:
        return len(self.rows)

    def target(self, r: GroundRow) -> tuple[int, int]:
        x0, y0, x1, y1 = r.bbox1000
        if self.point_jitter <= 0:
            return r.center1000
        # jitter inside the central region of the box so the label always stays a hit
        j = self.point_jitter
        cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
        hx, hy = (x1 - x0) / 2 * j, (y1 - y0) / 2 * j
        return round(cx + self.rng.uniform(-hx, hx)), round(cy + self.rng.uniform(-hy, hy))

    def __getitem__(self, i: int) -> dict[str, Any]:
        r = self.rows[i]
        img = load_image(r.image, self.max_pixels, self.scale_jitter, self.rng)
        x, y = self.target(r)
        return {"messages": ground_messages(r.instruction, img), "image": img, "answer": ground_answer(x, y), "id": r.id}


def grpo_dataset(rows: list[GroundRow], max_pixels: int, limit: int | None = None):
    """A HF `datasets.Dataset` for TRL GRPOTrainer.

    Stored columns are light (paths, text, boxes). `prompt` (plain user text; TRL inserts the image
    block before it) and `image` (capped PIL) are produced lazily on access via `with_transform`.
    Extra columns (bbox, id, platform) reach the reward functions as keyword arguments.
    """
    from datasets import Dataset

    sel = rows[:limit] if limit else rows
    base = Dataset.from_dict(
        {
            "id": [r.id for r in sel],
            "image_path": [r.image for r in sel],
            "instruction": [r.instruction for r in sel],
            "bbox": [r.bbox1000 for r in sel],
            "platform": [r.platform for r in sel],
        }
    )

    def transform(batch: dict[str, list]) -> dict[str, list]:
        out = dict(batch)
        out["prompt"] = [[{"role": "user", "content": ground_prompt(t)}] for t in batch["instruction"]]
        out["image"] = [load_image(p, max_pixels) for p in batch["image_path"]]
        return out

    return base.with_transform(transform)

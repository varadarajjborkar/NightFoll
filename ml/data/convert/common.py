"""Shared pieces of the NightFoll data converters.

Unified grounding row (JSONL, one object per line), a superset of what
ml/train/nf_train/data_ground.py reads (`image`, `width`, `height`, `instruction`, `bbox`,
`bbox_norm`, `platform`, `app`, `source`, `split`):

  id, image (path relative to the data root), width, height, instruction,
  bbox [x0,y0,x1,y1] pixels of the original image,
  bbox_norm [x0,y0,x1,y1] fractions in [0,1] (what the trainer multiplies by 1000),
  bbox1000 [x0,y0,x1,y1] in the 0-1000 space (informational),
  role (accessibility role or element category, may be ""), text (element text if known),
  platform (macos|windows|linux|web), app, source, license, split (train|val|test), phash (hex)

Unified trajectory row:

  id, task, platform, app, source, license, screen_width, screen_height, completed,
  steps: [{index, screenshot (relative path), thought, action: {name, arguments}, raw_action}]
  Actions use the spec/tools.json vocabulary (ui_click, ui_type, ui_key, ui_scroll, plus
  `ui_drag` and `ui_move` marked as extensions, and `finish`). Click and drag coordinates are
  pixels of the screenshot together with `x1000`/`y1000` normalized copies.
"""

from __future__ import annotations

import json
import os
from collections import Counter
from pathlib import Path
from typing import Iterable, Iterator

DEFAULT_ROOT = Path(os.environ.get("NF_DATA_ROOT", "~/nightfoll-data")).expanduser()


MIN_AVAIL_MB = int(os.environ.get("NF_MIN_AVAIL_MB", "2500"))
_RAM = {"t": 0.0, "mb": None}


def windows_available_mb() -> int | None:
    """Available RAM on the Windows host (from WSL), cached for 20 s. None when not on WSL or unreadable."""
    import shutil
    import subprocess
    import time
    if _RAM["t"] and time.time() - _RAM["t"] < 20:
        return _RAM["mb"]
    ps = shutil.which("powershell.exe")
    v = None
    if ps:
        try:
            out = subprocess.run([ps, "-NoProfile", "-Command", "[int](Get-Counter '\\Memory\\Available MBytes').CounterSamples.CookedValue"],
                                 stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=20).stdout.strip()
            v = int(out)
        except (ValueError, subprocess.SubprocessError, OSError):
            v = None
    _RAM.update(t=time.time(), mb=v)
    return v


def ram_guard() -> None:
    """Block while Windows available RAM is under NF_MIN_AVAIL_MB (default 2500). Same guard as fetch.py."""
    import time
    while True:
        v = windows_available_mb()
        if v is None or v >= MIN_AVAIL_MB:
            return
        print(f"paused: Windows available RAM {v} MB < {MIN_AVAIL_MB} MB", flush=True)
        _RAM["t"] = 0.0
        time.sleep(30)


def open_image_size(path: Path) -> tuple[int, int]:
    from PIL import Image
    with Image.open(path) as im:
        return im.size


def phash_hex(img) -> str:
    """64-bit perceptual hash (DCT) as 16 hex chars. Accepts a PIL image."""
    import imagehash
    return str(imagehash.phash(img, hash_size=8))


def drop_cache(path) -> None:
    """fsync and drop the page cache of one file (see fetch.drop_cache)."""
    try:
        fd = os.open(path, os.O_RDONLY)
        try:
            os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
        finally:
            os.close(fd)
    except (OSError, AttributeError):
        pass


def phash_file(path: Path) -> str | None:
    from PIL import Image, ImageFile
    ram_guard()
    ImageFile.LOAD_TRUNCATED_IMAGES = True
    try:
        with Image.open(path) as im:
            im.draft("RGB", (256, 256))  # fast JPEG downscale
            h = phash_hex(im.convert("RGB"))
        drop_cache(path)
        return h
    except Exception:  # noqa: BLE001
        return None


def hamming(a: int, b: int) -> int:
    return bin(a ^ b).count("1")


class LeakGuard:
    """Rejects training images whose perceptual hash is within `max_dist` bits of an eval image.

    Eval hashes live in <root>/eval_hashes.jsonl, one {"set", "id", "phash"} per line, built by
    eval_hashes.py. With no hash file the guard refuses to run unless allow_missing is set.
    """

    def __init__(self, root: Path, max_dist: int = 4, allow_missing: bool = False):
        import numpy as np
        self.np = np
        self.max_dist = max_dist
        p = root / "eval_hashes.jsonl"
        hashes, self.sets = [], []
        if p.exists():
            for line in open(p):
                d = json.loads(line)
                hashes.append(int(d["phash"], 16))
                self.sets.append(d["set"])
        elif not allow_missing:
            raise SystemExit(f"{p} missing: run eval_hashes.py first (or pass --allow-no-eval-hashes)")
        self.arr = np.array(hashes, dtype=np.uint64)
        self.hits: Counter = Counter()
        self.checked = 0

    def leaks(self, phash: str | None) -> str | None:
        """Return the eval set name when the image matches one, else None."""
        if phash is None or len(self.arr) == 0:
            return None
        self.checked += 1
        x = self.arr ^ self.np.uint64(int(phash, 16))
        # popcount via bit tricks
        x = x - ((x >> self.np.uint64(1)) & self.np.uint64(0x5555555555555555))
        x = (x & self.np.uint64(0x3333333333333333)) + ((x >> self.np.uint64(2)) & self.np.uint64(0x3333333333333333))
        x = (x + (x >> self.np.uint64(4))) & self.np.uint64(0x0F0F0F0F0F0F0F0F)
        d = (x * self.np.uint64(0x0101010101010101)) >> self.np.uint64(56)
        i = int(d.argmin())
        if int(d[i]) <= self.max_dist:
            self.hits[self.sets[i]] += 1
            return self.sets[i]
        return None


def clamp_box(b: list[float], w: int, h: int) -> list[float] | None:
    x0, y0, x1, y1 = b
    x0, x1 = sorted((x0, x1))
    y0, y1 = sorted((y0, y1))
    x0, y0 = max(0.0, x0), max(0.0, y0)
    x1, y1 = min(float(w), x1), min(float(h), y1)
    if x1 - x0 < 1 or y1 - y0 < 1:
        return None
    return [x0, y0, x1, y1]


def grounding_row(*, id: str, image: str, width: int, height: int, instruction: str, bbox_px: list[float],
                  platform: str, app: str, source: str, license: str, split: str = "train",
                  role: str = "", text: str = "", phash: str | None = None) -> dict | None:
    box = clamp_box([float(v) for v in bbox_px], width, height)
    if box is None or not instruction.strip():
        return None
    x0, y0, x1, y1 = box
    return {
        "id": id, "image": image, "width": width, "height": height, "instruction": instruction.strip(),
        "bbox": [round(v, 1) for v in box],
        "bbox_norm": [round(x0 / width, 5), round(y0 / height, 5), round(x1 / width, 5), round(y1 / height, 5)],
        "bbox1000": [round(1000 * x0 / width, 1), round(1000 * y0 / height, 1),
                     round(1000 * x1 / width, 1), round(1000 * y1 / height, 1)],
        "role": role, "text": text, "platform": platform, "app": app, "source": source,
        "license": license, "split": split, "phash": phash or "",
    }


class JsonlWriter:
    def __init__(self, path: Path):
        path.parent.mkdir(parents=True, exist_ok=True)
        self.f = open(path, "w")
        self.n = 0
        self.stats: Counter = Counter()

    def write(self, row: dict, key_fields: Iterable[str] = ("platform", "app", "source")) -> None:
        ram_guard()
        self.f.write(json.dumps(row, ensure_ascii=False) + "\n")
        self.n += 1
        for k in key_fields:
            self.stats[f"{k}={row.get(k, '')}"] += 1

    def close(self) -> None:
        self.f.close()


def read_jsonl(path: Path) -> Iterator[dict]:
    with open(path) as f:
        for line in f:
            if line.strip():
                yield json.loads(line)


def write_card(path: Path, title: str, stats: Counter, extra: dict) -> None:
    """Dataset card as JSON (counts per platform, app and source plus extras)."""
    groups: dict[str, dict[str, int]] = {}
    for k, v in stats.items():
        g, _, val = k.partition("=")
        groups.setdefault(g, {})[val] = v
    for g in groups:
        groups[g] = dict(sorted(groups[g].items(), key=lambda kv: -kv[1]))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"title": title, **extra, "counts": groups}, indent=1, ensure_ascii=False) + "\n")

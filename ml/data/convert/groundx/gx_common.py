"""Shared pieces of the grounding-v2 converters (tiny targets, clean labels, functional instructions).

Row format: the unified grounding row of ml/data/convert/common.py (grounding_row) plus
  inst_type   kind of instruction as the source gives it (functional, icon, description, intent, ...)
  size_bucket tiny (<0.1 % of the screen), small (<1 %), medium (<5 %), large (the rest)
  crowd       number of other annotated boxes of similar size near this one (look-alike neighbours, 0 when unknown)
  image_job   kernel job whose output folder holds `image` (images/<ab>/<hash>.jpg, long side <= 1536, JPEG q85)
`width`, `height` and `bbox` are in the stored (resized) pixel space, `bbox_norm` is scale free.
"""
from __future__ import annotations

import hashlib
import io
import json
import math
import random
import re
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from common import LeakGuard, clamp_box, grounding_row, phash_hex  # noqa: E402

MAX_SIDE = 1536
WEIGHTS = {"tiny": 3.0, "small": 2.0, "medium": 1.0, "large": 0.4}


def bucket(frac: float) -> str:
    return "tiny" if frac < 0.001 else "small" if frac < 0.01 else "medium" if frac < 0.05 else "large"


def iou(a, b) -> float:
    ix = max(0.0, min(a[2], b[2]) - max(a[0], b[0]))
    iy = max(0.0, min(a[3], b[3]) - max(a[1], b[1]))
    inter = ix * iy
    u = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter
    return inter / u if u > 0 else 0.0


def crowd_counts(boxes: list[list[float]]) -> list[int]:
    """For each box, how many other boxes have a similar size (within 2x per side) and a centre within 4 diagonals."""
    out = []
    for i, a in enumerate(boxes):
        aw, ah = max(a[2] - a[0], 1e-6), max(a[3] - a[1], 1e-6)
        cx, cy, diag = (a[0] + a[2]) / 2, (a[1] + a[3]) / 2, math.hypot(aw, ah)
        n = 0
        for j, b in enumerate(boxes):
            if i == j:
                continue
            bw, bh = max(b[2] - b[0], 1e-6), max(b[3] - b[1], 1e-6)
            if 0.5 <= bw / aw <= 2 and 0.5 <= bh / ah <= 2 and math.hypot((b[0] + b[2]) / 2 - cx, (b[1] + b[3]) / 2 - cy) <= 4 * diag:
                n += 1
        out.append(n)
    return out


def bad_box(box, w: int, h: int) -> str | None:
    """Automatic label filter on the geometry: degenerate, whole-window, thin or off-screen boxes."""
    x0, y0, x1, y1 = box
    bw, bh = x1 - x0, y1 - y0
    if bw < 3 or bh < 3:
        return "degenerate"
    if x0 < -0.02 * w or y0 < -0.02 * h or x1 > 1.02 * w or y1 > 1.02 * h:
        return "outside"
    frac = bw * bh / (w * h)
    if frac > 0.35 or (bw > 0.9 * w and bh > 0.5 * h):
        return "whole_window"
    if max(bw / bh, bh / bw) > 40:
        return "thin"
    return None


# instructions that ask the model to read or identify something instead of clicking it
NON_ACTION = re.compile(r"^\W*(identify|determine|verify|read|find out|look at|note|see (which|what)|view (which|what)|"
                        r"check (which|what|whether|if|the (current|status|value))|observe|inspect|tell|confirm which|locate which)\b", re.I)


def bad_text(t: str) -> str | None:
    t = (t or "").strip()
    if len(t) < 3:
        return "short"
    if len(t) > 400:
        return "long"
    if NON_ACTION.match(t):
        return "non_action"
    return None


def flat_box(im, box, thresh: float = 3.0) -> bool:
    """True when the pixels under the box are almost uniform: a ghost element (hidden, scrolled away or covered by another window)."""
    from PIL import ImageStat
    x0, y0, x1, y1 = [int(round(v)) for v in box]
    x0, y0 = max(x0, 0), max(y0, 0)
    x1, y1 = min(x1, im.width), min(y1, im.height)
    if x1 - x0 < 2 or y1 - y0 < 2:
        return True
    st = ImageStat.Stat(im.crop((x0, y0, x1, y1)).convert("RGB"))
    return max(st.stddev) < thresh


def pick(rng: random.Random, items: list, weights: list[float], k: int) -> list:
    """Weighted sampling without replacement (Efraimidis-Spirakis)."""
    keys = sorted(((rng.random() ** (1.0 / max(w, 1e-9)), i) for i, w in enumerate(weights)), reverse=True)
    return [items[i] for _, i in keys[:k]]


def drop_ambiguous(cands: list[dict]) -> tuple[list[dict], int]:
    """Same instruction text on two clearly different boxes of one image: the label is ambiguous, drop all of them."""
    by: dict[str, list[dict]] = {}
    for c in cands:
        by.setdefault(c["instruction"].strip().lower(), []).append(c)
    keep, n = [], 0
    for v in by.values():
        if len(v) > 1 and any(iou(v[0]["box"], o["box"]) < 0.5 for o in v[1:]):
            n += len(v)
            continue
        keep.append(v[0])
    return keep, n


class Sink:
    """Collects rows for one source, saves resized JPEGs, keeps drop and distribution counts."""

    def __init__(self, out: Path, job: str, name: str, license: str, guard: LeakGuard, seed: int = 0):
        self.out, self.job, self.name, self.license, self.guard = out, job, name, license, guard
        (out / "images").mkdir(parents=True, exist_ok=True)
        self.f = open(out / f"{name}.jsonl", "w")
        self.rows = 0
        self.drop: Counter = Counter()
        self.dist: Counter = Counter()
        self.seen: list[int] = []
        self.rng = random.Random(seed)

    def near_dup(self, ph: str) -> bool:
        v = int(ph, 16)
        for s in self.seen[-4000:]:
            if bin(s ^ v).count("1") <= 1:
                return True
        self.seen.append(v)
        return False

    def image_ok(self, im) -> tuple[str | None, str | None]:
        """phash, then (hash, reason): reason is leak_<set> or near_duplicate or None."""
        small = im.copy()
        small.draft("RGB", (256, 256))
        ph = phash_hex(small.convert("RGB"))
        leak = self.guard.leaks(ph)
        if leak:
            return ph, f"leak_{leak}"
        if self.near_dup(ph):
            return ph, "near_duplicate"
        return ph, None

    def save_image(self, im, key: str) -> tuple[str, int, int, float]:
        w, h = im.size
        s = min(1.0, MAX_SIDE / max(w, h))
        if s < 1.0:
            im = im.resize((round(w * s), round(h * s)))
        hh = hashlib.sha1(key.encode()).hexdigest()
        rel = f"images/{hh[:2]}/{hh[2:18]}.jpg"
        p = self.out / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        im.convert("RGB").save(p, "JPEG", quality=85)
        return rel, im.size[0], im.size[1], s

    def add(self, *, rid: str, rel: str, w: int, h: int, scale: float, c: dict, platform: str, app: str, phash: str, split: str) -> bool:
        x0, y0, x1, y1 = [v * scale for v in c["box"]]
        row = grounding_row(id=rid, image=rel, width=w, height=h, instruction=c["instruction"], bbox_px=[x0, y0, x1, y1], platform=platform,
                            app=app, source=self.name, license=self.license, split=split, role=c.get("role", ""), text=c.get("text", ""), phash=phash)
        if row is None:
            self.drop["bad_row"] += 1
            return False
        frac = (row["bbox_norm"][2] - row["bbox_norm"][0]) * (row["bbox_norm"][3] - row["bbox_norm"][1])
        row.update(inst_type=c.get("inst_type", ""), size_bucket="point" if c.get("point") else bucket(frac), crowd=int(c.get("crowd", 0)), image_job=self.job)
        self.f.write(json.dumps(row, ensure_ascii=False) + "\n")
        self.rows += 1
        self.dist[row["size_bucket"]] += 1
        self.dist[f"type={row['inst_type']}"] += 1
        self.dist[f"platform={platform}"] += 1
        return True

    def close(self, extra: dict | None = None) -> dict:
        self.f.close()
        card = {"source": self.name, "license": self.license, "rows": self.rows, "dropped": dict(self.drop), "dist": dict(self.dist),
                "leak_checked_images": self.guard.checked, "leak_hits": dict(self.guard.hits)}
        card.update(extra or {})
        (self.out / f"{self.name}.card.json").write_text(json.dumps(card, indent=1))
        return card


def split_of(key: str) -> str:
    return "val" if int(hashlib.sha256(key.encode()).hexdigest()[:8], 16) / 0xFFFFFFFF < 0.03 else "train"


def open_img(data):
    """PIL image from raw bytes or from a parquet image struct {bytes, path}."""
    from PIL import Image, ImageFile
    ImageFile.LOAD_TRUNCATED_IMAGES = True
    if isinstance(data, dict):
        data = data["bytes"]
    return Image.open(io.BytesIO(data))


def download(repo: str, filename: str, dest: Path, token: str | None = None) -> Path:
    from huggingface_hub import hf_hub_download
    return Path(hf_hub_download(repo, filename, repo_type="dataset", local_dir=str(dest), token=token))


class RemoteConcat(io.RawIOBase):
    """Read-only seekable view over one or more Hugging Face files joined end to end (a split zip is the plain concatenation of
    its parts), fetched by range request through HfFileSystem. zipfile.ZipFile(RemoteConcat(...)) reads the central directory
    and single members without downloading the archive. One instance per thread (the underlying handles keep a read position)."""

    def __init__(self, repo: str, files: list[str], token: str | None = None):
        from huggingface_hub import HfFileSystem
        fs = HfFileSystem(token=token)
        self.handles = [fs.open(f"datasets/{repo}/{f}", "rb", block_size=1 << 20) for f in files]
        self.sizes = [h.size for h in self.handles]
        self.total = sum(self.sizes)
        self.pos = 0

    def seekable(self) -> bool:
        return True

    def readable(self) -> bool:
        return True

    def tell(self) -> int:
        return self.pos

    def seek(self, off: int, whence: int = 0) -> int:
        self.pos = off if whence == 0 else self.pos + off if whence == 1 else self.total + off
        return self.pos

    def read(self, n: int = -1) -> bytes:
        if n < 0:
            n = self.total - self.pos
        out = []
        while n > 0 and self.pos < self.total:
            o, i = self.pos, 0
            while o >= self.sizes[i]:
                o -= self.sizes[i]
                i += 1
            h = self.handles[i]
            h.seek(o)
            d = h.read(min(n, self.sizes[i] - o))
            if not d:
                break
            out.append(d)
            self.pos += len(d)
            n -= len(d)
        return b"".join(out)

    def readinto(self, b) -> int:
        d = self.read(len(b))
        b[:len(d)] = d
        return len(d)

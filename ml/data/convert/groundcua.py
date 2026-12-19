#!/usr/bin/env python3
"""GroundCUA (MIT) -> unified grounding JSONL.

Input : <root>/raw/<dataset>/data/<App>/<sha>.json (list of elements) and images/<App>/<sha>.png
        dataset is `groundcua` (laptop) or `groundcua_sample` (Mac, three apps)
Output: <root>/processed/grounding/groundcua.jsonl (+ card)
Elements without text are skipped (nothing to say in an instruction). At most --max-per-image
elements are kept per screenshot (deterministic sample) so dense screens do not dominate.
The platform is tagged `desktop`: GroundCUA does not record the OS per screenshot.
Hashing and size reading run in a small process pool (default 4).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
from collections import Counter
from multiprocessing import Pool
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, JsonlWriter, LeakGuard, grounding_row, open_image_size, phash_file, write_card  # noqa: E402

LICENSE = "MIT"


def probe(path: str):
    p = Path(path)
    if not p.exists():
        return path, None
    try:
        w, h = open_image_size(p)
    except Exception:  # noqa: BLE001
        return path, None
    return path, (w, h, phash_file(p))


def split_of(app: str) -> str:
    return "val" if int(hashlib.sha256(("groundcua:" + app).encode()).hexdigest()[:8], 16) / 0xFFFFFFFF < 0.04 else "train"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--dataset", default="groundcua")
    ap.add_argument("--max-per-image", type=int, default=60)
    ap.add_argument("--procs", type=int, default=4)
    ap.add_argument("--limit-images", type=int, default=0)
    ap.add_argument("--allow-no-eval-hashes", action="store_true")
    a = ap.parse_args()
    root = a.root.expanduser()
    base = root / "raw" / a.dataset
    guard = LeakGuard(root, allow_missing=a.allow_no_eval_hashes)
    ann = sorted(base.glob("data/*/*.json"))
    if a.limit_images:
        ann = ann[: a.limit_images]
    imgs = [str(base / "images" / p.parent.name / (p.stem + ".png")) for p in ann]
    out = JsonlWriter(root / "processed/grounding/groundcua.jsonl")
    drop: Counter = Counter()
    rng = random.Random(0)
    with Pool(a.procs) as pool:
        for (ipath, info), jp in zip(pool.imap(probe, imgs, chunksize=16), ann):
            app = jp.parent.name
            if info is None:
                drop["missing_image"] += 1
                continue
            w, h, ph = info
            leak = guard.leaks(ph)
            if leak:
                drop[f"leak_{leak}"] += 1
                continue
            els = [e for e in json.load(open(jp)) if (e.get("text") or "").strip() and len(e["text"]) <= 160]
            if len(els) > a.max_per_image:
                els = rng.sample(els, a.max_per_image)
            rel = str(Path(ipath).relative_to(root))
            for ei, e in enumerate(els):
                row = grounding_row(id=f"groundcua:{e.get('id') or jp.stem[:16] + ':' + str(ei)}", image=rel, width=w, height=h, instruction=e["text"],
                                    bbox_px=e["bbox"], platform="desktop", app=app, source="groundcua",
                                    license=LICENSE, split=split_of(app), role=e.get("category", ""),
                                    text=e["text"], phash=ph)
                if row is None:
                    drop["bad_row"] += 1
                    continue
                out.write(row)
    out.close()
    write_card(root / "processed/grounding/groundcua.card.json", "GroundCUA grounding", out.stats,
               {"rows": out.n, "dropped": dict(drop), "license": LICENSE, "leak_checked_images": guard.checked,
                "max_per_image": a.max_per_image})
    print(f"groundcua: {out.n} rows, dropped {dict(drop)}")


if __name__ == "__main__":
    main()

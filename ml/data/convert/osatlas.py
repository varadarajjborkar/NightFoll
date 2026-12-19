#!/usr/bin/env python3
"""OS-Atlas macOS slice -> unified grounding JSONL.

Input : <root>/raw/osatlas_macos/desktop_domain/macos_splited.json, images in <root>/x/osatlas_macos/osatlas_macos
Output: <root>/processed/grounding/osatlas_macos.jsonl and a card next to it.
Each AX element becomes one row: instruction = the element's AX label, role = AX role.
The zip stores each screenshot many times (4,441 entries for 1,313 files), so identical
elements are deduplicated. Elements whose box leaves the image by more than 2 percent are dropped (61 known noisy rows).
"""
from __future__ import annotations

import argparse
import hashlib
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, JsonlWriter, LeakGuard, grounding_row, open_image_size, phash_file, write_card  # noqa: E402

LICENSE = "Apache-2.0"


def split_of(key: str) -> str:
    return "val" if int(hashlib.sha256(key.encode()).hexdigest()[:8], 16) / 0xFFFFFFFF < 0.03 else "train"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--allow-no-eval-hashes", action="store_true")
    a = ap.parse_args()
    root = a.root.expanduser()
    meta = json.load(open(root / "raw/osatlas_macos/desktop_domain/macos_splited.json"))
    imgdir = root / "x/osatlas_macos/osatlas_macos"
    guard = LeakGuard(root, allow_missing=a.allow_no_eval_hashes)
    out = JsonlWriter(root / "processed/grounding/osatlas_macos.jsonl")
    drop = Counter()
    seen: set = set()
    cache: dict[str, tuple[int, int, str | None, str | None]] = {}
    for n, e in enumerate(meta):
        if a.limit and n >= a.limit:
            break
        name = e["img_filename"]
        p = imgdir / name
        if name not in cache:
            if not p.is_file():
                cache[name] = (0, 0, None, None)
            else:
                w, h = open_image_size(p)
                ph = phash_file(p)
                cache[name] = (w, h, ph, guard.leaks(ph))
        w, h, ph, leak = cache[name]
        if w == 0:
            drop["missing_image"] += 1
            continue
        if leak:
            drop[f"leak_{leak}"] += 1
            continue
        for i, el in enumerate(e["elements"]):
            b = el["bbox"]
            if min(b) < -0.02 or max(b) > 1.02:
                drop["bbox_outside"] += 1
                continue
            key = (name, el['instruction'], tuple(round(v, 4) for v in b))
            if key in seen:
                drop['duplicate_element'] += 1
                continue
            seen.add(key)
            row = grounding_row(
                id=f"osatlas_macos:{name}:{n}:{i}", image=f"x/osatlas_macos/osatlas_macos/{name}", width=w, height=h,
                instruction=el["instruction"], bbox_px=[b[0] * w, b[1] * h, b[2] * w, b[3] * h],
                platform="macos", app="", source="osatlas_macos", license=LICENSE,
                split=split_of(name), role=el.get("data_type", ""), text=el["instruction"], phash=ph)
            if row is None:
                drop["bad_row"] += 1
                continue
            out.write(row)
    out.close()
    write_card(root / "processed/grounding/osatlas_macos.card.json", "OS-Atlas macOS grounding", out.stats,
               {"rows": out.n, "dropped": dict(drop), "license": LICENSE, "leak_checked_images": guard.checked})
    print(f"osatlas_macos: {out.n} rows, dropped {dict(drop)}")


if __name__ == "__main__":
    main()

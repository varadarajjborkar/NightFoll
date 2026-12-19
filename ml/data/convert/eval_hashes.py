#!/usr/bin/env python3
"""Perceptual hashes of every eval-only image, used to keep training data clean.

Output: <root>/eval_hashes.jsonl with {"set", "id", "phash"} per image. Sets covered:
ScreenSpot-v2, ScreenSpot-Pro, UI-Vision, OSWorld-G (embedded in parquet), AgentNetBench.
Images that cannot be opened are listed in <root>/eval_hashes.skipped.txt, never silently dropped.

  python3 -I ml/data/convert/eval_hashes.py [--root ~/nightfoll-data]
"""
from __future__ import annotations

import argparse
import io
import json
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, phash_file, phash_hex  # noqa: E402

IMG = {".png", ".jpg", ".jpeg", ".webp"}


def dir_hashes(set_name: str, base: Path, out, skipped: list[str]) -> int:
    n = 0
    if not base.exists():
        skipped.append(f"{set_name}: directory missing {base}")
        return 0
    for p in sorted(base.rglob("*")):
        if p.suffix.lower() in IMG:
            h = phash_file(p)
            if h is None:
                skipped.append(f"{set_name}: {p}")
                continue
            out.write(json.dumps({"set": set_name, "id": str(p.relative_to(base)), "phash": h}) + "\n")
            n += 1
    return n


def parquet_hashes(set_name: str, base: Path, out, skipped: list[str]) -> int:
    import pyarrow.parquet as pq
    from PIL import Image
    n = 0
    for f in sorted(base.rglob("*.parquet")):
        pf = pq.ParquetFile(f)
        for batch in pf.iter_batches(batch_size=32, columns=["id", "image"]):
            for row in batch.to_pylist():
                try:
                    im = Image.open(io.BytesIO(row["image"]["bytes"])).convert("RGB")
                    out.write(json.dumps({"set": set_name, "id": str(row["id"]), "phash": phash_hex(im)}) + "\n")
                    n += 1
                except Exception:  # noqa: BLE001
                    skipped.append(f"{set_name}: {row.get('id')}")
    return n


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    a = ap.parse_args()
    root = a.root.expanduser()
    skipped: list[str] = []
    counts = {}
    with open(root / "eval_hashes.jsonl", "w") as out:
        counts["screenspot_v2"] = dir_hashes("screenspot_v2", root / "x/screenspot_v2", out, skipped)
        counts["screenspot_pro"] = dir_hashes("screenspot_pro", root / "raw/screenspot_pro/images", out, skipped)
        counts["ui_vision"] = dir_hashes("ui_vision", root / "raw/ui_vision/images", out, skipped)
        counts["agentnetbench"] = dir_hashes("agentnetbench", root / "x/agentnetbench", out, skipped)
        counts["osworld_g"] = parquet_hashes("osworld_g", root / "raw/osworld_g", out, skipped)
    (root / "eval_hashes.skipped.txt").write_text("\n".join(skipped) + ("\n" if skipped else ""))
    print(json.dumps(counts), "skipped", len(skipped))


if __name__ == "__main__":
    main()

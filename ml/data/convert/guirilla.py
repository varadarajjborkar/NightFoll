#!/usr/bin/env python3
"""GUIrilla-Task (CC-BY-NC-4.0, non-commercial, macOS) -> unified grounding JSONL.

Input : <root>/raw/<dataset>/data/{train,test}-*.parquet, dataset is `guirilla_task` (train) or `guirilla_test`
Output: <root>/processed/grounding/guirilla_{train,test}.jsonl, window crops in <root>/x/guirilla/<split>/
Only click tasks are converted. `element_data.bbox` is relative to the app window, so rows use the
`image_cropped` (window) image and the box as is; when the crop is scaled against the window size
reported by the AX tree (retina) the box is scaled by the same factor. The test split is eval only and
is written to its own file with split=test. Instruction is the cleaned `task`; text is the AX label hint.
"""
from __future__ import annotations

import argparse
import ast
import hashlib
import io
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, JsonlWriter, LeakGuard, drop_cache, grounding_row, phash_hex, write_card  # noqa: E402

LICENSE = "CC-BY-NC-4.0"


def loads_lenient(text):
    """Test split stores JSON, train split stores Python reprs (single quotes, None, True)."""
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        return ast.literal_eval(text)


def main() -> None:
    import pyarrow.parquet as pq
    from PIL import Image
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--split", choices=["train", "test"], default="train")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--allow-no-eval-hashes", action="store_true")
    a = ap.parse_args()
    root = a.root.expanduser()
    ds = "guirilla_task" if a.split == "train" else "guirilla_test"
    files = sorted((root / "raw" / ds / "data").glob(f"{a.split}-*.parquet"))
    guard = LeakGuard(root, allow_missing=a.allow_no_eval_hashes) if a.split == "train" else None
    imgdir = root / "x/guirilla" / a.split
    imgdir.mkdir(parents=True, exist_ok=True)
    out = JsonlWriter(root / f"processed/grounding/guirilla_{a.split}.jsonl")
    drop: Counter = Counter()
    seen = 0
    for f in files:
        for batch in pq.ParquetFile(f).iter_batches(batch_size=16):
            for r in batch.to_pylist():
                if a.limit and seen >= a.limit:
                    break
                seen += 1
                if not str(r["action"]).startswith("left click"):
                    drop["not_click"] += 1
                    continue
                try:
                    ed = loads_lenient(r["element_data"])
                    box = [float(v) for v in ed["bbox"]]
                    win_w = float(str(loads_lenient(r["accessibility"])["size"]).split(";")[0])
                except (ValueError, KeyError, TypeError, SyntaxError):
                    drop["bad_metadata"] += 1
                    continue
                raw = r["image_cropped"]["bytes"]
                im = Image.open(io.BytesIO(raw)).convert("RGB")
                w, h = im.size
                k = w / win_w if win_w else 1.0
                box = [v * k for v in box]
                digest = hashlib.sha256(raw).hexdigest()[:20]
                ph = phash_hex(im)
                if guard and (leak := guard.leaks(ph)):
                    drop[f"leak_{leak}"] += 1
                    continue
                path = imgdir / f"{digest}.png"
                if not path.exists():
                    im.save(path)
                    drop_cache(path)
                row = grounding_row(id=f"guirilla_{a.split}:{r['screen_id']}:{seen}", image=f"x/guirilla/{a.split}/{digest}.png",
                                    width=w, height=h, instruction=r["task"], bbox_px=box, platform="macos",
                                    app=r["app_name"], source=f"guirilla_{a.split}", license=LICENSE, split=a.split,
                                    role=r.get("element_category", "") or ed.get("role", ""),
                                    text=ed.get("description") or r.get("raw_task", ""), phash=ph)
                if row is None:
                    drop["bad_row"] += 1
                    continue
                out.write(row)
    out.close()
    write_card(root / f"processed/grounding/guirilla_{a.split}.card.json", f"GUIrilla-Task {a.split} grounding (non-commercial)", out.stats,
               {"rows": out.n, "dropped": dict(drop), "license": LICENSE, "note": "tasks written by GPT-4 agents upstream; eval only" if a.split == "test" else "tasks written by GPT-4 agents upstream"})
    print(f"guirilla_{a.split}: {out.n} rows, dropped {dict(drop)}")


if __name__ == "__main__":
    main()

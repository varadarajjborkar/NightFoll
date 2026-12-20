"""Merge grounding JSONL files from several data kernels into one training file with absolute image paths.

    python scripts/prep_ground.py --out merged.jsonl --src /kaggle/input/.../nfdata-guiset/guiset/osatlas_macos.jsonl:6000 \
        --src /kaggle/input/.../nfdata-guirilla/guirilla/uground_8k.jsonl:3000 [--seed 0] [--min-box-frac 0.0004]

Each --src is `path[:max_rows]`. Image paths in the rows are relative to the folder that holds the jsonl (the data kernels write
<job>/<name>.jsonl and <job>/images/..), so the folder of the jsonl becomes the root. Rows whose image file is missing are dropped and
counted. Rows are sampled per source with a fixed seed, then shuffled. Prints per-source counts as JSON on the last line.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
from nf_train.common import read_jsonl, write_jsonl  # noqa: E402
from nf_train.data_ground import to_bbox1000  # noqa: E402


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--src", action="append", required=True)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    rng = random.Random(a.seed)
    out, stats = [], {}
    for spec in a.src:
        path, cap = (spec.rsplit(":", 1) if spec.rsplit(":", 1)[-1].isdigit() else (spec, "0"))
        root = os.path.dirname(os.path.abspath(path))
        rows, missing, bad = [], 0, 0
        for r in read_jsonl(path):
            img = r.get("image", "")
            full = img if os.path.isabs(img) else os.path.join(root, img)
            if not os.path.exists(full):
                missing += 1
                continue
            try:
                to_bbox1000(r)
            except (KeyError, ValueError):
                bad += 1
                continue
            r = dict(r, image=full)
            r.setdefault("source", os.path.basename(path).replace(".jsonl", ""))
            rows.append(r)
        rng.shuffle(rows)
        if int(cap):
            rows = rows[: int(cap)]
        stats[os.path.basename(path)] = {"kept": len(rows), "missing_image": missing, "bad_box": bad}
        out.extend(rows)
    rng.shuffle(out)
    write_jsonl(a.out, out)
    stats["total"] = len(out)
    print(json.dumps(stats))
    return stats


if __name__ == "__main__":
    main()

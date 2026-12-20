"""Stream a small permissive grounding sample from the Hugging Face Hub into the unified JSONL (for the AWS smoke test).

    python scripts/make_smoke_hf.py --out ~/nightfoll-data/datasets/smoke_hf --n-train 400 --n-val 60

Source: macpaw-research/Screen2AX-Task (Apache-2.0, real macOS screenshots with a command and a target box). Nothing is
downloaded beyond the rows taken (streaming). The HF token, if any, is read from the environment (HF_TOKEN) by the library.
Train and val rows come from disjoint slices of the stream; `app` is unknown for this source so each row is its own app.
Also writes nightfoll.jsonl (the deterministic command generator) for the planner smoke.
"""

import argparse
import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from nf_train import nf_commands  # noqa: E402
from nf_train.common import write_jsonl  # noqa: E402


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--n-train", type=int, default=400)
    ap.add_argument("--n-val", type=int, default=60)
    ap.add_argument("--n-plan", type=int, default=600)
    ap.add_argument("--repo", default="macpaw-research/Screen2AX-Task")
    ap.add_argument("--max-side", type=int, default=1568, help="downscale on disk so the sample stays small; boxes are rescaled")
    a = ap.parse_args()
    from datasets import load_dataset

    out = os.path.expanduser(a.out)
    os.makedirs(os.path.join(out, "img"), exist_ok=True)
    t0 = time.time()
    ds = load_dataset(a.repo, split="train", streaming=True)
    rows = []
    for i, ex in enumerate(ds):
        if i >= a.n_train + a.n_val:
            break
        img = ex["image"].convert("RGB")
        w0, h0 = img.size
        s = min(1.0, a.max_side / max(w0, h0))
        if s < 1.0:
            img = img.resize((round(w0 * s), round(h0 * s)))
        rel = f"img/{i}.jpg"
        img.save(os.path.join(out, rel), quality=88)
        bw, bh = float(ex["image_width"]), float(ex["image_height"])  # box coordinates are in the original pixel space
        box = [ex["x1"] / bw, ex["y1"] / bh, ex["x2"] / bw, ex["y2"] / bh]
        rows.append({"id": f"s2ax-{i}", "image": rel, "width": img.width, "height": img.height, "instruction": ex["command"],
                     "bbox_norm": box, "platform": "macos", "app": f"s2ax-{i}", "source": "screen2ax-task"})
    train, val = rows[: a.n_train], rows[a.n_train :]
    write_jsonl(os.path.join(out, "ground.jsonl"), train)
    write_jsonl(os.path.join(out, "ground_val.jsonl"), val)
    ex = nf_commands.generate(a.n_plan, 0)
    write_jsonl(os.path.join(out, "nightfoll.jsonl"), [nf_commands.to_row(e, i) for i, e in enumerate(ex)])
    print(f"ground train {len(train)} val {len(val)}, plan {len(ex)}, {time.time() - t0:.0f}s, out {out}")


if __name__ == "__main__":
    main()

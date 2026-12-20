"""Build the planner SFT/GRPO data set: NightFoll templates plus open tool-calling sets, with sealed-test exclusion.

    python -m nf_train.build_planner_data --out ~/nightfoll-data/datasets/planner --n-nightfoll 12000 --seed 0 \
        [--open toolace hermes when2call glaive] [--max-open 4000] [--exclude-git-ref origin/ws/evals]

Writes nightfoll.jsonl and one JSONL per open source (each row has split train or val). Open sets are downloaded
from the Hugging Face Hub (all four are Apache-2.0 or CC-BY-4.0; their labels were produced by their authors).
"""

from __future__ import annotations

import argparse
import json
import os
import random

from .common import write_jsonl
from .data_plan import CONVERTERS, drop_excluded, exclusion_hashes_from_git
from .nf_commands import generate, to_row

HF_SOURCES = {
    "toolace": ("Team-ACE/ToolACE", "data.json", "json"),
    "hermes": ("NousResearch/hermes-function-calling-v1", "func-calling-singleturn.json", "json"),
    "when2call": ("nvidia/When2Call", "train/when2call_train_sft.jsonl", "jsonl"),
    "glaive": ("glaiveai/glaive-function-calling-v2", "glaive-function-calling-v2.json", "json"),
}


def load_hf_rows(name: str, limit: int, seed: int):
    from huggingface_hub import hf_hub_download

    repo, fname, kind = HF_SOURCES[name]
    path = hf_hub_download(repo, fname, repo_type="dataset")
    with open(path, "r", encoding="utf-8") as f:
        if kind == "jsonl":
            rows = [json.loads(l) for l in f if l.strip()]
        else:
            txt = f.read()
            try:
                rows = json.loads(txt)
            except json.JSONDecodeError:  # concatenated JSON objects
                rows = [json.loads(l) for l in txt.splitlines() if l.strip()]
    random.Random(seed).shuffle(rows)
    return rows[:limit]


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--n-nightfoll", type=int, default=12000)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--open", nargs="*", default=list(HF_SOURCES))
    ap.add_argument("--max-open", type=int, default=4000, help="source rows read per open set (several rows give 1 to 2 examples each)")
    ap.add_argument("--exclude-git-ref", default="origin/ws/evals")
    a = ap.parse_args(argv)
    out = os.path.expanduser(a.out)
    os.makedirs(out, exist_ok=True)
    hashes = exclusion_hashes_from_git(a.exclude_git_ref) if a.exclude_git_ref else set()
    print(f"sealed-test utterance hashes to exclude: {len(hashes)}")

    rows = [to_row(e, i) for i, e in enumerate(generate(a.n_nightfoll, a.seed))]
    rows, dropped = drop_excluded(rows, hashes)
    n = write_jsonl(os.path.join(out, "nightfoll.jsonl"), rows)
    print(f"nightfoll: {n} rows ({dropped} excluded)")
    rng = random.Random(a.seed)
    for name in a.open:
        try:
            raw = load_hf_rows(name, a.max_open, a.seed)
        except Exception as e:
            print(f"{name}: download failed ({e}); skipping")
            continue
        conv = []
        for i, r in enumerate(raw):
            try:
                conv.extend(CONVERTERS[name](r, i))
            except Exception:
                continue
        for r in conv:
            r["split"] = "val" if rng.random() < 0.03 else "train"
        conv, dropped = drop_excluded(conv, hashes)
        n = write_jsonl(os.path.join(out, f"{name}.jsonl"), conv)
        print(f"{name}: {n} rows ({dropped} excluded), kinds {sorted({c['target']['kind'] for c in conv})}")


if __name__ == "__main__":
    main()

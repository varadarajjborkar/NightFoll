#!/usr/bin/env python3
"""NightWatch-Data desktop split (Apache-2.0) -> screen-state JSONL (not grounding, not trajectories).

Each example is a decision point of a computer-use agent: task text, up to four images (last seen,
recent, now, crop) and yes/no questions about the current screen (still changing, loading, dialog,
error, toast, effect, settled, unexpected, long operation) with hard labels and teacher/gold probabilities.
It can train or test a small "is the screen settled / did my action work" watcher; it does not teach
grounding. Rows keep the original fields and resolve image paths against the extracted tars.

Input : <root>/raw/nightwatch_desktop/desktop/examples.jsonl, <root>/x/nightwatch_desktop/nightwatch_desktop/images/*.jpg
Output: <root>/processed/state/nightwatch_desktop.jsonl (+ card with label rates and label sources)
Examples whose images are missing are dropped and counted.
"""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, JsonlWriter, write_card  # noqa: E402

LICENSE = "Apache-2.0"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    root = a.root.expanduser()
    imgs = root / "x/nightwatch_desktop/nightwatch_desktop"
    out = JsonlWriter(root / "processed/state/nightwatch_desktop.jsonl")
    drop: Counter = Counter()
    rates: Counter = Counter()
    sources: Counter = Counter()
    n = 0
    for line in open(root / "raw/nightwatch_desktop/desktop/examples.jsonl"):
        e = json.loads(line)
        if a.limit and n >= a.limit:
            break
        n += 1
        paths = [imgs / p for p in e["images"]]
        if not all(p.is_file() for p in paths):
            drop["missing_image"] += 1
            continue
        for k, v in e["labels"].items():
            if v is True:
                rates[k] += 1
        sources.update(e.get("label_source", {}).values())
        row = {"id": f"nightwatch:{e['id']}", "split": e["split"], "task": e.get("task", ""), "domain": e.get("domain", ""),
               "platform": "linux", "app": e.get("domain", ""), "source": "nightwatch_desktop", "license": LICENSE,
               "checkpoint": e["checkpoint"], "state": e["state"], "images": [str(p.relative_to(root)) for p in paths],
               "questions": e["questions"], "labels": e["labels"], "soft": e["soft"], "label_source": e.get("label_source", {})}
        out.write(row, key_fields=("platform", "app", "source", "checkpoint", "split"))
    out.close()
    write_card(root / "processed/state/nightwatch_desktop.card.json", "NightWatch desktop screen-state examples", out.stats,
               {"rows": out.n, "dropped": dict(drop), "license": LICENSE, "true_label_counts": dict(rates),
                "label_sources": dict(sources), "note": "labels partly from a teacher model by the dataset authors; OSWorld VM screens (Ubuntu)"})
    print(f"nightwatch: {out.n} rows, dropped {dict(drop)}")


if __name__ == "__main__":
    main()

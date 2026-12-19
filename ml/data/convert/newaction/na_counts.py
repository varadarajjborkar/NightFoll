#!/usr/bin/env python3
"""Cross-tab counts of new-action row files: na_counts.py --rows a.jsonl b.jsonl --out counts.json

Counts rows per tool, source, platform, split and flag, and the crosses tool x source, tool x platform and tool x source x platform,
plus the share of rows per tool that carry a given duration or hold (hold_ms, duration_ms, path, modifiers). Output is plain JSON so
counts of restricted sets can be computed where they live and only the numbers moved. build_card.py renders the dataset card from it.
"""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", nargs="+", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    c: dict[str, Counter] = {k: Counter() for k in ("tool", "source", "platform", "split", "flag", "tool_source", "tool_platform", "tool_source_platform",
                                                    "arg", "domain_source", "licence")}
    n = 0
    for p in a.rows:
        for line in open(p):
            r = json.loads(line)
            n += 1
            t, s, pl = r["tool"], r["source"], r.get("platform", "")
            c["tool"][t] += 1
            c["source"][s] += 1
            c["platform"][pl] += 1
            c["split"][r.get("split", "")] += 1
            c["tool_source"][f"{t}|{s}"] += 1
            c["tool_platform"][f"{t}|{pl}"] += 1
            c["tool_source_platform"][f"{t}|{s}|{pl}"] += 1
            c["licence"][f"{s}|{r.get('license', '')}|{'experimental' if r.get('experimental') else 'ok'}"] += 1
            for f in r.get("flags", []):
                c["flag"][f"{s}|{f}"] += 1
            for k, v in r["args"].items():
                if k in ("hold_ms", "duration_ms", "path", "modifiers", "button", "count", "ref", "from_ref", "to_ref") and v not in (None, "", [], 0):
                    c["arg"][f"{t}|{k}"] += 1
            if t == "ui_scroll" and "x" in r["args"] and "y" in r["args"]:
                c["arg"]["ui_scroll|x_y"] += 1
            c["domain_source"][f"{s}|{r.get('domain', '')}"] += 1
    out = {"rows": n, **{k: dict(sorted(v.items(), key=lambda kv: -kv[1])) for k, v in c.items()}}
    a.out.write_text(json.dumps(out, indent=1) + "\n")
    print(n, dict(c["tool"]))


if __name__ == "__main__":
    main()

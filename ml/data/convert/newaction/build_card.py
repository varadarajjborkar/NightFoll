#!/usr/bin/env python3
"""Render the new-action dataset card tables (markdown) from na_counts.py outputs: build_card.py --counts a.json b.json --out tables.md"""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

TOOLS = ["ui_drag", "ui_scroll", "ui_move", "ui_click", "ui_key"]


def table(head: list[str], rows: list[list]) -> str:
    num = [i for i in range(len(head)) if rows and isinstance(rows[0][i], int)]
    out = ["| " + " | ".join(head) + " |", "|" + "|".join("---:" if i in num else "---" for i in range(len(head))) + "|"]
    for r in rows:
        out.append("| " + " | ".join(f"{v:,}" if isinstance(v, int) else str(v) for v in r) + " |")
    return "\n".join(out)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--counts", nargs="+", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    tot: dict[str, Counter] = {}
    for p in a.counts:
        d = json.load(open(p))
        for k, v in d.items():
            if isinstance(v, dict):
                tot.setdefault(k, Counter()).update(v)
    ts, tp, tsp = tot["tool_source"], tot["tool_platform"], tot["tool_source_platform"]
    sources = sorted({k.split("|")[1] for k in ts}, key=lambda s: -sum(v for k, v in ts.items() if k.endswith("|" + s)))
    plats = sorted({k.split("|")[1] for k in tp}, key=lambda s: -sum(v for k, v in tp.items() if k.endswith("|" + s)))
    tools = [t for t in TOOLS if tot["tool"].get(t)]
    parts = ["Rows per action", table(["action", "rows"], [[t, tot["tool"][t]] for t in tools] + [["total", sum(tot["tool"].values())]]), ""]
    parts += ["Rows per action and source", table(["source"] + tools + ["total"], [[s] + [ts.get(f"{t}|{s}", 0) for t in tools] + [tot["source"][s]] for s in sources]), ""]
    parts += ["Rows per action and platform", table(["platform"] + tools + ["total"], [[p] + [tp.get(f"{t}|{p}", 0) for t in tools] + [tot["platform"][p]] for p in plats]), ""]
    keys = sorted(tsp, key=lambda k: (k.split("|")[0], -tsp[k]))
    parts += ["Rows per action, source and platform", table(["action", "source", "platform", "rows"], [k.split("|") + [tsp[k]] for k in keys]), ""]
    parts += ["Splits", table(["split", "rows"], [[k, v] for k, v in tot["split"].items()]), ""]
    ar = tot["arg"]
    parts += ["Rows that carry a timing, path, modifier or button argument", table(["action", "argument", "rows"], [k.split("|") + [v] for k, v in sorted(ar.items())]) if ar else "none", ""]
    parts += ["Licence per source", table(["source", "licence", "status", "rows"], [k.split("|") + [v] for k, v in sorted(tot["licence"].items())]), ""]
    a.out.write_text("\n".join(parts) + "\n")
    print(a.out)


if __name__ == "__main__":
    main()

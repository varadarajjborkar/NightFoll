#!/usr/bin/env python3
"""Render <root>/processed/*/*.card.json into small markdown dataset cards under ml/data/cards/.

Cards hold counts only (rows, per platform, per source, top 25 apps, dropped counts, license). No data.
  python3 -I ml/data/convert/cards.py [--root ~/nightfoll-data] [--host mac|laptop]
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

OUT = Path(__file__).resolve().parents[1] / "cards"


def render(c: dict, host: str) -> str:
    lines = [f"# {c['title']} ({host})", ""]
    for k in ("rows", "license", "leak_checked_images", "max_per_image", "true_label_counts", "label_sources", "note"):
        if k in c:
            lines.append(f"- {k}: {c[k]}")
    if c.get("dropped"):
        lines.append("- dropped: " + ", ".join(f"{k} {v}" for k, v in c["dropped"].items()))
    if c.get("action_counts"):
        lines.append("- actions: " + ", ".join(f"{k} {v}" for k, v in c["action_counts"].items()))
    if c.get("skipped_event_types"):
        lines.append("- skipped event types: " + ", ".join(f"{k} {v}" for k, v in c["skipped_event_types"].items()))
    for group in ("platform", "source", "app"):
        counts = c.get("counts", {}).get(group)
        if not counts:
            continue
        lines += ["", f"## {group}", "", "| value | count |", "|---|---|"]
        for v, n in list(counts.items())[:25]:
            lines.append(f"| {v or '(unknown)'} | {n} |")
    return "\n".join(lines) + "\n"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=Path("~/nightfoll-data").expanduser())
    ap.add_argument("--host", default="mac")
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    for p in sorted(a.root.expanduser().glob("processed/*/*.card.json")):
        c = json.loads(p.read_text())
        name = p.name.replace(".card.json", "")
        (OUT / f"{name}.{a.host}.md").write_text(render(c, a.host))
        print("wrote", name)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Count pointer and key actions in the ScaleCUA-Data annotation files (OpenGVLab/ScaleCUA-Data, no licence tag on the Hub) before any image is fetched.

Streams every annotations/*.jsonl and counts, per file (platform and task type are in the file name), occurrences of the pyautogui style
calls moveTo, dragTo, keyDown, keyUp, scroll (and whether it carries x and y), hotkey, long_press, swipe, plus the word hover in the
task text, and the number of rows. Output: a JSON with per-file and per-platform totals. Nothing but counts is stored.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import hf_http as H  # noqa: E402

REPO = "OpenGVLab/ScaleCUA-Data"
PATS = {
    "moveTo": re.compile(r"moveTo\("), "dragTo": re.compile(r"dragTo\("), "keyDown": re.compile(r"keyDown\("),
    "keyUp": re.compile(r"keyUp\("), "scroll": re.compile(r"\bscroll\("), "scroll_xy": re.compile(r"\bscroll\([^)]*x=[^)]*y="),
    "hotkey": re.compile(r"hotkey\("), "long_press": re.compile(r"long_press\("), "swipe": re.compile(r"\bswipe\("),
    "hover_word": re.compile(r"[Hh]over"), "mouse_down_up": re.compile(r"mouse(Down|Up)\("),
}


def platform_of(name: str) -> str:
    for p in ("ubuntu", "windows", "mac", "iphone", "android", "web"):
        if f"_{p}" in name.lower():
            return p
    return "other"


def kind_of(name: str) -> str:
    for k in ("action_grounding", "internvl_grounding", "navigation", "planning", "icon"):
        if k in name:
            return k
    return "other"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    files = [s for s in H.api(f"datasets/{REPO}?blobs=true")["siblings"] if s["rfilename"].startswith("annotations/")]
    per: dict[str, dict] = {}
    for s in files:
        name = s["rfilename"]
        c: Counter = Counter()
        with H.open_url(H.resolve(REPO, name), timeout=600) as r:
            for line in r:
                t = line.decode("utf8", "replace")
                c["rows"] += 1
                for k, p in PATS.items():
                    n = len(p.findall(t))
                    if n:
                        c[k] += n
                        c[k + "_rows"] += 1
        per[name] = dict(c)
        print(name, dict(c), flush=True)
    tot: dict[str, Counter] = defaultdict(Counter)
    for name, c in per.items():
        for key in (f"{platform_of(name)}|{kind_of(name)}", f"{platform_of(name)}|all", "all|all"):
            tot[key].update(c)
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps({"repo": REPO, "files": per, "totals": {k: dict(v) for k, v in sorted(tot.items())}}, indent=1) + "\n")


if __name__ == "__main__":
    main()

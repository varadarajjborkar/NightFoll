#!/usr/bin/env python3
"""ProCUA-SFT (CC BY 4.0) sample -> unified trajectory JSONL.

Input : <root>/x/procua_sft_sample/procua_sft_sample/<shard>/part_N/<run>/<traj>/{trajectory.json,*.png}
        (extracted by fetch.py `procua_sft_sample`: a streamed prefix of two shards)
Output: <root>/processed/trajectories/procua.jsonl (+ card)
The pyautogui commands are pixel coordinates of a 1920x1080 Ubuntu VM. Trajectories with a click at
(0, 0) (a failed coordinate parse upstream) are dropped. Labels came from a Kimi-K2.5 rollout pipeline.
"""
from __future__ import annotations

import argparse
import ast
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from actions import parse_code  # noqa: E402
from common import DEFAULT_ROOT, JsonlWriter, write_card  # noqa: E402

LICENSE = "CC-BY-4.0"


def thought_of(gen) -> str:
    if isinstance(gen, str):
        try:
            gen = ast.literal_eval(gen)
        except (ValueError, SyntaxError):
            return ""
    return gen.get("thought", "") if isinstance(gen, dict) else ""


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    root = a.root.expanduser()
    base = root / "x/procua_sft_sample/procua_sft_sample"
    out = JsonlWriter(root / "processed/trajectories/procua.jsonl")
    drop: Counter = Counter()
    acts_count: Counter = Counter()
    for tj in sorted(base.glob("*/part_*/*/*/trajectory.json")):
        if a.limit and out.n >= a.limit:
            break
        d = json.load(open(tj))
        try:
            sw, sh = (int(v) for v in d["metadata"]["screen_size"].split("x"))
        except (KeyError, ValueError):
            drop["no_screen_size"] += 1
            continue
        steps, bad = [], None
        for st in d["steps"]:
            for ac in st["actions"]:
                cmd = ac.get("pyautogui_command", "")
                if "click(0, 0)" in cmd:
                    bad = "click_at_origin"
                    break
                acts = parse_code(cmd, sw, sh, pixels=True)
                if acts is None:
                    bad = "unparsed_code"
                    break
                shot = tj.parent / Path(ac["screenshot"]).name
                if not shot.is_file():
                    bad = "missing_image"
                    break
                for x in acts:
                    acts_count[x["name"]] += 1
                steps.append({"index": len(steps), "screenshot": str(shot.relative_to(root)), "width": sw, "height": sh,
                              "thought": thought_of(ac.get("action_generation")), "subgoal": st.get("subgoal", ""),
                              "actions": acts, "action": acts[0] if acts else None, "raw_action": cmd})
            if bad:
                break
        if bad or not steps:
            drop[bad or "empty"] += 1
            continue
        setup = d["metadata"].get("osworld_setup", {}) or {}
        apps = setup.get("related_apps") or [""]
        out.write({"id": f"procua:{d['trajectory_id']}", "task": d["goal"], "instruction": d["goal"], "platform": "linux",
                   "app": apps[0] if isinstance(apps, list) else str(apps), "source": "procua_sft", "license": LICENSE,
                   "screen_width": sw, "screen_height": sh, "completed": None, "steps": steps})
    out.close()
    write_card(root / "processed/trajectories/procua.card.json", "ProCUA-SFT sample trajectories", out.stats,
               {"rows": out.n, "dropped": dict(drop), "action_counts": dict(acts_count), "license": LICENSE,
                "note": "sample only (two streamed shard prefixes); labels from a Kimi-K2.5 pipeline"})
    print(f"procua: {out.n} trajectories, dropped {dict(drop)}, actions {dict(acts_count)}")


if __name__ == "__main__":
    main()

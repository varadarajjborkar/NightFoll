#!/usr/bin/env python3
"""AgentNet (OpenCUA) Windows and macOS trajectories -> unified trajectory JSONL.

Input : <root>/raw/agentnet_meta/{agentnet_win_mac_18k.jsonl,meta_data_merged.jsonl}
        images in <root>/x/agentnet_images (any depth; indexed by file name)
Output: <root>/processed/trajectories/agentnet.jsonl (+ card). Rows whose screenshots are not on disk
        yet are written only with --allow-missing-images (screenshot path kept, flagged).

pyautogui code is parsed with `ast` (never executed) and mapped to the spec/tools.json vocabulary:
  click/doubleClick/tripleClick/rightClick/middleClick(x,y) -> ui_click {x,y,button,count}
  write(message)                  -> ui_type {text}
  press(key, presses) / hotkey([..]) -> ui_key {chord}
  moveTo(x,y) followed by dragTo   -> ui_drag {x1,y1,x,y}   (extension, not in spec yet)
  lone moveTo                      -> ui_move {x,y}        (extension)
  scroll(n) / hscroll(n)           -> ui_scroll {dy} / {dx}
  computer.terminate(status)       -> finish {status}      (extension)
AgentNet coordinates are fractions of the screenshot; we emit pixels plus `x1000`/`y1000`.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from actions import parse_code  # noqa: E402
from common import DEFAULT_ROOT, JsonlWriter, open_image_size, write_card  # noqa: E402

LICENSE = "MIT"
PLATFORM = {"Windows": "windows", "Darwin": "macos", "Ubuntu": "linux"}
def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--platforms", default="macos,windows")
    ap.add_argument("--allow-missing-images", action="store_true")
    ap.add_argument("--shard", default="0/1", help="i/n: only the tasks pack.py will keep for this shard (the rest have no images)")
    a = ap.parse_args()
    root = a.root.expanduser()
    shard_i, shard_n = (int(x) for x in a.shard.split("/"))
    want = set(a.platforms.split(","))
    meta = {}
    with open(root / "raw/agentnet_meta/meta_data_merged.jsonl") as f:
        for line in f:
            d = json.loads(line)
            meta[d["task_id"]] = d
    index: dict[str, str] = {}
    imgroot = root / "x/agentnet_images"
    if imgroot.exists():
        for dp, _dn, fns in os.walk(imgroot):
            for fn in fns:
                if fn.endswith((".png", ".jpg", ".jpeg")):
                    index[fn] = os.path.relpath(os.path.join(dp, fn), root)
    print(f"image index: {len(index)} files")
    out = JsonlWriter(root / "processed/trajectories/agentnet.jsonl")
    drop: Counter = Counter()
    step_actions: Counter = Counter()
    n = 0
    with open(root / "raw/agentnet_meta/agentnet_win_mac_18k.jsonl") as f:
        for line in f:
            d = json.loads(line)
            m = meta.get(d["task_id"])
            if not m:
                drop["no_meta"] += 1
                continue
            plat = PLATFORM.get(m["system"], "unknown")
            if plat not in want:
                continue
            if shard_n > 1 and int(hashlib.sha1(f"agentnet:{d['task_id']}".encode()).hexdigest()[:8], 16) % shard_n != shard_i:
                continue
            if a.limit and n >= a.limit:
                break
            n += 1
            sw, sh = int(m.get("screen_width") or 0), int(m.get("screen_height") or 0)
            steps, ok = [], True
            for s in d["traj"]:
                img = s["image"]
                rel = index.get(img)
                if rel is None and not a.allow_missing_images:
                    drop["missing_image"] += 1
                    ok = False
                    break
                w, h = sw, sh
                if rel:
                    try:
                        w, h = open_image_size(root / rel)
                    except Exception:  # noqa: BLE001
                        pass
                acts = parse_code(s["value"]["code"], w, h)
                if acts is None:
                    drop["unparsed_code"] += 1
                    ok = False
                    break
                for ac in acts:
                    step_actions[ac["name"]] += 1
                v = s["value"]
                steps.append({"index": s["index"], "screenshot": rel or f"missing:{img}", "width": w, "height": h,
                              "thought": v.get("thought", ""), "action_desc": v.get("action", ""),
                              "actions": acts, "action": acts[0] if acts else None, "raw_action": v["code"]})
            if not ok:
                continue
            app = (m.get("applications") or [""])[0]
            out.write({"id": f"agentnet:{d['task_id']}", "task": d.get("natural_language_task") or d["instruction"],
                       "instruction": d["instruction"], "platform": plat, "app": app, "source": "agentnet",
                       "license": LICENSE, "screen_width": sw, "screen_height": sh,
                       "completed": bool(d.get("task_completed")), "alignment_score": d.get("alignment_score"),
                       "efficiency_score": d.get("efficiency_score"), "steps": steps})
    out.close()
    write_card(root / "processed/trajectories/agentnet.card.json", "AgentNet trajectories", out.stats,
               {"rows": out.n, "dropped": dict(drop), "action_counts": dict(step_actions), "license": LICENSE,
                "note": "reasoning text was generated by a closed LLM by the dataset authors"})
    print(f"agentnet: {out.n} trajectories, dropped {dict(drop)}, actions {dict(step_actions)}")


if __name__ == "__main__":
    main()

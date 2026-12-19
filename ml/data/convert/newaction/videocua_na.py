#!/usr/bin/env python3
"""VideoCUA (MIT) action logs -> new-action rows with frames cut from the recorded video.

Input : <root>/x/videocua/videocua/<task_id>/{action_log.json, video/video.mp4}
Output: <root>/processed/newaction/videocua_na.jsonl and frames <root>/x/videocua_na_frames/<task>/<n>.jpg (pack.py then packs them)

Event timestamps in these logs are shared by an action and the MOVE_TO that aims it (a CLICK and its MOVE_TO have one timestamp),
so a MOVE_TO with no other event at its timestamp (within 50 ms) is a stand-alone pointer move:
  stand-alone MOVE_TO                         -> ui_move {x, y}                 (no hold time is logged)
  MOUSE_DOWN, DRAG_TO(x, y), MOUSE_UP         -> ui_drag {from, to, duration_ms = t_up - t_down, button}
  MOUSE_DOWN, MOUSE_UP with no DRAG_TO         -> ui_click {x, y, hold_ms}       (only when the press lasted 300 ms to 10 s; flagged)
  KEY_DOWN(modifier) ... CLICK / drag          -> the same call with modifiers
  KEY_DOWN(k) ... KEY_UP(k), single key held >= 500 ms -> ui_key {chord, hold_ms}
Coordinates are pixels of the 30 fps video frame, used as screen coordinates with screen_per_pixel 1 (the OS is not recorded; platform
"desktop"). The frame is taken 0.12 s before the event.
"""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from na_common import NaWriter, split_of  # noqa: E402
from common import DEFAULT_ROOT, drop_cache, ram_guard  # noqa: E402

LICENSE = "MIT"
BUTTON = {"left": "left", "right": "right", "middle": "middle"}
MOD = {"ctrl": "ctrl", "control": "ctrl", "shift": "shift", "alt": "alt", "option": "alt", "altgr": "alt", "cmd": "cmd",
       "command": "cmd", "super": "super", "win": "super", "meta": "super", "windows": "super"}


def key_name(t: str) -> str:
    return "+".join(p.strip().lower() for p in str(t).replace(" ", "").split("+") if p.strip())


def button_of(p: dict) -> str:
    t = str(p.get("text", "left")).lower()
    for k in ("right", "middle", "left"):
        if t.startswith(k[:3]):
            return k
    return "left"


def extract(log: list[dict]) -> tuple[list[dict], Counter]:
    """Return [{t, tool, args, flags}] in time order (args in video pixels) and a counter of dropped cases."""
    ev = sorted(log, key=lambda e: e["timestamp"])
    out, drop = [], Counter()
    pos = None
    held_mods: set[str] = set()
    keydown: dict[str, float] = {}
    n = len(ev)
    for i, e in enumerate(ev):
        t, k, p = e["timestamp"], e["action_type"], e.get("action_params") or {}
        mods = sorted(held_mods)
        if k == "MOVE_TO":
            pos = (p["x"], p["y"])
            same = any(abs(ev[j]["timestamp"] - t) < 0.05 and ev[j]["action_type"] != "MOVE_TO" for j in range(max(0, i - 3), min(n, i + 4)) if j != i)
            if not same:
                a = {"x": p["x"], "y": p["y"]}
                if mods:
                    a["modifiers"] = mods
                out.append({"t": t, "tool": "ui_move", "args": a, "flags": ["no_hold_time"]})
        elif k == "CLICK":
            x, y = p.get("x", pos[0] if pos else None), p.get("y", pos[1] if pos else None)
            if x is not None:
                pos = (x, y)
                if mods:
                    a = {"x": x, "y": y, "modifiers": mods}
                    if BUTTON.get(button_of(p), "left") != "left":
                        a["button"] = button_of(p)
                    if int(p.get("numClicks") or 1) > 1:
                        a["count"] = min(3, int(p["numClicks"]))
                    out.append({"t": t, "tool": "ui_click", "args": a, "flags": ["modifiers_from_key_events"]})
        elif k == "MOUSE_DOWN":
            down = (t, pos, button_of(p))
            up = None
            drag_to = None
            for j in range(i + 1, n):
                if ev[j]["action_type"] == "DRAG_TO":
                    drag_to = (ev[j]["action_params"]["x"], ev[j]["action_params"]["y"])
                elif ev[j]["action_type"] == "MOUSE_UP":
                    up = ev[j]["timestamp"]
                    break
                elif ev[j]["action_type"] == "MOUSE_DOWN":
                    break
            if up is None or down[1] is None:
                drop["unmatched_down"] += 1
                continue
            dur = round((up - t) * 1000)
            if drag_to is not None:
                a = {"from_x": down[1][0], "from_y": down[1][1], "to_x": drag_to[0], "to_y": drag_to[1]}
                fl = ["no_path", "duration_from_log"]
                if dur > 10000:
                    dur, fl = 10000, fl + ["duration_clamped"]
                a["duration_ms"] = max(0, dur)
                if down[2] != "left":
                    a["button"] = down[2]
                if mods:
                    a["modifiers"], fl = mods, fl + ["modifiers_from_key_events"]
                if ((a["to_x"] - a["from_x"]) ** 2 + (a["to_y"] - a["from_y"]) ** 2) ** 0.5 < 4:
                    drop["drag_too_short"] += 1
                    continue
                out.append({"t": t, "tool": "ui_drag", "args": a, "flags": fl})
            elif 300 <= dur <= 10000:
                a = {"x": down[1][0], "y": down[1][1], "hold_ms": dur}
                if down[2] != "left":
                    a["button"] = down[2]
                if mods:
                    a["modifiers"] = mods
                out.append({"t": t, "tool": "ui_click", "args": a, "flags": ["hold_inferred_from_down_up", "uncertain"]})
            else:
                drop["down_up_not_a_hold"] += 1
        elif k == "KEY_DOWN":
            kn = key_name(p.get("text", ""))
            if kn in MOD:
                held_mods.add(MOD[kn])
            else:
                keydown[kn] = t
        elif k == "KEY_UP":
            kn = key_name(p.get("text", ""))
            if kn in MOD:
                held_mods.discard(MOD[kn])
            elif kn in keydown:
                dur = round((t - keydown.pop(kn)) * 1000)
                if 500 <= dur <= 10000:
                    out.append({"t": t - dur / 1000, "tool": "ui_key", "args": {"chord": kn, "hold_ms": dur}, "flags": ["hold_from_log"]})
    return out, drop


def main() -> None:
    import cv2
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--lead", type=float, default=0.12)
    ap.add_argument("--max-moves-per-task", type=int, default=30)
    a = ap.parse_args()
    root = a.root.expanduser()
    base = root / "x/videocua/videocua"
    out = NaWriter(root / "processed/newaction/videocua_na.jsonl")
    drop: Counter = Counter()
    for logp in sorted(base.glob("*/action_log.json")):
        if a.limit and out.n >= a.limit:
            break
        ram_guard()
        d = json.load(open(logp))
        vp = logp.parent / "video/video.mp4"
        try:
            evs, dr = extract(d["action_log"])
        except (KeyError, TypeError, ValueError):
            drop["bad_log"] += 1
            continue
        drop.update(dr)
        if not evs:
            continue
        if not vp.is_file():
            drop["no_video"] += 1
            continue
        moves = 0
        cap = cv2.VideoCapture(str(vp))
        fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
        w, h = int(cap.get(cv2.CAP_PROP_FRAME_WIDTH)), int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT))
        nfr = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
        fdir = root / "x/videocua_na_frames" / str(d["task_id"])
        fdir.mkdir(parents=True, exist_ok=True)
        for i, e in enumerate(evs):
            if e["tool"] == "ui_move":
                moves += 1
                if moves > a.max_moves_per_task:
                    drop["move_cap_per_task"] += 1
                    continue
            idx = max(0, min(nfr - 1, int(round((e["t"] - a.lead) * fps))))
            fp = fdir / f"{i}.jpg"
            if not fp.exists():
                cap.set(cv2.CAP_PROP_POS_FRAMES, idx)
                ok, frame = cap.read()
                if not ok:
                    drop["frame_read_failed"] += 1
                    continue
                cv2.imwrite(str(fp), frame, [cv2.IMWRITE_JPEG_QUALITY, 88])
                drop_cache(fp)
            out.write({"id": f"videocua:{d['task_id']}:{i}", "source": "videocua", "license": LICENSE, "license_note": "", "experimental": False,
                       "platform": "desktop", "app": d.get("platform", ""), "domain": "", "task": d.get("task_instruction", ""),
                       "instruction": "", "image": str(fp.relative_to(root)), "image_job": "navideocua", "width": w, "height": h,
                       "origin_x": 0, "origin_y": 0, "screen_per_pixel": 1.0, "coord_space": "screen", "tool": e["tool"], "args": e["args"],
                       "tags": [], "flags": e["flags"], "split": split_of("videocua:" + str(d["task_id"]), 0.02), "traj": str(d["task_id"]),
                       "step": i, "extra": {"t": e["t"]}})
        cap.release()
        drop_cache(vp)
    out.close()
    card = {"title": "VideoCUA new-action rows", "license": LICENSE, **out.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (root / "processed/newaction/videocua_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("tool", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

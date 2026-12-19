#!/usr/bin/env python3
"""VideoCUA (MIT) -> unified trajectory JSONL with frames cut at action timestamps.

Input : <root>/x/videocua/videocua/<task_id>/{action_log.json, video/video.mp4, video/video_metadata.json}
Output: <root>/processed/trajectories/videocua.jsonl, frames in <root>/x/videocua_frames/<task_id>/<n>.jpg
Each executed action becomes one step. The screenshot is the video frame shortly before the action
(--lead seconds, default 0.12) so it shows the state the human acted on. MOVE_TO events only update the
cursor position; MOUSE_DOWN + DRAG_TO + MOUSE_UP become one ui_drag; KEY_DOWN/KEY_UP pairs become ui_key.
Coordinates are pixels of the video frame. The platform is `desktop` (the OS is not recorded).
Needs opencv-python-headless. Frames are JPEG quality 88, long side kept as recorded.
"""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_ROOT, JsonlWriter, drop_cache, ram_guard, write_card  # noqa: E402

LICENSE = "MIT"
BUTTON = {"left": "left", "right": "right", "middle": "middle"}


def key_chord(text: str) -> str:
    return "+".join(p.strip().lower() for p in text.replace(" ", "").split("+") if p.strip())


def to_actions(log: list[dict], w: int, h: int) -> tuple[list[dict], Counter]:
    """Collapse the raw event log into [{t, action}] and count skipped event types."""
    out, skipped = [], Counter()
    pos = None
    down = None  # (t, x, y, button)
    last_drag = None
    held: list[str] = []

    def P(x, y):
        return {"x": round(x), "y": round(y), "x1000": round(1000 * x / w), "y1000": round(1000 * y / h)}

    for ev in log:
        t, k, p = ev["timestamp"], ev["action_type"], ev.get("action_params") or {}
        if k == "MOVE_TO":
            pos = (p["x"], p["y"])
        elif k == "CLICK":
            x, y = p.get("x", pos[0] if pos else None), p.get("y", pos[1] if pos else None)
            if x is None:
                skipped["click_no_pos"] += 1
                continue
            btn = BUTTON.get(str(p.get("text", "left")).lower(), "left")
            out.append({"t": t, "action": {"name": "ui_click", "arguments": {**P(x, y), "button": btn, "count": int(p.get("numClicks") or 1)}}})
            pos = (x, y)
        elif k == "MOUSE_DOWN":
            down, last_drag = (t, *(pos or (None, None))), None
        elif k == "DRAG_TO":
            last_drag = (p["x"], p["y"])
        elif k == "MOUSE_UP":
            if down and down[1] is not None and last_drag:
                a, b = P(down[1], down[2]), P(*last_drag)
                out.append({"t": down[0], "action": {"name": "ui_drag", "arguments": {"x1": a["x"], "y1": a["y"], "x1_1000": a["x1000"], "y1_1000": a["y1000"], **b}}})
                pos = last_drag
            else:
                skipped["drag_incomplete"] += 1
            down = last_drag = None
        elif k == "TYPING":
            if p.get("text"):
                out.append({"t": t, "action": {"name": "ui_type", "arguments": {"text": p["text"]}}})
        elif k in ("PRESS", "HOTKEY"):
            if p.get("text"):
                out.append({"t": t, "action": {"name": "ui_key", "arguments": {"chord": key_chord(p["text"])}}})
        elif k == "KEY_DOWN":
            held.append(key_chord(p.get("text", "")))
        elif k == "KEY_UP":
            if held:
                out.append({"t": t, "action": {"name": "ui_key", "arguments": {"chord": "+".join(held)}}})
                held.clear()
        elif k in ("SCROLL", "SCROLL_UP", "SCROLL_DOWN"):
            dy = p.get("dy", p.get("clicks", p.get("amount", 0)))
            dx = p.get("dx", 0)
            if k == "SCROLL_UP":
                dy = abs(dy or 1)
            elif k == "SCROLL_DOWN":
                dy = -abs(dy or 1)
            out.append({"t": t, "action": {"name": "ui_scroll", "arguments": {"dx": int(dx or 0), "dy": int(dy or 0)}}})
        elif k == "AFTER_LAST_ACTION":
            continue
        else:
            skipped[k] += 1
    return out, skipped


def main() -> None:
    import cv2
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--lead", type=float, default=0.12)
    a = ap.parse_args()
    root = a.root.expanduser()
    base = root / "x/videocua/videocua"
    out = JsonlWriter(root / "processed/trajectories/videocua.jsonl")
    drop: Counter = Counter()
    skipped_types: Counter = Counter()
    acts_count: Counter = Counter()
    for logp in sorted(base.glob("*/action_log.json")):
        if a.limit and out.n >= a.limit:
            break
        ram_guard()
        d = json.load(open(logp))
        vp = logp.parent / "video/video.mp4"
        if not vp.is_file():
            drop["no_video"] += 1
            continue
        cap = cv2.VideoCapture(str(vp))
        fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
        w, h = int(cap.get(cv2.CAP_PROP_FRAME_WIDTH)), int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT))
        nfr = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
        try:
            evs, sk = to_actions(d["action_log"], w, h)
        except (KeyError, TypeError, ValueError):
            drop["bad_log"] += 1
            cap.release()
            continue
        skipped_types.update(sk)
        if not evs or w == 0:
            drop["no_actions"] += 1
            cap.release()
            continue
        fdir = root / "x/videocua_frames" / str(d["task_id"])
        fdir.mkdir(parents=True, exist_ok=True)
        steps, ok = [], True
        for i, e in enumerate(evs):
            idx = max(0, min(nfr - 1, int(round((e["t"] - a.lead) * fps))))
            fp = fdir / f"{i}.jpg"
            if not fp.exists():
                cap.set(cv2.CAP_PROP_POS_FRAMES, idx)
                okr, frame = cap.read()
                if not okr:
                    ok = False
                    break
                cv2.imwrite(str(fp), frame, [cv2.IMWRITE_JPEG_QUALITY, 88])
                drop_cache(fp)
            acts_count[e["action"]["name"]] += 1
            steps.append({"index": i, "screenshot": str(fp.relative_to(root)), "width": w, "height": h, "thought": "",
                          "t": e["t"], "actions": [e["action"]], "action": e["action"], "raw_action": ""})
        cap.release()
        drop_cache(vp)
        if not ok:
            drop["frame_read_failed"] += 1
            continue
        steps.append({"index": len(steps), "screenshot": steps[-1]["screenshot"], "width": w, "height": h, "thought": "",
                      "actions": [{"name": "finish", "arguments": {"status": "success"}}],
                      "action": {"name": "finish", "arguments": {"status": "success"}}, "raw_action": ""})
        out.write({"id": f"videocua:{d['task_id']}", "task": d["task_instruction"], "instruction": d["task_instruction"],
                   "platform": "desktop", "app": d.get("platform", ""), "source": "videocua", "license": LICENSE,
                   "screen_width": w, "screen_height": h, "completed": True, "steps": steps})
    out.close()
    write_card(root / "processed/trajectories/videocua.card.json", "VideoCUA trajectories", out.stats,
               {"rows": out.n, "dropped": dict(drop), "skipped_event_types": dict(skipped_types),
                "action_counts": dict(acts_count), "license": LICENSE})
    print(f"videocua: {out.n} trajectories, dropped {dict(drop)}, skipped {dict(skipped_types)}, actions {dict(acts_count)}")


if __name__ == "__main__":
    main()

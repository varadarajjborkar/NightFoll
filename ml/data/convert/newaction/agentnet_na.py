#!/usr/bin/env python3
"""AgentNet (MIT) packed trajectories -> new-action rows (ui_drag, ui_scroll at a point, ui_move).

Input : packed shard files agentnet.jsonl (output of the nfdata-agentnet0..3 kernels; steps carry the original pyautogui
        code in `raw_action` with 0-1 fractions) and meta_data_merged.jsonl (per-task screen_width and screen_height).
Output: <out>/agentnet_na.jsonl and agentnet_na.card.json. Images stay in the shard kernels (image_job = agentnet<i>).

Coordinates: AgentNet fractions times the task's screen size (macOS logical points, Windows physical pixels) is the spec 0.3.0
screen space, and screen_per_pixel = screen_width / packed image width, so px * screen_per_pixel gives the same point.
Mapping (code is parsed with ast, never run):
  moveTo(a) + dragTo(b, button)          -> ui_drag {from_x, from_y, to_x, to_y}   (no path, no duration in this source)
  moveTo(a) + scroll(n) / hscroll(m)     -> ui_scroll {x, y, dy: -n, dx: m}        (pyautogui up is positive, the spec is down)
  lone moveTo(a)                         -> ui_move {x, y}
A moveTo followed by a click is the click's aim, not a hover, and is ignored. Scroll without a point is skipped.
"""
from __future__ import annotations

import argparse
import ast
import hashlib
import json
from collections import Counter
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from na_common import NaWriter, split_of  # noqa: E402

LICENSE = "MIT"
PLATFORM = {"Windows": "windows", "Darwin": "macos", "Ubuntu": "linux"}
MIN_DRAG_PX = 4.0  # screen units; shorter drags are clicks in disguise


def events(code: str) -> list[dict] | None:
    """Ordered pointer events of a snippet: {"k": "drag"|"scroll"|"move", ...}; None when the code does not parse."""
    try:
        tree = ast.parse(code.strip())
    except SyntaxError:
        return None
    calls = sorted((n for n in ast.walk(tree) if isinstance(n, ast.Call) and isinstance(n.func, ast.Attribute)),
                   key=lambda n: (n.lineno, n.col_offset))
    out: list[dict] = []
    pend = None   # a moveTo that nothing has used yet
    scr = None    # an open scroll event at a point (hscroll and scroll can share one moveTo)
    try:
        for c in calls:
            fn = c.func.attr
            kw = {k.arg: ast.literal_eval(k.value) for k in c.keywords if k.arg}
            pos = [ast.literal_eval(a) for a in c.args]
            g = lambda n, i, d=None: kw.get(n, pos[i] if len(pos) > i else d)  # noqa: E731
            if fn == "moveTo":
                pend, scr = (g("x", 0), g("y", 1)), None
            elif fn == "dragTo":
                if pend is None:
                    return None
                out.append({"k": "drag", "a": pend, "b": (g("x", 0), g("y", 1)), "button": kw.get("button", "left")})
                pend = scr = None
            elif fn in ("scroll", "hscroll"):
                if pend is None:
                    out.append({"k": "scroll_nopoint"})
                    continue
                if scr is None:
                    scr = {"k": "scroll", "p": pend, "dx": 0, "dy": 0}
                    out.append(scr)
                n = int(g("clicks", 0))
                if fn == "scroll":
                    scr["dy"] += n
                else:
                    scr["dx"] += n
            elif fn in ("click", "doubleClick", "tripleClick", "rightClick", "middleClick"):
                pend = scr = None
            else:
                pend = scr = None
        if pend is not None and scr is None and not out:
            out.append({"k": "move", "x": pend[0], "y": pend[1]})
    except (ValueError, TypeError, IndexError, SyntaxError):
        return None
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--shards", nargs="+", required=True, help="agentnet.jsonl files; image_job is derived from the parent folder name")
    ap.add_argument("--meta", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    meta = {}
    for line in open(a.meta):
        d = json.loads(line)
        meta[d["task_id"]] = d
    w = NaWriter(a.out / "agentnet_na.jsonl")
    drop: Counter = Counter()
    nsteps = 0
    for sp in a.shards:
        job = Path(sp).parent.name
        for line in open(sp):
            r = json.loads(line)
            tid = r["id"].split(":", 1)[1]
            m = meta.get(tid) or {}
            sw, sh = m.get("screen_width"), m.get("screen_height")
            if not sw or not sh:
                drop["no_screen_size"] += 1
                continue
            plat = r.get("platform") or PLATFORM.get(m.get("system"), "unknown")
            for s in r["steps"]:
                code = s.get("raw_action") or ""
                if not any(t in code for t in ("moveTo", "dragTo", "scroll")):
                    continue
                nsteps += 1
                evs = events(code)
                if evs is None:
                    drop["unparsed"] += 1
                    continue
                spp = sw / s["width"]
                for k, ev in enumerate(evs):
                    flags = []
                    if ev["k"] == "scroll_nopoint":
                        drop["scroll_without_point"] += 1
                        continue
                    pts = [ev["a"], ev["b"]] if ev["k"] == "drag" else [ev["p"]] if ev["k"] == "scroll" else [(ev["x"], ev["y"])]
                    if any(not (0 <= v <= 1) for p in pts for v in p):
                        drop["outside_screen"] += 1
                        continue
                    S = lambda p: (round(p[0] * sw, 1), round(p[1] * sh, 1))  # noqa: E731
                    if ev["k"] == "drag":
                        (x0, y0), (x1, y1) = S(ev["a"]), S(ev["b"])
                        if ((x1 - x0) ** 2 + (y1 - y0) ** 2) ** 0.5 < MIN_DRAG_PX:
                            drop["drag_too_short"] += 1
                            continue
                        tool, args = "ui_drag", {"from_x": x0, "from_y": y0, "to_x": x1, "to_y": y1}
                        if ev["button"] != "left":
                            drop["non_left_drag"] += 1
                            continue
                        flags += ["no_path", "no_duration"]
                    elif ev["k"] == "scroll":
                        x, y = S(ev["p"])
                        dy, dx = -int(ev["dy"]), int(ev["dx"])
                        if dy == 0 and dx == 0:
                            drop["scroll_zero"] += 1
                            continue
                        if abs(dy) >= 50 or abs(dx) >= 50:
                            dy, dx = max(-49, min(49, dy)), max(-49, min(49, dx))
                            flags.append("amount_clamped_to_lines")
                        args = {"x": x, "y": y}
                        if dy:
                            args["dy"] = dy
                        if dx:
                            args["dx"] = dx
                        tool = "ui_scroll"
                        flags.append("amount_in_wheel_clicks")
                    else:
                        x, y = S((ev["x"], ev["y"]))
                        tool, args = "ui_move", {"x": x, "y": y}
                        flags += ["no_hold_time", "hover_unverified"]
                    if len(evs) > 1:
                        flags.append("multi_event_step")
                    w.write({"id": f"agentnet:{tid}:{s['index']}:{k}", "source": "agentnet", "license": LICENSE, "license_note": "",
                             "experimental": False, "platform": plat, "app": r.get("app", ""), "domain": m.get("domains", ""),
                             "task": r.get("task", ""), "instruction": s.get("action_desc", ""), "thought": s.get("thought", ""),
                             "image": s["screenshot"], "image_job": job, "width": s["width"], "height": s["height"],
                             "origin_x": 0, "origin_y": 0, "screen_per_pixel": round(spp, 6), "coord_space": "screen",
                             "tool": tool, "args": args, "tags": [], "flags": flags,
                             "split": split_of("agentnet:" + tid, 0.02), "traj": tid, "step": s["index"],
                             "extra": {"alignment_score": r.get("alignment_score"), "screen": [sw, sh], "raw": code}})
            if a.limit and w.n >= a.limit:
                break
    w.close()
    card = {"title": "AgentNet new-action rows", "license": LICENSE, "steps_scanned": nsteps, **w.card()}
    card["dropped"] = {**card["dropped"], **drop}
    (a.out / "agentnet_na.card.json").write_text(json.dumps(card, indent=1, ensure_ascii=False) + "\n")
    print(json.dumps(card["counts"].get("tool", {})), json.dumps(card["dropped"]))


if __name__ == "__main__":
    main()

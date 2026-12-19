"""pyautogui snippet -> NightFoll tool actions (spec/tools.json vocabulary plus a few extensions).

Code is parsed with `ast` and never executed. Coordinates are fractions of the screenshot
(AgentNet) or pixels (`pixels=True`, ProCUA and VideoCUA); output carries pixels and 0-1000 copies.
Extensions beyond spec/tools.json: ui_drag, ui_move, finish.
"""
from __future__ import annotations

import ast

KEY_ALIAS = {"command": "cmd", "return": "enter", "escape": "esc", "control": "ctrl", "del": "delete",
             "pgdn": "pagedown", "pgup": "pageup", "winleft": "win", "winright": "win"}
CLICKS = {"click": ("left", 1), "doubleClick": ("left", 2), "tripleClick": ("left", 3),
          "rightClick": ("right", 1), "middleClick": ("middle", 1)}


def key_name(k: str) -> str:
    k = str(k).lower()
    return KEY_ALIAS.get(k, k)


def pt(x: float, y: float, w: int, h: int, pixels: bool = False) -> dict:
    if pixels:
        x, y = x / w, y / h
    return {"x": round(x * w), "y": round(y * h), "x1000": round(x * 1000), "y1000": round(y * 1000)}


def parse_code(code: str, w: int, h: int, pixels: bool = False) -> list[dict] | None:
    """Return the list of tool actions in a pyautogui snippet, or None if it cannot be parsed."""
    try:
        tree = ast.parse(code.strip())
    except SyntaxError:
        return None
    calls = []
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute):
            calls.append(node)
    calls.sort(key=lambda n: (n.lineno, n.col_offset))
    acts: list[dict] = []
    pending_move = None
    held: list[str] = []
    try:
        for c in calls:
            fn = c.func.attr
            kw = {k.arg: ast.literal_eval(k.value) for k in c.keywords if k.arg}
            pos = [ast.literal_eval(a) for a in c.args]
            def arg(name, i, default=None):
                return kw.get(name, pos[i] if len(pos) > i else default)
            if fn in CLICKS:
                btn, cnt = CLICKS[fn]
                x, y = arg("x", 0), arg("y", 1)
                if x is None or y is None:
                    return None
                acts.append({"name": "ui_click", "arguments": {**pt(x, y, w, h, pixels), "button": btn, "count": cnt}})
                pending_move = None
            elif fn == "moveTo":
                pending_move = (arg("x", 0), arg("y", 1))
            elif fn == "dragTo":
                x, y = arg("x", 0), arg("y", 1)
                if pending_move is None or x is None:
                    return None
                a, b = pt(*pending_move, w, h, pixels), pt(x, y, w, h, pixels)
                acts.append({"name": "ui_drag", "arguments": {"x1": a["x"], "y1": a["y"], "x1_1000": a["x1000"],
                                                              "y1_1000": a["y1000"], **b}})
                pending_move = None
            elif fn == "write":
                text = arg("message", 0, "")
                if text:
                    acts.append({"name": "ui_type", "arguments": {"text": text}})
            elif fn == "press":
                keys = arg("keys", 0)
                keys = [keys] if isinstance(keys, str) else list(keys)
                n = int(kw.get("presses", 1))
                for _ in range(max(1, n)):
                    acts.extend({"name": "ui_key", "arguments": {"chord": key_name(k)}} for k in keys)
            elif fn == "hotkey":
                keys = pos[0] if len(pos) == 1 and isinstance(pos[0], (list, tuple)) else pos
                acts.append({"name": "ui_key", "arguments": {"chord": "+".join(key_name(k) for k in keys)}})
            elif fn == "typewrite":
                text = arg("message", 0, "")
                if isinstance(text, (list, tuple)):
                    acts.extend({"name": "ui_key", "arguments": {"chord": key_name(k)}} for k in text)
                elif text:
                    acts.append({"name": "ui_type", "arguments": {"text": text}})
            elif fn == "keyDown":
                held.append(key_name(arg("key", 0)))
            elif fn == "keyUp":
                if held:
                    acts.append({"name": "ui_key", "arguments": {"chord": "+".join(held)}})
                    held.clear()
            elif fn in ("scroll", "hscroll"):
                n = int(arg("clicks", 0))
                key = "dx" if fn == "hscroll" else "dy"
                if pending_move is not None:  # moveTo + scroll is a scroll at a point, not a hover (fixed 2026-12-19, earlier shards kept a stray ui_move)
                    a = acts[-1] if acts and acts[-1]["name"] == "ui_scroll" and acts[-1].get("_at") == pending_move else None
                    if a is None:
                        p = pt(*pending_move, w, h, pixels)
                        a = {"name": "ui_scroll", "arguments": {"x": p["x"], "y": p["y"], "x1000": p["x1000"], "y1000": p["y1000"]}, "_at": pending_move}
                        acts.append(a)
                    a["arguments"][key] = n
                else:
                    acts.append({"name": "ui_scroll", "arguments": {key: n}})
            elif fn == "terminate":
                acts.append({"name": "finish", "arguments": {"status": kw.get("status", pos[0] if pos else "success")}})
            elif fn in ("sleep", "wait"):
                continue
            else:
                return None
    except (ValueError, TypeError, IndexError, SyntaxError):
        return None
    if held:
        acts.append({"name": "ui_key", "arguments": {"chord": "+".join(held)}})
    for a in acts:
        a.pop("_at", None)
    if pending_move is not None and not any(a["name"] == "ui_scroll" and "x" in a["arguments"] for a in acts):
        acts.append({"name": "ui_move", "arguments": pt(*pending_move, w, h, pixels)})
    return acts

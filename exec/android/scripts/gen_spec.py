#!/usr/bin/env python3
"""Generate spec/versions/tools.0.4.0.json (frozen since 0.5.0) from spec/versions/tools.0.3.2.json.

The spec is additive over 0.3.2: every 0.3.2 tool keeps its schema, risk and rules. Tools the
Android executor implements gain "android" in `platforms` (descriptions and schemas are
untouched, so the macOS and Windows planner prompts stay byte-identical); four tools are new
(ui_swipe, device_nav, device_info, app_list_installed). Promoted 2026-12-21; since spec 0.5.0 (state-bound
actions) spec/tools.json is the output of spec/gen_state_bound.py over this file, and this file is
frozen. Run from the repo root:

    python3 -I exec/android/scripts/gen_spec.py
    python3 -I spec/gen_state_bound.py
    python3 -I exec/mac/scripts/gen_spec.py
"""
import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SRC = ROOT / "spec" / "versions" / "tools.0.3.2.json"
OUT = ROOT / "spec" / "versions" / "tools.0.4.0.json"

# 0.3.2 tools that the Android executor implements (the rest stay macOS and Windows only).
ANDROID_TOOLS = [
    "app_open", "app_quit", "app_focus", "app_list_running",
    "audio_change_volume", "media_play_pause", "media_next", "media_previous",
    "ui_tree", "ui_click", "ui_type", "ui_key", "ui_scroll", "ui_drag", "screen_capture",
]

NEW_TOOLS = [
    {
        "name": "ui_swipe",
        "description": "Swipe a finger across a touch screen in a direction. direction is the way the finger moves: up moves the content up and reveals what is below (next video in a feed), down goes back to what is above, left and right page sideways. Starts at a ref, at a screen point, or at the middle of the screen.",
        "risk": "safe",
        "platforms": ["android"],
        "idempotent": False,
        "input_schema": {
            "type": "object",
            "properties": {
                "direction": {"type": "string", "enum": ["up", "down", "left", "right"]},
                "ref": {"type": "string", "description": "start at the center of this element ref from ui_tree"},
                "x": {"type": "number", "description": "start x in screen pixels (give both x and y)"},
                "y": {"type": "number", "description": "start y in screen pixels"},
                "distance": {"type": "number", "minimum": 0.05, "maximum": 1, "default": 0.5, "description": "length as a fraction of the screen side along the direction"},
                "duration_ms": {"type": "integer", "minimum": 0, "maximum": 10000, "default": 250, "description": "time the finger spends moving; a short swipe flings, a long one scrolls and stops"},
            },
            "required": ["direction"],
            "additionalProperties": False,
        },
    },
    {
        "name": "device_nav",
        "description": "System navigation on a phone: back, home, recents, pull down the notification shade or the quick settings, or close the shade again.",
        "risk": "safe",
        "platforms": ["android"],
        "idempotent": False,
        "input_schema": {
            "type": "object",
            "properties": {
                "target": {"type": "string", "enum": ["back", "home", "recents", "notifications", "quick_settings", "close_shade"]},
            },
            "required": ["target"],
            "additionalProperties": False,
        },
    },
    {
        "name": "device_info",
        "description": "Describe the device this executor drives: platform, model, OS version, screen size and density, rotation, locale, battery, whether the screen is on and locked, and the foreground app.",
        "risk": "safe",
        "platforms": ["android"],
        "idempotent": True,
        "input_schema": {"type": "object", "properties": {}, "required": [], "additionalProperties": False},
    },
    {
        "name": "app_list_installed",
        "description": "List installed apps (package names and, when known, display names), optionally filtered by a word.",
        "risk": "safe",
        "platforms": ["android"],
        "idempotent": True,
        "input_schema": {
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "keep apps whose name or package contains this word"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50},
            },
            "required": [],
            "additionalProperties": False,
        },
    },
]

ANDROID_CONVENTIONS = {
    "coordinates": "Android: physical pixels of the display in its current rotation, origin at the top-left, y downward, one display. A screenshot pixel (px, py) maps with screen_per_pixel as above (1 when the capture is not downscaled). The frames in ui_tree are the same space.",
    "touch": "A touch screen has no pointer: ui_click is a tap (button left, count up to 3, hold_ms is a long press), ui_move and modifiers are not supported and fail with unsupported, ui_drag is a finger drag (path waypoints are followed by an executor that can dispatch multi-point gestures; the ADB executor may reduce a path to its end points), ui_scroll dy above 0 moves the finger up (content scrolls down).",
    "keys": "ui_key chords on Android also accept navigation and media key names: back, home, recents, menu, enter, tab, escape, backspace, delete, space, up, down, left, right, pageup, pagedown, volume_up, volume_down, mute, play_pause, next, previous, search. The power key is refused (system_lock is the way to lock). cmd maps to Control, as on Windows.",
    "device": "device_info tells the agent which platform it is driving; the agent then selects the Android tool list and the Android block of the OS prompt.",
}


def main() -> None:
    spec = json.loads(SRC.read_text())
    assert spec["version"] == "0.3.2", spec["version"]
    out = copy.deepcopy(spec)
    out["version"] = "0.4.0"
    by_name = {t["name"]: t for t in out["tools"]}
    for name in ANDROID_TOOLS:
        t = by_name[name]
        if "android" not in t["platforms"]:
            t["platforms"] = t["platforms"] + ["android"]
    out["tools"] = out["tools"] + NEW_TOOLS
    out["conventions"]["android"] = ANDROID_CONVENTIONS
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(out['tools'])} tools, "
          f"{sum('android' in t['platforms'] for t in out['tools'])} on android")


if __name__ == "__main__":
    main()

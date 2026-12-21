#!/usr/bin/env python3
"""Generate spec/tools.json (0.6.0, window layout) from spec/versions/tools.0.5.0.json.

0.6.0 is additive: one new tool, `window_arrange`, macOS only for now. Nothing a 0.5.0 caller sends or reads
changes. Run from the repo root, then regenerate the macOS executor's embedded copy:

    python3 -I spec/gen_window_arrange.py
    python3 -I exec/mac/scripts/gen_spec.py
"""
import copy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "spec" / "versions" / "tools.0.5.0.json"
OUT = ROOT / "spec" / "tools.json"

APP = {"type": "string", "description": "application name as the user said it; executor resolves aliases"}

TOOL = {
    "name": "window_arrange",
    "description": "Arrange 1 to 4 windows on one display, with no window brought to the front, inside the visible area (no menu bar, no Dock). Layouts: columns (side by side), rows (stacked), grid (2 by 2), or one main window with the others stacked beside it (main_left, main_right, main_top, main_bottom). ratios sets the sizes; percent or adjust resizes one window of the last arrangement and the others fill the rest; position puts one window on one side. With no windows it re-arranges the last arrangement.",
    "risk": "safe",
    "platforms": ["macos"],
    "idempotent": True,
    "input_schema": {
        "type": "object",
        "properties": {
            "windows": {
                "type": "array",
                "description": "the windows to arrange, in order: first is left (columns), top (rows, grid), or the main window (main_*); an omitted list means the last arrangement, or the front window with position, adjust or percent",
                "minItems": 1,
                "maxItems": 4,
                "items": {
                    "type": "object",
                    "properties": {"app": APP, "title": {"type": "string"}},
                    "required": ["app"],
                    "additionalProperties": False,
                },
            },
            "direction": {
                "type": "string",
                "enum": ["columns", "rows", "grid", "main_left", "main_right", "main_top", "main_bottom"],
                "default": "columns",
                "description": "columns: side by side; rows: one above the other; grid: 2 by 2 in reading order (3 windows: two above, one across the bottom); main_left or main_right: the first window is the big one on that side and the others are stacked on the other side; main_top or main_bottom: the big one is across the top or bottom and the others sit side by side under or over it. With 2 windows the main layouts are columns or rows",
            },
            "ratios": {
                "type": "array",
                "description": "relative sizes (70 and 30, or 2 and 1; they need not add up to 100). columns and rows: one per window in order. grid and main_*: two values, the first column or main window against the other column or the stack. Default: equal for columns, rows and grid, 2 to 1 for main_*",
                "minItems": 1,
                "maxItems": 4,
                "items": {"type": "number", "exclusiveMinimum": 0},
            },
            "position": {
                "type": "string",
                "enum": ["left", "right", "top", "bottom"],
                "description": "put the one window given on this side: its half of the display, or the first (left, top) or last (right, bottom) place of the last arrangement",
            },
            "adjust": {
                "type": "string",
                "enum": ["bigger", "smaller"],
                "description": "make one window of the last arrangement bigger or smaller by step percent of the display; the others scale to fill the rest",
            },
            "step": {
                "type": "number",
                "minimum": 1,
                "maximum": 50,
                "default": 10,
                "description": "percent of the display an adjust moves",
            },
            "percent": {
                "type": "number",
                "exclusiveMinimum": 0,
                "exclusiveMaximum": 100,
                "description": "make one window of the last arrangement this percent of the display along the layout's main axis (width for columns); the others scale to fill the rest",
            },
            "which": {
                "type": "string",
                "enum": ["left", "right", "top", "bottom"],
                "description": "with adjust or percent and no window named: the window of the last arrangement on this side (the left one)",
            },
            "display": {"type": "string", "description": "display index starting at 1, or next, previous, main; default the display of the first window"},
        },
        "required": [],
        "additionalProperties": False,
    },
}


def main() -> None:
    spec = json.loads(SRC.read_text())
    out = copy.deepcopy(spec)
    out["version"] = "0.6.0"
    names = [t["name"] for t in out["tools"]]
    assert "window_arrange" not in names
    out["tools"].insert(names.index("window_move_to_display") + 1, copy.deepcopy(TOOL))
    OUT.write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(out['tools'])} tools, version {out['version']}")


if __name__ == "__main__":
    main()

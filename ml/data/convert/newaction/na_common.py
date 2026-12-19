"""Shared pieces of the new-action converters (spec 0.3.0: ui_move, ui_drag, ui_click hold and modifiers, ui_scroll at a point).

One output row is one tool call with the screenshot it was issued on:

  id, source, license, license_note, experimental (true: licence unstated, experimental use only),
  platform (macos|windows|linux|web|android|desktop|unknown), app, domain (the source's own sub-domain), family,
  task (whole-task instruction or ""), instruction (step or grounding instruction, "" if none),
  image (relative to the job folder named in image_job), image_job, width, height (of that image),
  origin_x, origin_y, screen_per_pixel (screen coordinate = origin + pixel * screen_per_pixel, the spec 0.3.0 rule),
  coord_space (screen | viewport | image: what "screen" means for this source),
  tool, args (spec 0.3.0 arguments, screen space, no helper fields), tags, flags, split (train|val|test),
  traj, step (trajectory id and step index when the call comes from a trajectory), extra (source specific).

Validation follows spec/tools.json 0.3.0 (copy in ml/data/spec/tools.0.3.0.json): argument names, enums, caps (hold_ms and
duration_ms 0..10000, path at most 200 points, scroll magnitude under 50 is lines), x and y together, from and to together.
"""
from __future__ import annotations

import hashlib
import json
from collections import Counter
from pathlib import Path

SPEC_PATH = Path(__file__).resolve().parents[2] / "spec" / "tools.0.3.0.json"
FAMILIES = {"ui_move": "move", "ui_drag": "drag", "ui_scroll": "scroll_at", "ui_click": "click_ext", "ui_key": "key_hold"}

_SPEC: dict = {}


def spec_tools() -> dict:
    if not _SPEC:
        d = json.load(open(SPEC_PATH))
        _SPEC["v"] = d["version"]
        _SPEC["t"] = {t["name"]: t["input_schema"]["properties"] for t in d["tools"]}
    return _SPEC["t"]


def validate_call(tool: str, args: dict) -> str | None:
    """Return None when the call is valid under spec 0.3.0, else a short reason."""
    props = spec_tools().get(tool)
    if props is None:
        return "unknown_tool"
    for k, v in args.items():
        if k not in props:
            return f"unknown_arg:{k}"
        p = props[k]
        t = p.get("type")
        if t == "integer" and (not isinstance(v, int) or isinstance(v, bool)):
            return f"not_int:{k}"
        if t == "number" and (not isinstance(v, (int, float)) or isinstance(v, bool)):
            return f"not_number:{k}"
        if t == "string" and not isinstance(v, str):
            return f"not_str:{k}"
        if "enum" in p and v not in p["enum"]:
            return f"bad_enum:{k}"
        if "minimum" in p and v < p["minimum"]:
            return f"below_min:{k}"
        if "maximum" in p and v > p["maximum"]:
            return f"above_max:{k}"
        if t == "array":
            if len(v) > p.get("maxItems", 10**9):
                return f"too_many:{k}"
            if k == "modifiers" and (len(set(v)) != len(v) or any(m not in p["items"]["enum"] for m in v)):
                return "bad_modifiers"
            if k == "path" and any(set(q) != {"x", "y"} for q in v):
                return "bad_path"
    for a, b in (("x", "y"), ("from_x", "from_y"), ("to_x", "to_y")):
        if (a in args) != (b in args):
            return f"lone:{a}"
    if tool == "ui_drag":
        if not (("from_x" in args) or ("from_ref" in args)) or not (("to_x" in args) or ("to_ref" in args)):
            return "drag_needs_both_ends"
    if tool == "ui_move" and not ("x" in args or "ref" in args):
        return "move_needs_target"
    if tool == "ui_scroll" and not ("dx" in args or "dy" in args):
        return "scroll_needs_amount"
    if tool == "ui_scroll":
        for k in ("dx", "dy"):
            if k in args and abs(args[k]) >= 50:
                return f"scroll_pixels:{k}"  # allowed by the spec (pixels); callers decide, flagged here
    if tool == "ui_click" and args.get("hold_ms") and args.get("count", 1) != 1:
        return "hold_needs_count1"
    return None


def split_of(key: str, val: float = 0.02, test: float = 0.0) -> str:
    """Deterministic split by a group key (trajectory, domain or template), never by example."""
    r = int(hashlib.sha1(key.encode()).hexdigest()[:8], 16) / 0xFFFFFFFF
    return "test" if r < test else ("val" if r < test + val else "train")


def r1(v: float) -> float:
    return round(float(v), 1)


class NaWriter:
    """Writes rows, counts per tool, source, platform, domain, flag; drops invalid calls with a reason."""

    def __init__(self, path: Path):
        path.parent.mkdir(parents=True, exist_ok=True)
        self.f = open(path, "w")
        self.n = 0
        self.stats: Counter = Counter()
        self.dropped: Counter = Counter()

    def write(self, row: dict) -> bool:
        why = validate_call(row["tool"], row["args"])
        if why and not why.startswith("scroll_pixels"):
            self.dropped[why] += 1
            return False
        row.setdefault("family", FAMILIES.get(row["tool"], row["tool"]))
        row.setdefault("flags", [])
        row.setdefault("tags", [])
        self.f.write(json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n")
        self.n += 1
        self.stats[f"tool={row['tool']}"] += 1
        for k in ("source", "platform", "domain", "split"):
            self.stats[f"{k}={row.get(k, '')}"] += 1
        for fl in row["flags"]:
            self.stats[f"flag={fl}"] += 1
        return True

    def close(self) -> None:
        self.f.close()

    def card(self) -> dict:
        groups: dict[str, dict[str, int]] = {}
        for k, v in self.stats.items():
            g, _, val = k.partition("=")
            groups.setdefault(g, {})[val] = v
        return {"rows": self.n, "dropped": dict(self.dropped),
                "counts": {g: dict(sorted(d.items(), key=lambda kv: -kv[1])) for g, d in groups.items()}}

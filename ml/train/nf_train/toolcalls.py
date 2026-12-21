"""Tool catalogue helpers: parse, normalize, validate and render tool calls.

The planner's output format is the Qwen3.5 / Holo-3.1 chat-template format:

    <tool_call>
    <function=audio_change_volume>
    <parameter=delta>
    -20
    </parameter>
    </function>
    </tool_call>

A JSON body (`<tool_call>{"name": ..., "arguments": {...}}</tool_call>`) is also accepted when
parsing, because some open tool-calling datasets use it. We always render the XML form.
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path
from typing import Any

from .common import TOOLS_SPEC_PATH

_TOOL_BLOCK = re.compile(r"<tool_call>\s*(.*?)\s*</tool_call>", re.S)
_FUNC = re.compile(r"<function=([^>\s]+)>\s*(.*?)\s*</function>", re.S)
_PARAM = re.compile(r"<parameter=([^>\s]+)>\n?(.*?)\n?</parameter>", re.S)
_THINK = re.compile(r"<think>.*?</think>", re.S)


@dataclass(frozen=True)
class ToolCall:
    name: str
    arguments: dict[str, Any]


@lru_cache(maxsize=4)
def load_spec(path: str | None = None) -> dict[str, Any]:
    p = Path(path) if path else TOOLS_SPEC_PATH
    with open(p, "r", encoding="utf-8") as f:
        return json.load(f)


def tool_index(spec: dict[str, Any] | None = None) -> dict[str, dict[str, Any]]:
    spec = spec or load_spec()
    return {t["name"]: t for t in spec["tools"]}


def openai_tools(spec: dict[str, Any] | None = None, platform: str | None = None) -> list[dict[str, Any]]:
    """The catalogue in OpenAI function-calling form, as the agent sends it to the planner."""
    spec = spec or load_spec()
    out = []
    for t in spec["tools"]:
        if platform and platform not in t["platforms"]:
            continue
        out.append(
            {
                "type": "function",
                "function": {"name": t["name"], "description": t["description"], "parameters": t["input_schema"]},
            }
        )
    return out


ANDROID_SPEC_PATH = Path(TOOLS_SPEC_PATH).parent / "proposals" / "tools.0.4.0-android.json"


def android_spec() -> dict[str, Any]:
    """The 0.4.0 draft (spec/proposals): the 52 desktop tools unchanged plus ui_swipe, device_nav, device_info and app_list_installed; its Android slice has 19 tools."""
    return load_spec(str(ANDROID_SPEC_PATH))


def android_index() -> dict[str, dict[str, Any]]:
    return tool_index(android_spec())


def android_tools() -> list[dict[str, Any]]:
    """The Android tool list in OpenAI function form (what the agent would send for a phone target)."""
    return openai_tools(android_spec(), platform="android")


def _coerce_scalar(raw: str) -> Any:
    s = raw.strip()
    if s in ("True", "False"):  # the stock Qwen template renders Python booleans this way
        return s == "True"
    try:
        return json.loads(s)
    except (json.JSONDecodeError, ValueError):
        return s


def parse_tool_calls(text: str) -> list[ToolCall]:
    """Extract tool calls from model output. Thinking blocks are ignored. Never raises."""
    text = _THINK.sub("", text or "")
    calls: list[ToolCall] = []
    for block in _TOOL_BLOCK.findall(text):
        block = block.strip()
        if block.startswith("{"):
            try:
                obj = json.loads(block)
                name = obj.get("name")
                args = obj.get("arguments", obj.get("parameters", {}))
                if isinstance(args, str):
                    args = json.loads(args)
                if isinstance(name, str) and isinstance(args, dict):
                    calls.append(ToolCall(name, args))
            except (json.JSONDecodeError, AttributeError):
                continue
            continue
        m = _FUNC.search(block)
        if not m:
            continue
        name, body = m.group(1), m.group(2)
        args = {k: _coerce_scalar(v) for k, v in _PARAM.findall(body)}
        calls.append(ToolCall(name, args))
    return calls


def render_tool_calls(calls: list[ToolCall] | list[dict[str, Any]]) -> str:
    parts = []
    for c in calls:
        if isinstance(c, dict):
            c = ToolCall(c["name"], c.get("arguments", {}))
        lines = [f"<tool_call>\n<function={c.name}>"]
        for k, v in c.arguments.items():
            if isinstance(v, bool):
                sv = "true" if v else "false"
            elif isinstance(v, (dict, list)):
                sv = json.dumps(v, ensure_ascii=False)
            else:
                sv = str(v)
            lines.append(f"<parameter={k}>\n{sv}\n</parameter>")
        lines.append("</function>\n</tool_call>")
        parts.append("\n".join(lines))
    return "\n".join(parts)


def _norm_str(s: str) -> str:
    return re.sub(r"\s+", " ", s.strip()).casefold()


def normalize_value(v: Any, schema: dict[str, Any] | None = None) -> Any:
    """Schema-aware canonical form so that `"20"`, `20` and `20.0` compare equal."""
    t = (schema or {}).get("type")
    if t in ("integer", "number"):
        try:
            f = float(v) if not isinstance(v, bool) else float(int(v))
            return int(f) if f == int(f) else round(f, 4)
        except (TypeError, ValueError):
            return _norm_str(str(v))
    if t == "boolean":
        if isinstance(v, str):
            return v.strip().casefold() in ("true", "1", "yes", "on")
        return bool(v)
    if isinstance(v, bool):
        return v
    if isinstance(v, (int, float)):
        return int(v) if float(v) == int(v) else round(float(v), 4)
    if isinstance(v, str):
        return _norm_str(v)
    if isinstance(v, list):
        return [normalize_value(x) for x in v]
    if isinstance(v, dict):
        return {k: normalize_value(x) for k, x in sorted(v.items())}
    return v


def normalize_url(v: Any) -> Any:
    """Canonical URL for comparison: add `https://` when no scheme is given, lowercase the scheme and host, drop a leading `www.`
    and any trailing slash of the path (the generic string normalisation then folds case and whitespace)."""
    if not isinstance(v, str) or not v.strip():
        return v
    s = v.strip()
    if not re.match(r"^[A-Za-z][A-Za-z0-9+.\-]*://", s):
        s = "https://" + s
    scheme, rest = s.split("://", 1)
    m = re.match(r"^([^/?#]*)(.*)$", rest, flags=re.S)
    host, tail = m.group(1).lower(), m.group(2)
    host = host.removeprefix("www.")
    path_end = min([i for i in (tail.find("?"), tail.find("#")) if i >= 0], default=len(tail))
    path, extra = tail[:path_end].rstrip("/"), tail[path_end:]
    return f"{scheme.lower()}://{host}{path}{extra}"


def normalize_call(call: ToolCall, index: dict[str, dict[str, Any]] | None = None) -> tuple[str, tuple]:
    index = index or tool_index()
    props = {}
    if call.name in index:
        props = index[call.name]["input_schema"].get("properties", {})
    items = []
    for k, v in sorted(call.arguments.items()):
        norm = normalize_url(v) if k == "url" else normalize_value(v, props.get(k))
        if k == "url":
            norm = normalize_value(norm, props.get(k))
        items.append((k, json.dumps(norm, sort_keys=True, ensure_ascii=False)))
    return call.name, tuple(items)


def validate_call(call: ToolCall, index: dict[str, dict[str, Any]] | None = None) -> list[str]:
    """Return a list of problems (empty = valid): unknown tool, missing/extra args, wrong type or enum."""
    index = index or tool_index()
    if call.name not in index:
        return [f"unknown tool {call.name}"]
    schema = index[call.name]["input_schema"]
    props = schema.get("properties", {})
    problems = []
    for r in schema.get("required", []):
        if r not in call.arguments:
            problems.append(f"{call.name}: missing {r}")
    for k, v in call.arguments.items():
        if k not in props:
            problems.append(f"{call.name}: unexpected arg {k}")
            continue
        p = props[k]
        t = p.get("type")
        ok = True
        if t == "integer":
            ok = isinstance(v, int) and not isinstance(v, bool)
        elif t == "number":
            ok = isinstance(v, (int, float)) and not isinstance(v, bool)
        elif t == "boolean":
            ok = isinstance(v, bool)
        elif t == "string":
            ok = isinstance(v, str)
        if not ok:
            problems.append(f"{call.name}.{k}: expected {t}, got {type(v).__name__}")
            continue
        if "enum" in p and v not in p["enum"]:
            problems.append(f"{call.name}.{k}: {v!r} not in enum")
        if "minimum" in p and isinstance(v, (int, float)) and v < p["minimum"]:
            problems.append(f"{call.name}.{k}: below minimum")
        if "maximum" in p and isinstance(v, (int, float)) and v > p["maximum"]:
            problems.append(f"{call.name}.{k}: above maximum")
    return problems


def calls_equal(pred: list[ToolCall], gold: list[ToolCall], index: dict[str, dict[str, Any]] | None = None) -> bool:
    """Exact match of the ordered call list after normalization (name + normalized args)."""
    if len(pred) != len(gold):
        return False
    return all(normalize_call(p, index) == normalize_call(g, index) for p, g in zip(pred, gold))

"""Verifiable rewards for GRPO, plus the same scoring used by the eval runners.

Grounding: reward 1 if the predicted point lies inside the target box, else 0.
Planner: reward 1 for an exact tool-call match (name + normalized args, in order); clarify and
decline cases reward asking or answering without any tool call; calling a tool when the right
behaviour was not to act costs a penalty (wrong-action rate is a product metric).

All functions follow the TRL reward signature `f(prompts, completions, **dataset_columns)` and
return one float per completion. Completions may be plain strings or conversational
`[{"role": "assistant", "content": ...}]` lists.
"""

from __future__ import annotations

import json
import re
from typing import Any, Sequence

from .toolcalls import ToolCall, calls_equal, normalize_call, parse_tool_calls, render_tool_calls, tool_index, validate_call

# ---------------------------------------------------------------- grounding

_JSON_XY = re.compile(r"\{[^{}]*\}")
_PAIR = re.compile(r"\(?\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*\)?")
_THINK = re.compile(r"<think>.*?</think>", re.S)


def _message_text(m: dict[str, Any]) -> str:
    content = m.get("content") or ""
    if isinstance(content, list):
        content = "".join(p.get("text", "") for p in content if isinstance(p, dict))
    text = str(content)
    # TRL may have parsed the output into structured tool_calls; render them back to our XML form.
    calls = []
    for tc in m.get("tool_calls") or []:
        fn = tc.get("function", tc)
        args = fn.get("arguments", {})
        if isinstance(args, str):
            try:
                args = json.loads(args)
            except json.JSONDecodeError:
                args = {}
        calls.append(ToolCall(fn.get("name", ""), args))
    if calls and "<tool_call>" not in text:
        text = (text + "\n" + render_tool_calls(calls)).strip()
    return text


def completion_text(c: Any) -> str:
    if isinstance(c, str):
        return c
    if isinstance(c, list) and c:
        last = c[-1]
        if isinstance(last, dict):
            return _message_text(last)
    if isinstance(c, dict):
        return _message_text(c)
    return str(c)


def parse_point(text: str) -> tuple[float, float] | None:
    """Parse a click point in the model's [0, 1000] normalized space. Returns None if unparseable.

    Accepts Holo's JSON `{"x": 781, "y": 648}` first, then `click(x, y)` / `(x, y)` fallbacks.
    """
    text = _THINK.sub("", text or "").strip()
    for m in _JSON_XY.finditer(text):
        try:
            obj = json.loads(m.group(0))
        except json.JSONDecodeError:
            continue
        if isinstance(obj, dict) and "x" in obj and "y" in obj:
            try:
                return float(obj["x"]), float(obj["y"])
            except (TypeError, ValueError):
                continue
    m = _PAIR.search(text)
    if m:
        return float(m.group(1)), float(m.group(2))
    return None


def point_in_box(pt: tuple[float, float] | None, box: Sequence[float]) -> bool:
    if pt is None:
        return False
    x0, y0, x1, y1 = box
    return x0 <= pt[0] <= x1 and y0 <= pt[1] <= y1


def box_center_distance(pt: tuple[float, float], box: Sequence[float]) -> float:
    cx, cy = (box[0] + box[2]) / 2, (box[1] + box[3]) / 2
    return ((pt[0] - cx) ** 2 + (pt[1] - cy) ** 2) ** 0.5


def ground_click_reward(prompts=None, completions=None, bbox=None, **kwargs) -> list[float]:
    """1.0 if the predicted point is inside bbox (normalized to [0, 1000]), else 0.0."""
    out = []
    for comp, box in zip(completions, bbox):
        out.append(1.0 if point_in_box(parse_point(completion_text(comp)), _box(box)) else 0.0)
    return out


def ground_shaped_reward(prompts=None, completions=None, bbox=None, shaping: float = 0.0, **kwargs) -> list[float]:
    """Optional: inside box = 1.0, else up to `shaping` for being near (never above a hit)."""
    out = []
    for comp, box in zip(completions, bbox):
        b = _box(box)
        pt = parse_point(completion_text(comp))
        if pt is None:
            out.append(0.0)
        elif point_in_box(pt, b):
            out.append(1.0)
        else:
            d = box_center_distance(pt, b)
            out.append(max(0.0, shaping * (1.0 - min(d / 1000.0, 1.0))))
    return out


def ground_format_reward(prompts=None, completions=None, **kwargs) -> list[float]:
    return [1.0 if parse_point(completion_text(c)) is not None else 0.0 for c in completions]


def _box(b: Any) -> list[float]:
    if isinstance(b, str):
        b = json.loads(b)
    return [float(v) for v in b]


# ---------------------------------------------------------------- planner

# target kinds
KIND_CALLS = "calls"  # must emit exactly these tool calls
KIND_CLARIFY = "clarify"  # must ask a question, no tool call
KIND_NO_TOOL = "no_tool"  # must answer or decline in text, no tool call


def has_question(text: str) -> bool:
    t = _THINK.sub("", text or "")
    t = re.sub(r"<tool_call>.*?</tool_call>", "", t, flags=re.S)
    return "?" in t


def score_planner(text: str, target: dict[str, Any], index: dict[str, dict] | None = None) -> dict[str, float]:
    """Score one planner completion against a target.

    target = {"kind": "calls", "calls": [{"name":..., "arguments":{...}}, ...]}
           | {"kind": "clarify"} | {"kind": "no_tool"}
    Returns exact (0/1), name_ok (0/1), valid (0/1), wrong_action (0/1), reward (float).
    """
    index = index or tool_index()
    kind = target.get("kind", KIND_CALLS)
    pred = parse_tool_calls(text)
    if kind == KIND_CALLS:
        gold = [ToolCall(c["name"], c.get("arguments", {})) for c in target["calls"]]
        exact = calls_equal(pred, gold, index)
        names_ok = [p.name for p in pred] == [g.name for g in gold]
        valid = bool(pred) and all(not validate_call(p, index) for p in pred)
        wrong = 0.0 if (exact or not pred) else 1.0
        if exact:
            reward = 1.0
        elif names_ok and valid:
            reward = 0.3  # right tool, wrong args: partial credit keeps the signal alive early on
        elif names_ok:
            reward = 0.15
        elif pred:
            reward = -0.2  # wrong or hallucinated tool
        else:
            reward = 0.0
        return {"exact": float(exact), "name_ok": float(names_ok), "valid": float(valid), "wrong_action": wrong, "reward": reward}
    # clarify / no_tool: the right behaviour is not to act
    acted = bool(pred)
    if kind == KIND_CLARIFY:
        ok = (not acted) and has_question(text)
    else:
        ok = not acted
    return {
        "exact": float(ok),
        "name_ok": float(ok),
        "valid": float(not acted),
        "wrong_action": float(acted),
        "reward": 1.0 if ok else (-0.5 if acted else 0.0),
    }


def _targets(target) -> list[dict]:
    return [json.loads(t) if isinstance(t, str) else t for t in target]


def planner_exact_reward(prompts=None, completions=None, target=None, **kwargs) -> list[float]:
    idx = tool_index()
    return [score_planner(completion_text(c), t, idx)["reward"] for c, t in zip(completions, _targets(target))]


def planner_format_reward(prompts=None, completions=None, target=None, **kwargs) -> list[float]:
    """Small bonus when the output is well formed for its kind. Used with a low reward weight."""
    out = []
    for c, t in zip(completions, _targets(target)):
        text = completion_text(c)
        calls = parse_tool_calls(text)
        if t.get("kind", KIND_CALLS) == KIND_CALLS:
            out.append(1.0 if calls and text.count("<tool_call>") == text.count("</tool_call>") else 0.0)
        else:
            out.append(1.0 if not calls and len(text.strip()) > 0 else 0.0)
    return out


def summarize(scores: list[dict[str, float]]) -> dict[str, float]:
    n = max(1, len(scores))
    return {k: sum(s[k] for s in scores) / n for k in ("exact", "name_ok", "valid", "wrong_action", "reward")}


__all__ = [
    "parse_point",
    "point_in_box",
    "ground_click_reward",
    "ground_shaped_reward",
    "ground_format_reward",
    "score_planner",
    "planner_exact_reward",
    "planner_format_reward",
    "summarize",
    "completion_text",
    "normalize_call",
]

"""Prompt construction shared by training, eval and (by contract) the serving agent.

Grounder: the exact Holo localization prompt from H Company's Models API docs
(hub.hcompany.ai/models-api/element-localization), thinking off, temperature 0.
Output is JSON `{"x": int, "y": int}` in [0, 1000] normalized image space, origin top-left.

Planner: a compact system prompt with platform and context; the tool schema is passed through the
chat template `tools=` argument (never hand-copied into the prompt).
"""

from __future__ import annotations

import json
from typing import Any

# What pydantic's model_json_schema() gives for the docs' VisualLocalizerOutput model.
LOCALIZER_SCHEMA: dict[str, Any] = {
    "properties": {
        "x": {"description": "X coordinate as integer in [0, 1000]", "maximum": 1000, "minimum": 0, "title": "X", "type": "integer"},
        "y": {"description": "Y coordinate as integer in [0, 1000]", "maximum": 1000, "minimum": 0, "title": "Y", "type": "integer"},
    },
    "required": ["x", "y"],
    "title": "VisualLocalizerOutput",
    "type": "object",
}


def ground_prompt(instruction: str) -> str:
    return (
        "Localize an element on the GUI image according to the provided target "
        "and output a click position.\n"
        f" * You must output a valid JSON following the format: {LOCALIZER_SCHEMA}\n"
        f" Your target is:\n{instruction}"
    )


def ground_answer(x: int, y: int) -> str:
    """The training target text. Compact JSON keeps completions near 12 tokens."""
    return json.dumps({"x": int(x), "y": int(y)})


def ground_messages(instruction: str, image: Any) -> list[dict[str, Any]]:
    """Conversational prompt with one image block, as TRL and processors expect."""
    return [
        {
            "role": "user",
            "content": [
                {"type": "image", "image": image},
                {"type": "text", "text": ground_prompt(instruction)},
            ],
        }
    ]


PLANNER_SYSTEM = (
    "You are NightFoll, a quiet voice assistant that controls the user's computer by calling tools. "
    "Pick the single best tool for the request, or a short ordered sequence when one is clearly needed. "
    "Use direct system tools first; use ui_* tools only when no direct tool fits. "
    "If the request is ambiguous or missing a required detail, ask one short question instead of guessing. "
    "If no tool applies, reply briefly in text and do not call a tool. "
    "Never take an action the user did not ask for."
)


def planner_system(platform: str, context: dict[str, Any] | None = None) -> str:
    ctx = {"platform": platform}
    ctx.update(context or {})
    lines = [PLANNER_SYSTEM, "", "Context:"]
    for k in sorted(ctx):
        lines.append(f"- {k}: {ctx[k]}")
    return "\n".join(lines)

"""Load spec/versions/tools.0.3.2.json (the contract of the command suite) and convert it to OpenAI tool format."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SPEC_PATH = ROOT / "spec" / "versions" / "tools.0.3.2.json"
SUITE_PATH = ROOT / "evals" / "commands" / "suite.v1.jsonl"
ALIASES_PATH = ROOT / "evals" / "commands" / "aliases.json"
PROMPT_PATH = ROOT / "evals" / "prompts" / "planner.v1.txt"

READONLY = {
    "app_list_running", "audio_get_volume", "dock_list", "window_list", "browser_tab_list",
    "file_search", "ui_tree", "screen_capture",
    "display_get_brightness", "display_get_dark_mode", "system_get_toggle",
}


def load_spec(path=SPEC_PATH):
    return json.loads(Path(path).read_text())


def openai_tools(spec, platform=None, exclude=()):
    out = []
    for t in spec["tools"]:
        if platform and platform not in t["platforms"]:
            continue
        if t["name"] in exclude:
            continue
        out.append({
            "type": "function",
            "function": {
                "name": t["name"],
                "description": t["description"] + (" (needs confirmation)" if t["risk"] == "confirm" else ""),
                "parameters": t["input_schema"],
            },
        })
    return out


def tool_index(spec):
    return {t["name"]: t for t in spec["tools"]}


def load_suite(path=SUITE_PATH):
    return [json.loads(line) for line in Path(path).read_text().splitlines() if line.strip()]

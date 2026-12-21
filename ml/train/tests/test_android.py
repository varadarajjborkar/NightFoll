import hashlib
import json
import random

from nf_train import nf_android as A
from nf_train.data_plan import build_messages, pick_tools, tool_platform
from nf_train.eval_newaction import score_row
from nf_train.prompts import planner_system
from nf_train.toolcalls import ToolCall, android_tools, openai_tools, render_tool_calls

# hashes measured on the production code before the Android share was added: macOS and Windows prompts must not change
PINNED = {"macos": "2ae166c20307e34c", "windows": "dc5f94819257a555"}
# per platform, measured on dev at the 2026-12-21 merge; the Android share leaves them unchanged
TOOLS_SHA = {"macos": "faaffad08099d0a1", "windows": "b8d4a16354b00695"}


def _h(s):
    return hashlib.sha256(s.encode()).hexdigest()[:16]


def test_desktop_prompts_and_tools_byte_identical():
    for p, want in PINNED.items():
        assert _h(planner_system(p, {"frontmost_app": "Finder"})) == want
        row = {"platform": p, "source": "nightfoll-templates", "context": {"frontmost_app": "Finder"}, "messages": [{"role": "user", "content": "x"}], "tools": "nightfoll",
               "target": {"kind": "calls", "calls": [{"name": "app_open", "arguments": {"app": "Safari"}}]}}
        assert tool_platform(row) == p
        assert _h(json.dumps(pick_tools(row, random.Random(0), 1.0, p), sort_keys=True)) == TOOLS_SHA[p]
        assert build_messages(row)[0]["content"] == planner_system(p, {"frontmost_app": "Finder"})


def test_android_tool_list_and_rows():
    names = {t["function"]["name"] for t in android_tools()}
    assert len(names) == 19 and {"ui_swipe", "device_nav", "device_info", "app_list_installed"} <= names and "dock_list" not in names
    tr, ev = A.synthetic(400, 0, "train"), A.synthetic(300, 0, "eval")
    overlap = {e.utterance.casefold() for e in tr} & {e.utterance.casefold() for e in ev}
    assert len(overlap) < 0.05 * len(ev)  # the builder passes exclude= so train and eval are exactly disjoint
    assert {"android.swipe", "android.nav", "android.app_open", "android.long_press"} <= {e.category for e in tr}
    row = A.to_planner_row(tr[0], "train", "nightfoll-android")
    assert row["platform"] == "android" and row["context"]["device"] and row["context"]["screen"]
    got = {t["function"]["name"] for t in pick_tools(row, random.Random(1), 0.0, tool_platform(row))}
    assert got <= names and {c["name"] for c in row["target"]["calls"]} <= got
    assert "- platform: android" in build_messages(row)[0]["content"]


def test_swipe_direction_is_the_finger_and_real_rows():
    eps = [{"episode_id": 1, "actions": [{"action_type": "scroll", "direction": "down", "app_name": None, "text": None, "x": None, "y": None},
                                          {"action_type": "open_app", "app_name": "Box", "direction": None, "text": None, "x": None, "y": None},
                                          {"action_type": "input_text", "app_name": None, "direction": None, "text": "JRR Tolkien", "x": None, "y": None},
                                          {"action_type": "navigate_back", "app_name": None, "direction": None, "text": None, "x": None, "y": None}],
           "step_instructions": ["Scroll down", "Open the Box app", "Type JRR Tolkien in the search bar", "Navigate back"]}]
    rows = {e.category: e for e, _ in A.from_android_control(eps)}
    assert rows["android.swipe_real"].calls[0].arguments == {"direction": "up"}
    assert rows["android.app_open_real"].calls[0].arguments == {"app": "Box"}
    assert rows["android.type_real"].calls[0].arguments == {"text": "JRR Tolkien"}
    assert rows["android.nav_real"].calls[0].arguments == {"target": "back"}
    ody = [{"tool": "ui_drag", "width": 1080, "height": 2400, "args": {"from_x": 500, "from_y": 1900, "to_x": 520, "to_y": 600}, "extra": {"device": "Pixel 8 Pro"}},
           {"tool": "ui_drag", "width": 1536, "height": 960, "args": {"from_x": 500, "from_y": 800, "to_x": 520, "to_y": 100}}]  # second one is a tablet, skipped
    r = A.from_odyssey(ody)
    assert len(r) == 1 and r[0][0].calls[0].arguments["direction"] == "up"


def test_score_distance_tolerance():
    out = render_tool_calls([ToolCall("ui_swipe", {"direction": "up", "distance": 0.8})])
    want = {"kind": "calls", "calls": [{"name": "ui_swipe", "arguments": {"direction": "up", "distance": 0.8}}]}
    assert score_row(out, want)["exact"] == 1.0
    assert score_row(render_tool_calls([ToolCall("ui_swipe", {"direction": "up"})]), want)["exact"] == 0.0
    assert score_row(render_tool_calls([ToolCall("ui_swipe", {"direction": "down", "distance": 0.8})]), want)["exact"] == 0.0
    plain = {"kind": "calls", "calls": [{"name": "ui_swipe", "arguments": {"direction": "up"}}]}
    assert score_row(render_tool_calls([ToolCall("ui_swipe", {"direction": "up", "distance": 0.5})]), plain)["exact"] == 1.0

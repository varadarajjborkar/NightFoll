import json

from nf_train.eval_newaction import desc_ok, ground_report, score_row
from nf_train.nf_newaction import PREFIX, from_tasks, synthetic, to_planner_row
from nf_train.toolcalls import render_tool_calls, ToolCall


def _out(*calls):
    return render_tool_calls([ToolCall(n, a) for n, a in calls])


def test_synthetic_valid_deterministic_and_disjoint():
    tr = synthetic(300, 0, "train")
    tr2 = synthetic(300, 0, "train")
    assert [e.utterance for e in tr] == [e.utterance for e in tr2]
    ev = synthetic(300, 0, "eval")
    strip = lambda es: {e.utterance.casefold() for e in es if e.category != "newaction.control"}  # noqa: E731
    assert not (strip(tr) & strip(ev))  # controls are a small shared set; the builder removes eval utterances from train
    cats = {e.category for e in tr}
    assert {"newaction.drag", "newaction.scroll", "newaction.hover", "newaction.click_mod", "newaction.click_hold", "newaction.key_hold"} <= cats
    for e in tr:
        for c in e.calls:
            for k in ("ref", "from_ref", "to_ref"):
                if k in c.arguments:
                    assert c.arguments[k].startswith(PREFIX)


def test_real_rows():
    t = [{"tool": "ui_drag", "instruction": "Drag the saturation slider to the right.", "source": "agentnet", "platform": "macos", "app": "figma", "args": {}},
         {"tool": "ui_scroll", "instruction": "Scroll down slightly in the file list.", "source": "agentnet", "platform": "windows", "app": "", "args": {"dy": 17}},
         {"tool": "ui_move", "instruction": "Move the cursor to the thing and prepare to click it.", "source": "agentnet", "platform": "macos", "app": "", "args": {}}]
    out = from_tasks(t)
    assert [e.calls[0].name for e, _ in out] == ["ui_drag", "ui_scroll"]  # AgentNet moves are not requested hovers
    assert out[1][0].calls[0].arguments["dy"] == 3
    r = to_planner_row(out[0][0], "train", "nightfoll-newaction")
    assert r["source"].startswith("nightfoll") and r["target"]["kind"] == "calls"


def test_scoring():
    tgt = {"kind": "calls", "calls": [{"name": "ui_drag", "arguments": {"from_ref": "screen:drag the volume slider to 75", "to_ref": "screen:drag the volume slider to 75"}}]}
    ok = _out(("ui_drag", {"from_ref": "screen:drag the volume slider to 75", "to_ref": "screen:drag the volume slider to 75"}))
    assert score_row(ok, tgt)["exact"] == 1.0
    near = _out(("ui_drag", {"from_ref": "screen:the volume slider to 75", "to_ref": "screen:the volume slider to 75"}))
    assert score_row(near, tgt)["exact"] == 1.0
    bare = _out(("ui_drag", {"from_x": 10, "from_y": 20, "to_x": 30, "to_y": 40}))
    s = score_row(bare, tgt)
    assert s["exact"] == 0.0 and s["bare_coordinates"] == 1.0 and s["wrong_action"] == 0.0
    wrong = _out(("ui_click", {"x": 1, "y": 2}))
    assert score_row(wrong, tgt)["wrong_action"] == 1.0
    none = score_row("I cannot do that.", tgt)
    assert none["called"] == 0.0 and none["wrong_action"] == 0.0
    sc = {"kind": "calls", "calls": [{"name": "ui_scroll", "arguments": {"ref": "screen:the inbox", "dy": 5}}]}
    assert score_row(_out(("ui_scroll", {"ref": "screen:the inbox", "dy": 7})), sc)["exact"] == 0.0
    assert score_row(_out(("ui_scroll", {"ref": "screen:the inbox", "dy": 7})), sc, "newaction.scroll_real")["exact"] == 1.0
    assert score_row(_out(("ui_scroll", {"ref": "screen:the inbox", "dy": -5})), sc, "newaction.scroll_real")["exact"] == 0.0
    mod = {"kind": "calls", "calls": [{"name": "ui_click", "arguments": {"ref": "screen:the Docs link", "modifiers": ["cmd", "shift"]}}]}
    assert score_row(_out(("ui_click", {"ref": "screen:the Docs link", "modifiers": ["shift", "cmd"]})), mod)["exact"] == 1.0
    assert desc_ok("screen:a b", "screen:x y") is False


def test_ground_report():
    rows = [{"id": "a#drag_start", "role": "drag_start", "action": "ui_drag", "mix_source": "s", "platform": "macos", "box_kind": "tolerance_box", "task_id": "a", "width": 1000, "height": 500, "point": [100, 100]},
            {"id": "a#drag_end", "role": "drag_end", "action": "ui_drag", "mix_source": "s", "platform": "macos", "box_kind": "tolerance_box", "task_id": "a", "width": 1000, "height": 500, "point": [500, 100]}]
    res = {"per_row": [{"id": "a#drag_start", "hit": True, "pt": [100, 200]}, {"id": "a#drag_end", "hit": False, "pt": [700, 200]}]}
    rep = ground_report(res, rows, res)
    assert rep["drag_pair_accuracy"]["acc"] == 0.0 and rep["by_role"]["drag_start"]["acc"] == 1.0
    assert rep["paired_vs_other"]["mcnemar_exact_p"] == 1.0
    json.dumps(rep)

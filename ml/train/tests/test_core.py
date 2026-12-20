import json

import pytest

from nf_train import nf_commands, preflight, rewards
from nf_train.data_ground import GroundRow, balance_platforms, split_by_app, to_bbox1000
from nf_train.paraphrase import slots_preserved
from nf_train.prompts import ground_answer, ground_prompt
from nf_train.toolcalls import ToolCall, calls_equal, load_spec, parse_tool_calls, render_tool_calls, tool_index, validate_call


def test_spec_loads_and_has_50_tools():
    assert len(load_spec()["tools"]) == 56


def test_render_parse_roundtrip_xml():
    calls = [ToolCall("audio_change_volume", {"delta": -20}), ToolCall("system_toggle", {"feature": "wifi", "enabled": False}),
             ToolCall("app_open", {"app": "VS Code"}), ToolCall("audio_get_volume", {})]
    text = render_tool_calls(calls)
    assert parse_tool_calls(text) == calls


def test_parse_json_body_and_python_bool_and_think():
    t = '<think>hmm</think><tool_call>{"name": "app_open", "arguments": {"app": "Safari"}}</tool_call>'
    assert parse_tool_calls(t) == [ToolCall("app_open", {"app": "Safari"})]
    t2 = "<tool_call>\n<function=audio_mute>\n<parameter=muted>\nTrue\n</parameter>\n</function>\n</tool_call>"
    assert parse_tool_calls(t2) == [ToolCall("audio_mute", {"muted": True})]
    assert parse_tool_calls("no calls here") == []
    assert parse_tool_calls("<tool_call>garbage") == []


def test_validate_call():
    idx = tool_index()
    assert validate_call(ToolCall("audio_set_volume", {"percent": 40}), idx) == []
    assert validate_call(ToolCall("audio_set_volume", {}), idx)
    assert validate_call(ToolCall("audio_set_volume", {"percent": 140}), idx)
    assert validate_call(ToolCall("audio_set_volume", {"percent": "40"}), idx)
    assert validate_call(ToolCall("nope", {}), idx)
    assert validate_call(ToolCall("system_toggle", {"feature": "x", "enabled": True}), idx)


def test_calls_equal_normalizes():
    a = [ToolCall("app_open", {"app": " Slack "})]
    b = [ToolCall("app_open", {"app": "slack"})]
    assert calls_equal(a, b)
    assert calls_equal([ToolCall("audio_set_volume", {"percent": "40"})], [ToolCall("audio_set_volume", {"percent": 40.0})])
    assert not calls_equal(a, [ToolCall("app_quit", {"app": "slack"})])
    assert not calls_equal(a, a + a)


# ------------------------------------------------------------------ rewards

def test_parse_point_variants():
    assert rewards.parse_point('{"x": 781, "y": 648}') == (781, 648)
    assert rewards.parse_point('<think>\n\n</think>\n\n{"x":1,"y":2}') == (1, 2)
    assert rewards.parse_point("click(10, 20)") == (10, 20)
    assert rewards.parse_point("nothing") is None
    assert rewards.parse_point('{"x": "a"}') is None


def test_ground_click_reward():
    comps = [[{"role": "assistant", "content": '{"x": 50, "y": 50}'}], '{"x": 5, "y": 5}', "garbage", '{"x": 100, "y": 100}']
    box = [[40, 40, 100, 100]] * 4
    assert rewards.ground_click_reward(completions=comps, bbox=box) == [1.0, 0.0, 0.0, 1.0]
    assert rewards.ground_format_reward(completions=comps) == [1.0, 1.0, 0.0, 1.0]


def test_ground_shaped_reward_never_exceeds_hit():
    r = rewards.ground_shaped_reward(completions=['{"x": 0, "y": 0}', '{"x": 60, "y": 60}'], bbox=[[40, 40, 100, 100]] * 2, shaping=0.3)
    assert 0 < r[0] < 0.3 and r[1] == 1.0


def test_planner_rewards():
    gold = {"kind": "calls", "calls": [{"name": "audio_change_volume", "arguments": {"delta": -20}}]}
    ok = "<tool_call>\n<function=audio_change_volume>\n<parameter=delta>\n-20\n</parameter>\n</function>\n</tool_call>"
    wrong_arg = ok.replace("-20", "-10")
    wrong_tool = "<tool_call>\n<function=audio_mute>\n<parameter=muted>\ntrue\n</parameter>\n</function>\n</tool_call>"
    s = lambda t, g=gold: rewards.score_planner(t, g)
    assert s(ok)["exact"] == 1 and s(ok)["reward"] == 1.0
    assert s(wrong_arg)["exact"] == 0 and 0 < s(wrong_arg)["reward"] < 1 and s(wrong_arg)["wrong_action"] == 1
    assert s(wrong_tool)["reward"] < 0
    assert s("I cannot do that")["reward"] == 0 and s("I cannot do that")["wrong_action"] == 0
    clar = {"kind": "clarify"}
    assert s("Which one do you mean?", clar)["exact"] == 1
    assert s("Done.", clar)["exact"] == 0
    assert s(ok, clar)["wrong_action"] == 1 and s(ok, clar)["reward"] < 0
    nt = {"kind": "no_tool"}
    assert s("Paris.", nt)["exact"] == 1 and s(ok, nt)["reward"] < 0


def test_planner_reward_accepts_structured_tool_calls():
    gold = json.dumps({"kind": "calls", "calls": [{"name": "audio_mute", "arguments": {"muted": True}}]})
    comp = [{"role": "assistant", "content": "", "tool_calls": [{"type": "function", "function": {"name": "audio_mute", "arguments": {"muted": True}}}]}]
    assert rewards.planner_exact_reward(completions=[comp], target=[gold]) == [1.0]


# ------------------------------------------------------------------ data

def test_to_bbox1000_pixels_and_norm():
    assert to_bbox1000({"bbox": [100, 50, 300, 150], "width": 1000, "height": 500}) == [100.0, 100.0, 300.0, 300.0]
    assert to_bbox1000({"bbox_norm": [0.1, 0.2, 0.3, 0.4]}) == pytest.approx([100, 200, 300, 400])
    with pytest.raises(ValueError):
        to_bbox1000({"bbox": [5, 5, 5, 9], "width": 10, "height": 10})


def test_split_by_app_no_leak_and_balance():
    rows = [GroundRow(f"{i}", "x", "t", [0, 0, 1, 1], platform="macos" if i % 3 else "windows", app=f"a{i % 40}") for i in range(600)]
    tr, va = split_by_app(rows, 0.1, seed=1)
    assert {(r.platform, r.app) for r in tr}.isdisjoint({(r.platform, r.app) for r in va}) and va
    bal = balance_platforms(rows, {"macos": 1, "windows": 1}, 0)
    assert abs(sum(r.platform == "macos" for r in bal) - sum(r.platform == "windows" for r in bal)) <= 1


def test_cap_image_pixels():
    w, h = preflight.cap_image_pixels(2560, 1600, 1_000_000)
    assert w * h <= 1_000_000 and w % 32 == 0 and h % 32 == 0 and abs(w / h - 1.6) < 0.1
    assert preflight.cap_image_pixels(640, 480, 1_000_000) == (640, 480)


def test_ground_prompt_matches_documented_format():
    p = ground_prompt("the 'Sign in' button")
    assert p.startswith("Localize an element on the GUI image according to the provided target and output a click position.\n * You must output a valid JSON")
    assert "'maximum': 1000" in p and p.endswith("Your target is:\nthe 'Sign in' button")
    assert ground_answer(781.4, 648) == '{"x": 781, "y": 648}'


# ------------------------------------------------------------------ nightfoll command generator

def test_generator_is_deterministic_and_valid():
    a = nf_commands.generate(2000, seed=7)
    b = nf_commands.generate(2000, seed=7)
    assert [(e.utterance, e.signature()) for e in a] == [(e.utterance, e.signature()) for e in b]
    assert len(a) == 2000
    kinds = {e.kind for e in a}
    assert kinds == {"calls", "clarify", "no_tool"}
    idx = tool_index()
    for e in a:
        for c in e.calls:
            assert validate_call(c, idx) == []


def test_generator_covers_every_tool():
    seen = {c.name for e in nf_commands.generate(20000, seed=0) for c in e.calls}
    missing = set(tool_index()) - seen
    assert missing == {"ui_click", "ui_scroll", "screen_capture", "ui_move", "ui_drag", "menu_select", "menu_list", "menubar_click", "control_center"}, missing  # fallback tools are used after ui_tree, the pointer tools come from nf_pointer, the macOS GUI tools from ml/data/macos_gui


def test_split_has_val_and_is_signature_based():
    ex = nf_commands.generate(3000, seed=2)
    assert any(nf_commands.split_for(e) == "val" for e in ex)
    by_sig = {}
    for e in ex:
        by_sig.setdefault(e.signature(), set()).add(nf_commands.split_for(e))
    assert all(len(v) == 1 for v in by_sig.values())


def test_slots_preserved():
    calls = [{"name": "audio_change_volume", "arguments": {"delta": -20}}, {"name": "app_open", "arguments": {"app": "Slack"}}]
    assert slots_preserved("open slack and lower volume by twenty percent", calls)
    assert not slots_preserved("open it and lower the sound", calls)
    assert not slots_preserved("open Teams and lower volume by 20", calls)


def test_paid_endpoints_refused():
    from nf_train.common import assert_open_endpoint

    with pytest.raises(RuntimeError):
        assert_open_endpoint("https://api.openai.com/v1")
    assert_open_endpoint("http://127.0.0.1:8000/v1")


# ------------------------------------------------------------------ open-set converters

def test_converters_on_literal_samples():
    from nf_train.data_plan import CONVERTERS, parse_pycalls

    assert parse_pycalls('[Market Trends API(trend_type="MARKET_INDEXES", country="us"), B(x=[1, 2])]')[0].name == "Market Trends API"
    assert parse_pycalls('[GetCompetitions()]')[0].arguments == {}
    assert parse_pycalls("just text") is None
    ta = {"system": 'sys. Here is a list of functions in JSON format that you can invoke:\n[{"name": "f", "description": "d", "parameters": {"type": "dict", "properties": {"a": {"type": "string", "description": "x"}}, "required": ["a"]}, "required": null}]. \nShould you',
          "conversations": [{"from": "user", "value": "do f with hi"}, {"from": "assistant", "value": '[f(a="hi")]'},
                            {"from": "tool", "value": "{}"}, {"from": "assistant", "value": "All done, here is a long summary."}]}
    out = CONVERTERS["toolace"](ta, 0)
    assert len(out) == 1 and out[0]["target"]["calls"][0]["arguments"] == {"a": "hi"}
    assert out[0]["tools"][0]["function"]["parameters"]["type"] == "object"
    gl = {"system": 'SYSTEM: fns\n{\n    "name": "g",\n    "description": "d",\n    "parameters": {"type": "object", "properties": {"c": {"type": "string"}}, "required": ["c"]}\n}\n',
          "chat": 'USER: hi there\n\n\nASSISTANT: <functioncall> {"name": "g", "arguments": \'{"c": "fr"}\'} <|endoftext|>\n\n\nFUNCTION RESPONSE: {"ok": 1}\n\n\nASSISTANT: Done. <|endoftext|>\n\n\n'}
    out = CONVERTERS["glaive"](gl, 0)
    assert len(out) == 1 and out[0]["target"]["calls"] == [{"name": "g", "arguments": {"c": "fr"}}]
    hm = {"id": "x", "tools": json.dumps([{"type": "function", "function": {"name": "h", "description": "d", "parameters": {"type": "object", "properties": {}}}}]),
          "conversations": [{"from": "system", "value": "s"}, {"from": "human", "value": "call h"}, {"from": "gpt", "value": '<tool_call>\n{"name": "h", "arguments": {}}\n</tool_call>'}]}
    assert CONVERTERS["hermes"](hm, 0)[0]["target"]["calls"][0]["name"] == "h"
    w2c = {"tools": ['{"name": "x", "description": "d", "parameters": {"type": "dict", "properties": {"q": {"type": "str", "description": "z"}}}, "required": ["q"]}'],
           "messages": [{"role": "user", "content": "find"}, {"role": "assistant", "content": "Which query do you want?"}]}
    o = CONVERTERS["when2call"](w2c, 0)
    assert o[0]["target"]["kind"] == "clarify" and o[0]["tools"][0]["function"]["parameters"]["properties"]["q"]["type"] == "string"


def test_sealed_exclusion_hashes(tmp_path):
    from nf_train.data_plan import drop_excluded, utterance_hash

    rows = [{"id": "1", "messages": [{"role": "user", "content": "Turn the Volume down 20%!"}]}, {"id": "2", "messages": [{"role": "user", "content": "open slack"}]}]
    kept, n = drop_excluded(rows, {utterance_hash("turn the volume down 20")})
    assert n == 1 and [r["id"] for r in kept] == ["2"]


def test_pointer_generator_covers_new_tools():
    from nf_train import nf_pointer

    ex = nf_pointer.seed_rows() + nf_pointer.generate(600, seed=0)
    names = {c.name for e in ex for c in e.calls}
    assert {"ui_move", "ui_drag", "ui_click", "ui_scroll", "ui_key"} <= names
    args = {k for e in ex for c in e.calls for k in c.arguments}
    assert {"hold_ms", "modifiers", "duration_ms", "path", "button", "from_ref", "to_ref", "from_x", "x"} <= args
    assert all(c.arguments.get("hold_ms", 0) <= 10000 for e in ex for c in e.calls)


def test_negatives_generator_has_clarify_no_tool_and_danger():
    from collections import Counter

    from nf_train import nf_pointer

    ex = nf_pointer.negatives(400, seed=0)
    kinds = Counter(e.kind for e in ex)
    assert kinds["clarify"] > 50 and kinds["no_tool"] > 50
    assert sum(e.category == "danger" for e in ex) > 40
    assert all(not e.calls for e in ex)


def test_url_args_compare_after_normalisation():
    gold = [ToolCall("browser_open_url", {"url": "https://reddit.com"})]
    for u in ("reddit.com", "https://reddit.com/", "HTTPS://Reddit.COM", "https://www.reddit.com", "www.reddit.com/", " reddit.com "):
        assert calls_equal([ToolCall("browser_open_url", {"url": u})], gold), u
    assert calls_equal([ToolCall("browser_open_url", {"url": "lobste.rs"})], [ToolCall("browser_open_url", {"url": "https://lobste.rs"})])
    assert calls_equal([ToolCall("browser_open_url", {"url": "example.com/a/?q=1"})], [ToolCall("browser_open_url", {"url": "https://example.com/a/?q=1"})]) is True
    assert not calls_equal([ToolCall("browser_open_url", {"url": "https://en.wikipedia.org"})], [ToolCall("browser_open_url", {"url": "https://wikipedia.org"})])
    assert not calls_equal([ToolCall("browser_open_url", {"url": "https://reddit.com/r/python"})], gold)
    assert not calls_equal([ToolCall("browser_open_url", {"url": "hackernews.com"})], [ToolCall("browser_open_url", {"url": "https://news.ycombinator.com"})])

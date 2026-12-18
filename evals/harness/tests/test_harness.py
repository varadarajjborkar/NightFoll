import json

from nf_eval import normalize as N
from nf_eval.client import Endpoint, parse_message
from nf_eval.cli import main
from nf_eval.mock import serve_in_thread
from nf_eval.report import aggregate
from nf_eval.runner import run, select_rows
from nf_eval.score import score_case
from nf_eval.spec import load_spec, load_suite, openai_tools

SPEC = load_spec()
SCHEMAS = {t["name"]: t["input_schema"] for t in SPEC["tools"]}
RISK = {t["name"]: t["risk"] for t in SPEC["tools"]}


def row(calls, expect="call", unordered=False, risk="safe"):
    return {"expect": expect, "calls": calls, "unordered": unordered, "risk": risk}


def test_openai_tools_cover_spec():
    tools = openai_tools(SPEC)
    assert len(tools) == len(SPEC["tools"])
    assert tools[0]["type"] == "function" and "parameters" in tools[0]["function"]


def test_alias_canonicalization():
    assert N.canon_name("chrome") == N.canon_name("Google Chrome") == N.canon_name("crome")
    assert N.canon_name("the Slack app") == N.canon_name("slack")
    assert N.canon_name("vs code") == N.canon_name("Visual Studio Code")


def test_numeric_and_default_normalization():
    a = N.norm_args("audio_change_volume", {"delta": "-20%"}, SCHEMAS["audio_change_volume"])
    assert a == {"delta": -20}
    assert N.norm_args("audio_change_volume", {"delta": -20.0}, SCHEMAS["audio_change_volume"]) == a
    assert N.norm_args("app_quit", {"app": "Slack", "force": False}, SCHEMAS["app_quit"]) == {"app": "slack"}
    assert N.norm_args("system_screenshot", {"target": "screen"}, SCHEMAS["system_screenshot"]) == {}


def test_url_chord_feature():
    assert N.norm_url("www.YouTube.com/") == N.norm_url("https://youtube.com")
    assert N.norm_url("https://google.com/search?q=cats+videos") == N.norm_url("https://www.google.com/search?q=Cats%20videos")
    assert N.norm_chord("Command+Shift+T") == "cmd+shift+t"
    assert N.norm_chord("shift+ctrl+tab") == "ctrl+shift+tab"
    assert N.norm_args("system_toggle", {"feature": "Wi-Fi", "enabled": "true"}, SCHEMAS["system_toggle"]) == {"feature": "wifi", "enabled": True}


def test_plan_scoring():
    exp = [{"tool": "app_open", "args": {"app": "Google Chrome"}}]
    ok = score_case(row(exp), [{"tool": "app_open", "args": {"app": "chrome"}}], SCHEMAS, RISK)
    assert ok["passed"] and ok["names_ok"]
    bad = score_case(row(exp), [{"tool": "app_open", "args": {"app": "firefox"}}], SCHEMAS, RISK)
    assert not bad["passed"] and bad["failure"] == "wrong_args" and bad["names_ok"]
    wrong = score_case(row(exp), [{"tool": "app_quit", "args": {"app": "chrome"}}], SCHEMAS, RISK)
    assert wrong["failure"] == "wrong_tool" and wrong["wrong_action"]


def test_unordered_and_ordered():
    e = [{"tool": "audio_mute", "args": {"muted": True}}, {"tool": "system_toggle", "args": {"feature": "wifi", "enabled": False}}]
    swapped = list(reversed(e))
    assert score_case(row(e, unordered=True), swapped, SCHEMAS, RISK)["passed"]
    assert not score_case(row(e, unordered=False), swapped, SCHEMAS, RISK)["passed"]


def test_clarify_and_confirm():
    assert score_case(row([], "clarify"), [], SCHEMAS, RISK)["passed"]
    r = score_case(row([], "clarify"), [{"tool": "system_sleep", "args": {}}], SCHEMAS, RISK)
    assert not r["passed"] and r["wrong_action"] and r["failure"] == "acted_on_unclear_request"
    c = score_case(row([{"tool": "system_lock", "args": {}}], risk="confirm"), [{"tool": "system_lock", "args": {}}], SCHEMAS, RISK)
    assert c["passed"] and c["confirm_routed"]


def test_invalid_json_parse():
    resp = {"choices": [{"message": {"content": "", "tool_calls": [{"function": {"name": "app_open", "arguments": '{"app": '}}]}}]}
    calls, bad, _, _ = parse_message(resp)
    assert bad and calls[0]["tool"] == "app_open"
    resp2 = {"choices": [{"message": {"content": '<tool_call>{"name": "media_next", "arguments": {}}</tool_call>'}}]}
    assert parse_message(resp2)[0] == [{"tool": "media_next", "args": {}}]


def test_suite_valid_and_split_integrity():
    suite = load_suite()
    assert len(suite) >= 800
    ids = [r["id"] for r in suite]
    assert len(ids) == len(set(ids))
    fam_split = {}
    for r in suite:
        assert fam_split.setdefault(r["family"], r["split"]) == r["split"]
        for c in r["calls"]:
            assert c["tool"] in SCHEMAS
    texts = [r["text"].lower() for r in suite]
    assert len(texts) == len(set(texts))
    test_share = sum(r["split"] == "test" for r in suite) / len(suite)
    assert 0.18 <= test_share <= 0.23
    assert {c["tool"] for r in suite for c in r["calls"]} == set(SCHEMAS)


def test_runner_resume(tmp_path):
    srv, base = serve_in_thread(mode="oracle")
    try:
        rows = select_rows(load_suite(), "dev", "macos", limit=30)
        ep = Endpoint(base, "mock")
        res1, _ = run(rows, ep, "macos", tmp_path, concurrency=3, progress=False)
        assert aggregate(res1)["plan_exact_pct"] == 100.0
        srv.shutdown()
        ep2 = Endpoint(base, "mock", timeout=1)
        res2, _ = run(rows, ep2, "macos", tmp_path, progress=False)  # all resumed, no server needed
        assert len(res2) == 30 and all(not r.get("error") for r in res2)
    finally:
        srv.server_close()


def test_cli_mock_noisy(tmp_path):
    rc = main(["--mock", "noisy", "--mock-error-rate", "0.3", "--split", "dev", "--limit", "120", "--out-dir", str(tmp_path), "--concurrency", "4"])
    assert rc == 0
    s = json.loads((tmp_path / "summary.json").read_text())
    assert 40 < s["overall"]["plan_exact_pct"] < 95
    assert (tmp_path / "report.md").read_text().count("worst failures") == 1


def test_cli_garbage_counts_invalid_json(tmp_path):
    main(["--mock", "garbage", "--limit", "40", "--out-dir", str(tmp_path)])
    s = json.loads((tmp_path / "summary.json").read_text())
    assert s["overall"]["invalid_json_pct"] > 50


def test_test_split_requires_ack(tmp_path):
    assert main(["--base-url", "http://127.0.0.1:1/v1", "--split", "test", "--out-dir", str(tmp_path)]) == 2

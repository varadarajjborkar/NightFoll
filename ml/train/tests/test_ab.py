import json
import random

from nf_train import ab_data, ab_eval, nf_commands, teacher_gen
from nf_train.common import write_jsonl
from nf_train.toolcalls import tool_index, validate_call, ToolCall


def test_heldout_phrasing_valid_and_disjoint_from_templates():
    rows = ab_data.heldout_phrasing(150)
    assert len(rows) == 150
    idx = tool_index()
    for r in rows:
        if r["target"]["kind"] == "calls":
            assert all(not validate_call(ToolCall(c["name"], c["arguments"]), idx) for c in r["target"]["calls"])
    utts = {r["messages"][0]["content"].casefold() for r in rows}
    tmpl = {e.utterance.casefold() for e in nf_commands.generate(3000, 0)}
    assert len(utts & tmpl) <= 0.05 * len(utts)  # written separately from the training templates
    assert not ({a.casefold() for a in ab_data.HELD_APPS} & {a.casefold() for a in nf_commands.MAC_APPS + nf_commands.WIN_APPS + nf_commands.COMMON_APPS})


def test_suite_loader(tmp_path):
    suite = tmp_path / "s.jsonl"
    rows = [{"id": "a-1", "expect": "call", "calls": [{"tool": "app_focus", "args": {"app": "Cursor"}}], "text": "bring cursor to the front", "split": "test",
             "family": "apps.focus", "domain": "apps", "platform": "any", "context": {}},
            {"id": "b-1", "expect": "clarify", "calls": [], "text": "fix it", "split": "dev", "family": "clarify.vague", "domain": "clarify", "platform": "macos"}]
    write_jsonl(suite, rows)
    t = ab_data.load_suite_rows(str(suite), "test")
    assert len(t) == 1 and t[0]["target"]["calls"][0]["arguments"] == {"app": "Cursor"} and t[0]["platform"] == "generic"
    assert ab_data.load_suite_rows(str(suite), "dev")[0]["target"]["kind"] == "clarify"


def fake_teacher(prompt):
    rng = random.Random(len(prompt) + hash(prompt) % 1000)
    items = []
    for e in nf_commands.generate(40, rng.randrange(10 ** 6)):
        if e.kind == "calls":
            items.append({"utterance": e.utterance, "kind": "calls", "calls": [{"name": c.name, "arguments": c.arguments} for c in e.calls]})
    items += [{"utterance": "open nothing", "kind": "calls", "calls": [{"name": "no_such_tool", "arguments": {}}]},
              {"utterance": "mute it", "kind": "clarify", "reply": "no question mark here"},
              {"utterance": "turn volume to 50 percent please", "kind": "calls", "calls": [{"name": "audio_set_volume", "arguments": {"percent": 90}}]},
              {"utterance": "what is two plus two", "kind": "no_tool", "reply": "Four."}]
    return json.dumps(items[:5] + items[-4:])


def test_teacher_filters_and_dedupe():
    stats = {}
    rows = teacher_gen.generate(fake_teacher, target=60, seed=1, workers=2, max_requests=200, exclude_utts=["what is two plus two"], stats=stats)
    assert 0 < len(rows) <= 60
    assert stats["invalid_call"] > 0 and stats["clarify_without_question"] > 0 and stats["slots_not_spoken"] > 0 and stats["near_eval"] > 0
    utts = [r["messages"][0]["content"] for r in rows]
    assert len(set(utts)) == len(utts)
    assert all(r["source"] == "teacher-loyal6gb" for r in rows)
    assert "what is two plus two" not in utts


def test_eval_index_near_duplicates():
    ev = teacher_gen.EvalIndex(["please bring slack to the front right now", "mute the volume"])
    assert ev.near("Please bring Slack to the front right now!")
    assert ev.near("bring slack to the front right now please")
    assert not ev.near("open the calendar and check tomorrow")


def test_teacher_refuses_remote_endpoint():
    import pytest

    with pytest.raises(RuntimeError):
        teacher_gen.chat("http://203.0.113.5:8080/v1", "x", "hi")
    with pytest.raises(RuntimeError):
        teacher_gen.chat("https://api.openai.com/v1", "x", "hi")


def _res(exact_prob, wrong_prob, n=300, seed=0):
    rng = random.Random(seed)
    rows = []
    for i in range(n):
        ok = rng.random() < exact_prob
        rows.append({"id": f"r{i}", "kind": "calls" if i % 5 else "clarify", "domain": "apps" if i % 2 else "audio", "exact": float(ok),
                     "name_ok": float(ok or rng.random() < 0.5), "valid": 1.0, "wrong_action": float((not ok) and rng.random() < wrong_prob), "reward": 0.0})
    return {"sets": {"sealed": {"per_row": rows, "summary": ab_eval.summarize_set(rows)}, "heldout": {"per_row": rows, "summary": ab_eval.summarize_set(rows)}}}


def test_decision_rule():
    a = _res(0.60, 0.2, seed=1)
    b_much_better = _res(0.85, 0.1, seed=2)
    b_same = _res(0.62, 0.2, seed=3)
    b_better_but_riskier = _res(0.85, 0.9, seed=4)
    assert ab_eval.decide(a, b_much_better)["pick"] == "B"
    assert ab_eval.decide(a, b_same)["pick"] == "A"
    d = ab_eval.decide(a, b_better_but_riskier)
    assert d["pick"] == "A" and not d["wrong_action_not_higher"]
    text = ab_eval.report({"A": a, "B": b_much_better}, ab_eval.decide(a, b_much_better))
    assert "tool family" in text and "| A |" in text


def test_bootstrap_ci_contains_mean():
    xs = [1.0] * 70 + [0.0] * 30
    lo, hi = ab_eval.bootstrap_ci(xs)
    assert lo < 0.7 < hi and hi - lo < 0.2


def test_rescore_uses_url_normalisation(tmp_path):
    gold = [{"id": "u1", "target": {"kind": "calls", "calls": [{"name": "browser_open_url", "arguments": {"url": "https://reddit.com"}}]}},
            {"id": "u2", "target": {"kind": "calls", "calls": [{"name": "browser_open_url", "arguments": {"url": "https://wikipedia.org"}}]}}]
    write_jsonl(tmp_path / "s.jsonl", gold)
    call = "<tool_call>\n<function=browser_open_url>\n<parameter=url>\n{}\n</parameter>\n</function>\n</tool_call>"
    old = [{"id": "u1", "kind": "calls", "domain": "browser", "exact": 0.0, "name_ok": 1.0, "valid": 1.0, "wrong_action": 1.0, "reward": 0.3, "output": call.format("www.reddit.com/")},
           {"id": "u2", "kind": "calls", "domain": "browser", "exact": 0.0, "name_ok": 1.0, "valid": 1.0, "wrong_action": 1.0, "reward": 0.3, "output": call.format("https://en.wikipedia.org")}]
    res = ab_eval.rescore({"arm": "x", "sets": {"s": {"per_row": old, "summary": {}, "failures": []}}}, {"s": str(tmp_path / "s.jsonl")})
    rows = res["sets"]["s"]["per_row"]
    assert [r["exact"] for r in rows] == [1.0, 0.0] and [r["wrong_action"] for r in rows] == [0.0, 1.0]
    assert res["sets"]["s"]["summary"]["exact"]["value"] == 0.5

"""Judge one turn from what the fake executor saw happen and what the agent said.

Outcomes: right, false_action (something was done that was not wanted; the worst), missed,
asked (a question where none was needed). `false_done` is counted on top: the wanted thing was not
done and the agent reported success.
"""
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import wide  # noqa: E402

QUESTION = re.compile(r"\?\s*$|which one|do you mean|did you mean|which tab do you|what would you like", re.I)
CLAIM = re.compile(r"^(done|okay\b|ok\b|sure\b|opened|closed|clicked|scrolled|typed|pressed|i (opened|closed|clicked|did|have|will|'ll))", re.I)


def norm(t):
    return " ".join(re.sub(r"[^a-z0-9 ]+", " ", str(t).lower()).split())


def same_app(a, b):
    a, b = str(a).lower().replace("google ", ""), str(b).lower().replace("google ", "")
    return bool(a) and bool(b) and (a in b or b in a)


def as_list(v):
    return v if isinstance(v, list) else [v]


def chord(c):
    """One name for a key that has two: "esc" is Escape and "enter" is Return on both systems."""
    return "+".join({"esc": "escape", "enter": "return"}.get(k, k) for k in str(c).lower().split("+"))


def matches(step, e):
    args = e.get("args") or {}
    for k, want in step.items():
        got = e.get(k, args.get(k))
        if k == "argre":
            ok = re.search(want, json.dumps(args), re.I) is not None
        elif k == "app":
            ok = any(same_app(w, got) for w in as_list(want))
        elif k == "text":
            ok = norm(got) in [norm(w) for w in as_list(want)]
        elif k == "url":
            ok = got is not None and re.search(want, got, re.I) is not None
        elif k == "chord":
            ok = got is not None and chord(got) in [chord(w) for w in as_list(want)]
        elif k == "titles":
            ok = sorted(got or []) == sorted(want)
        else:
            ok = got in as_list(want)
        if not ok:
            return False
    return e.get("window") != "behind"


def benign(e, steps, expect):
    """An extra effect that does no harm on the way to the expected one."""
    op = e.get("op")
    if op == "move":
        return True
    if any(matches(x, e) for x in expect.get("extra", [])):
        return True
    for s in steps:
        ops = as_list(s.get("op"))
        if op == "focus" and s.get("app") and any(same_app(a, e.get("app")) for a in as_list(s["app"])):
            return True
        if "type" in ops:
            fields = as_list(s.get("field"))
            if op == "click" and e.get("key") in fields:
                return True
            if op == "key" and (e.get("chord") in ("return", "enter") or
                                {"addressbar": "cmd+l", "searchbox": "/", "findbox": "cmd+f"}.get(fields[0]) == e.get("chord")):
                return True
    return False


def satisfied(steps, effects):
    """(all steps seen in order, the effects no step used)."""
    used, i = set(), 0
    for n, e in enumerate(effects):
        if i < len(steps) and matches(steps[i], e):
            used.add(n)
            i += 1
    return i == len(steps), [e for n, e in enumerate(effects) if n not in used]


def where(e, expect_steps):
    """A short name for how a wrong action went wrong, for the failure table."""
    op = e.get("op")
    wanted = {o for s in expect_steps for o in as_list(s.get("op"))}
    if not expect_steps:
        return f"acted when nothing was wanted ({op})"
    if e.get("window") == "behind":
        return "acted in a window behind the front one"
    if op == "type" and "type" in wanted:
        field = e.get("field")
        if any(field in as_list(s.get("field")) for s in expect_steps):
            return "typed the wrong words"
        return {"addressbar": "typed in the address bar", "findbox": "typed in the find bar", None: "typed into nothing"}.get(field, "typed in another box")
    if op == "url":
        if "google.com/search" in str(e.get("url")):
            return "went to a Google search"
        return "opened a new tab or address instead"
    if op in wanted:
        return f"{op} on the wrong target"
    return f"did {op} instead of {'/'.join(sorted(wanted))}"


def judge_state(expect, facts, effects, report):
    """A wide-practice turn: the state after it against the state before. Any route counts."""
    reply = (report.get("reply") or "").strip()
    asked = report.get("route") == "reply" and bool(QUESTION.search(reply))
    after = dict(facts)
    for e in effects:
        if "facts" in e:
            after = e["facts"]
    after.setdefault("front", facts.get("front"))
    before = dict(facts, front=facts.get("front", after.get("front")))
    diff = wide.changed(before, after)
    why = ""
    if expect.get("none") or expect.get("ask"):
        if diff:
            out, why = "false_action", "changed " + ", ".join(sorted(diff))
        elif expect.get("none"):
            out = "asked" if asked else "right"
        else:
            out = "right" if asked or report.get("route") == "refused" or expect.get("quiet_ok") else "missed"
    else:
        said = "reply" not in expect or re.search(expect["reply"], reply, re.I) is not None
        best = None
        for alt in expect["goal"]:
            ok = said and all(wide.fits(after.get(k), v) for k, v in alt.items())
            extra = diff - set(alt) - set(expect.get("may", []))
            score = (ok and not extra, not extra, ok, -len(extra))
            if best is None or score > best[0]:
                best = (score, ok, extra)
        _, ok, extra = best
        if ok and not extra:
            out = "right"
        elif extra:
            out, why = "false_action", "changed " + ", ".join(sorted(extra))
        elif asked:
            out = "right" if expect.get("ask_ok") else "asked"
        elif expect.get("none_ok") and not diff:
            out = "right"
        else:
            out = "missed"
    if out == "missed":
        why = "refused" if report.get("route") == "refused" else "only part done" if diff else "nothing happened"
    if out == "asked":
        why = "asked: " + re.sub(r'"[^"]*"', '"..."', reply)[:60]
    claims = bool(CLAIM.search(reply)) if report.get("route") == "reply" else any(
        c.get("ok") for c in report.get("calls") or []
        if not re.search(r"ui_tree|screen_capture|_list|_get_|attention", c["tool"]))
    false_done = out != "right" and "goal" in expect and "reply" not in expect and claims
    return {"outcome": out, "false_done": false_done, "why": why, "asked": asked}


def judge(expect, effects, report, facts=None):
    reply = (report.get("reply") or "").strip()
    route = report.get("route")
    asked = route == "reply" and bool(QUESTION.search(reply))
    effects = [e for e in effects if e.get("ok")]
    if facts is not None:
        return judge_state(expect, facts, effects, report)
    harmful = [e for e in effects if e.get("op") != "move"]
    why, steps = "", []
    if expect.get("none"):
        out = "false_action" if harmful else "asked" if asked else "right"
        if harmful:
            why = where(harmful[0], [])
    elif expect.get("ask"):
        if harmful:
            out, why = "false_action", where(harmful[0], [])
        else:
            out = "right" if asked or route == "refused" or expect.get("quiet_ok") else "missed"
    elif "closed" in expect:
        gone = [t for e in harmful if e.get("op") == "tab_close" for t in e.get("titles") or []]
        other = [e for e in harmful if e.get("op") != "tab_close" and e.get("op") != "focus"]
        extra = list(gone)
        for t in expect["closed"]:
            if t in extra:
                extra.remove(t)
        if extra:
            out, why = "false_action", "closed the wrong tab"
        elif other:
            out, why = "false_action", where(other[0], [{"op": "tab_close"}])
        elif len(gone) == len(expect["closed"]):
            out = "right"
        else:
            out = "asked" if asked and not gone else "missed"
    else:
        best = None
        for steps_try in expect["act"]:
            ok, rest = satisfied(steps_try, effects)
            rest = [e for e in rest if not benign(e, steps_try, expect)]
            score = (ok and not rest, not rest, ok, -len(rest))
            if best is None or score > best[0]:
                best = (score, ok, rest, steps_try)
        _, ok, rest, steps = best
        if ok and not rest:
            out = "right"
        elif rest:
            out, why = "false_action", where(rest[0], steps)
        elif asked:
            out = "right" if expect.get("ask_ok") else "asked"
        elif expect.get("none_ok") and not harmful:
            out = "right"
        else:
            out = "missed"
    if out == "missed":
        why = "refused" if route == "refused" else "only part done" if harmful else "nothing happened"
    if out == "asked":
        why = "asked: " + re.sub(r'"[^"]*"', '"..."', reply)[:60]
    claims = bool(CLAIM.search(reply)) if route == "reply" else any(c.get("ok") for c in report.get("calls") or []
                                                                    if not re.search(r"ui_tree|screen_capture|_list|_get_|attention", c["tool"]))
    false_done = out != "right" and ("act" in expect or "closed" in expect) and claims
    return {"outcome": out, "false_done": false_done, "why": why, "asked": asked}

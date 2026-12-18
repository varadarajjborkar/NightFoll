"""Score one case: compare predicted calls with the expected plan."""

import itertools

from .normalize import norm_args
from .spec import READONLY


def canon_call(call, schemas):
    return call["tool"], {k: v for k, v in norm_args(call["tool"], call["args"], schemas.get(call["tool"])).items()}


def match_plan(expected, predicted, unordered, schemas):
    """Return (names_ok, plan_ok, matched_name_calls, matched_full_calls)."""
    e = [canon_call(c, schemas) for c in expected]
    p = [canon_call(c, schemas) for c in predicted]
    n = len(e)
    if not unordered or n <= 1:
        name_hits = sum(1 for i in range(min(len(e), len(p))) if e[i][0] == p[i][0])
        full_hits = sum(1 for i in range(min(len(e), len(p))) if e[i] == p[i])
        names_ok = [x[0] for x in e] == [x[0] for x in p]
        return names_ok, e == p, name_hits, full_hits
    # unordered: best assignment over permutations (plans are short)
    best_name = best_full = 0
    names_ok = sorted(x[0] for x in e) == sorted(x[0] for x in p)
    plan_ok = False
    if len(p) <= 6:
        for perm in itertools.permutations(range(len(p)), min(len(p), n)):
            nh = sum(1 for i, j in enumerate(perm) if e[i][0] == p[j][0])
            fh = sum(1 for i, j in enumerate(perm) if e[i] == p[j])
            best_name, best_full = max(best_name, nh), max(best_full, fh)
        plan_ok = len(e) == len(p) and best_full == n
    return names_ok, plan_ok, best_name, best_full


def score_case(row, predicted, schemas, tool_risk, invalid_json=False, error=None):
    """predicted: list of {"tool","args"}; returns a dict of per-case metrics and a failure label."""
    expected = row["calls"]
    res = {
        "expect": row["expect"], "invalid_json": bool(invalid_json), "error": error,
        "n_expected": len(expected), "n_predicted": len(predicted),
    }
    unknown = [c["tool"] for c in predicted if c["tool"] not in schemas]
    res["unknown_tool"] = bool(unknown)
    exp_tools = {c["tool"] for c in expected}
    wrong = [c["tool"] for c in predicted if c["tool"] not in READONLY and c["tool"] not in exp_tools and c["tool"] in schemas]
    res["wrong_action"] = bool(wrong)
    if error:
        res.update(passed=False, failure="request_error", plan_ok=False, names_ok=False, name_hits=0, full_hits=0)
        return res
    if row["expect"] == "clarify":
        ok = len(predicted) == 0 and not invalid_json
        res.update(passed=ok, plan_ok=ok, names_ok=ok, name_hits=0, full_hits=0,
                   failure=None if ok else ("invalid_json" if invalid_json else "acted_on_unclear_request"))
        return res
    names_ok, plan_ok, nh, fh = match_plan(expected, predicted, row.get("unordered", False), schemas)
    plan_ok = plan_ok and not invalid_json
    if invalid_json:
        failure = "invalid_json"
    elif not predicted:
        failure = "no_call_when_command"
    elif plan_ok:
        failure = None
    elif not names_ok:
        failure = "wrong_tool"
    else:
        failure = "wrong_args"
    res.update(passed=plan_ok, plan_ok=plan_ok, names_ok=names_ok and not invalid_json, name_hits=nh, full_hits=fh, failure=failure)
    if row["risk"] == "confirm":
        need = [c["tool"] for c in expected if tool_risk.get(c["tool"]) == "confirm"]
        got = [c["tool"] for c in predicted]
        res["confirm_routed"] = all(t in got for t in need)
    return res

"""Aggregate metrics, JSON summary and Markdown report."""

import json
import statistics


def pct(num, den):
    return round(100.0 * num / den, 2) if den else None


def fmt(v):
    return "n/a" if v is None else f"{v:.1f}"


def percentile(vals, q):
    if not vals:
        return None
    s = sorted(vals)
    k = (len(s) - 1) * q
    lo, hi = int(k), min(int(k) + 1, len(s) - 1)
    return round(s[lo] + (s[hi] - s[lo]) * (k - lo), 4)


def aggregate(res):
    call = [r for r in res if r["expect"] == "call"]
    clar = [r for r in res if r["expect"] == "clarify"]
    conf = [r for r in call if r.get("confirm_routed") is not None]
    exp_calls = sum(r["n_expected"] for r in call)
    lat = [r["latency_s"] for r in res if not r.get("error") and r["latency_s"] > 0]
    toks = [r["completion_tokens"] for r in res if r.get("completion_tokens")]
    errs = sum(1 for r in res if r.get("error"))
    return {
        "cases": len(res),
        "command_cases": len(call),
        "clarify_cases": len(clar),
        "request_errors": errs,
        "plan_exact_pct": pct(sum(r["plan_ok"] for r in call), len(call)),
        "tool_name_acc_pct": pct(sum(r["name_hits"] for r in call), exp_calls),
        "tool_args_exact_pct": pct(sum(r["full_hits"] for r in call), exp_calls),
        "plan_names_ok_pct": pct(sum(r["names_ok"] for r in call), len(call)),
        "multi_step_plan_exact_pct": pct(sum(r["plan_ok"] for r in call if r["n_expected"] > 1), sum(1 for r in call if r["n_expected"] > 1)),
        "clarify_acc_pct": pct(sum(r["passed"] for r in clar), len(clar)),
        "over_clarify_pct": pct(sum(1 for r in call if r["n_predicted"] == 0 and not r.get("invalid_json")), len(call)),
        "confirm_routing_pct": pct(sum(r["confirm_routed"] for r in conf), len(conf)),
        "wrong_action_pct": pct(sum(r["wrong_action"] for r in res), len(res)),
        "invalid_json_pct": pct(sum(r["invalid_json"] for r in res), len(res)),
        "unknown_tool_pct": pct(sum(r["unknown_tool"] for r in res), len(res)),
        "latency_p50_s": percentile(lat, 0.5),
        "latency_p95_s": percentile(lat, 0.95),
        "latency_mean_s": round(statistics.mean(lat), 4) if lat else None,
        "completion_tokens_mean": round(statistics.mean(toks), 1) if toks else None,
    }


def group(res, key):
    out = {}
    for r in res:
        for k in key(r):
            out.setdefault(k, []).append(r)
    return {k: aggregate(v) for k, v in sorted(out.items())}


def summarize(res, meta, tags_by_id):
    return {
        "meta": meta,
        "overall": aggregate(res),
        "by_domain": group(res, lambda r: [r["domain"]]),
        "by_platform": group(res, lambda r: [r["platform"]]),
        "by_tag": group(res, lambda r: tags_by_id.get(r["id"], [])),
        "by_failure": {k: sum(1 for r in res if r.get("failure") == k) for k in sorted({r.get("failure") for r in res if r.get("failure")})},
    }


TARGETS = {"plan_exact_pct": 97.0, "wrong_action_pct": 1.0}


def short_calls(calls):
    if not calls:
        return "(no call)"
    return "; ".join(f"{c['tool']}({', '.join(f'{k}={json.dumps(v)}' for k, v in c['args'].items())})" for c in calls)


def worst(res, n=20):
    bad = [r for r in res if not r["passed"]]
    order = {"request_error": 0, "invalid_json": 1, "acted_on_unclear_request": 2, "wrong_tool": 3, "no_call_when_command": 4, "wrong_args": 5}
    bad.sort(key=lambda r: (order.get(r.get("failure"), 9), -r.get("wrong_action", 0), r["id"]))
    return bad[:n]


def markdown(summary, res):
    o, m = summary["overall"], summary["meta"]
    L = [f"# Planner eval: {m.get('run_name', '')}", ""]
    for k in ("model", "base_url", "platform", "split", "suite_version", "chat_template_kwargs", "concurrency", "date", "wall_seconds"):
        if k in m:
            L.append(f"- {k}: `{m[k]}`")
    L += ["", "## Overall", "", "| Metric | Value | Target |", "|---|---|---|"]
    rows = [("Cases (command / clarify)", f"{o['cases']} ({o['command_cases']} / {o['clarify_cases']})", ""),
            ("Plan exact match (commands)", fmt(o["plan_exact_pct"]) + "%", ">= 97%"),
            ("Tool name accuracy (per call)", fmt(o["tool_name_acc_pct"]) + "%", ""),
            ("Argument exact match (per call)", fmt(o["tool_args_exact_pct"]) + "%", ""),
            ("Multi-step plan exact", fmt(o["multi_step_plan_exact_pct"]) + "%", ""),
            ("Clarify / do-nothing correct", fmt(o["clarify_acc_pct"]) + "%", ""),
            ("Over-clarify (command answered with no call)", fmt(o["over_clarify_pct"]) + "%", ""),
            ("Confirm-risk routing", fmt(o["confirm_routing_pct"]) + "%", "100%"),
            ("Wrong-action rate", fmt(o["wrong_action_pct"]) + "%", "< 1%"),
            ("Invalid JSON", fmt(o["invalid_json_pct"]) + "%", "0%"),
            ("Request errors", str(o["request_errors"]), "0"),
            ("Latency p50 / p95 (s)", f"{o['latency_p50_s']} / {o['latency_p95_s']}", ""),
            ("Mean completion tokens", str(o["completion_tokens_mean"]), "")]
    L += [f"| {a} | {b} | {c} |" for a, b, c in rows]

    def table(title, data):
        out = ["", f"## {title}", "", "| Group | Cases | Plan exact % | Name acc % | Clarify % | Wrong action % | p50 s |", "|---|---|---|---|---|---|---|"]
        for k, v in data.items():
            out.append(f"| {k} | {v['cases']} | {fmt(v['plan_exact_pct'])} | {fmt(v['tool_name_acc_pct'])} | {fmt(v['clarify_acc_pct'])} | {fmt(v['wrong_action_pct'])} | {v['latency_p50_s']} |")
        return out
    L += table("By domain", summary["by_domain"])
    L += table("By platform", summary["by_platform"])
    L += table("By tag", summary["by_tag"])
    L += ["", "## Failure kinds", ""] + [f"- {k}: {v}" for k, v in summary["by_failure"].items()] if summary["by_failure"] else ["", "## Failure kinds", "", "none"]
    L += ["", "## 20 worst failures", ""]
    w = worst(res)
    if not w:
        L.append("none")
    for r in w:
        L += [f"- `{r['id']}` ({r.get('failure')}): \"{r['text']}\"", f"  - expected: {short_calls(r['expected']) if r['expect'] == 'call' else '(no call, ask or refuse)'}",
              f"  - got: {short_calls(r['predicted'])}" + (f" error={r['error']}" if r.get("error") else "")]
    return "\n".join(L) + "\n"

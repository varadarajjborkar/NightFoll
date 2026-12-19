#!/usr/bin/env python3
"""Score the offline fast path on the command suite (dev split) and on extra cases.

  score_fastpath.py --bin PATH/TO/examples/fp_eval [--cases evals/understanding/cases.v1.jsonl]
                    [--out RESULTS.jsonl] [--json]

No model, executor or desktop is used. Rows the fast path defers are the
planner's job; this script reports how many it answers, how many of those
answers are exactly right, how often it acts on rows that expect a question,
and the decision latency measured inside the Rust process.
"""
import argparse, collections, json, math, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "evals" / "harness"))
from nf_eval.score import score_case  # noqa: E402
from nf_eval.spec import SUITE_PATH, load_spec  # noqa: E402


def wilson(k, n, z=1.96):
    if n == 0:
        return (0.0, 0.0)
    p = k / n
    d = 1 + z * z / n
    c = p + z * z / (2 * n)
    m = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n))
    return ((c - m) / d, (c + m) / d)


def pct(x):
    return f"{100 * x:.1f}%"


def load_rows(platform, cases):
    rows = [json.loads(x) for x in Path(SUITE_PATH).read_text().splitlines() if x.strip()]
    rows = [r for r in rows if r["split"] == "dev" and r["platform"] in ("any", platform)]
    for r in rows:
        v = r["provenance"].get("suite_version")
        r["set"] = {"1.2.0": "suite-1.2.0", "1.3.0": "suite-1.3.0", "1.4.0": "suite-1.4.0"}.get(v, "suite-old")
    if cases:
        for x in Path(cases).read_text().splitlines():
            if x.strip():
                r = json.loads(x)
                r["set"] = "targeted"
                rows.append(r)
    return rows


def run_bin(binary, rows, extra):
    inp = "".join(json.dumps({"id": r["id"], "text": r["text"], "context": r.get("context") or {}}) + "\n" for r in rows)
    p = subprocess.run([binary, *extra], input=inp, capture_output=True, text=True, check=True)
    return {d["id"]: d for d in map(json.loads, p.stdout.splitlines())}


def quantile(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(q * len(xs)))] if xs else 0.0


def summarise(rows, res, schemas, risk, label):
    n = len(rows)
    answered = [r for r in rows if res[r["id"]]["decision"] == "match"]
    call_rows = [r for r in rows if r["expect"] == "call"]
    clar = [r for r in rows if r["expect"] == "clarify"]
    exact, misses = 0, []
    for r in answered:
        d = res[r["id"]]
        pred = [{"tool": c["tool"], "args": c["args"]} for c in d["calls"]]
        sc = score_case(r, pred, schemas, risk)
        if sc["passed"]:
            exact += 1
        else:
            misses.append((r, d, sc.get("failure")))
    wrong_clar = [r for r in clar if res[r["id"]]["decision"] == "match"]
    abst = [r for r in rows if "abstain" in r.get("tags", [])]
    abst_answered = [r for r in abst if res[r["id"]]["decision"] == "match"]
    tiers = collections.defaultdict(lambda: [0, 0])
    for r in answered:
        d = res[r["id"]]
        ok = score_case(r, [{"tool": c["tool"], "args": c["args"]} for c in d["calls"]], schemas, risk)["passed"]
        for tier in {x["tier"] for x in d.get("resolutions", [])}:
            tiers[tier][0] += 1
            tiers[tier][1] += 0 if ok else 1
    answered_call = [r for r in answered if r["expect"] == "call"]
    exact_call = sum(1 for r in answered_call if score_case(r, [{"tool": c["tool"], "args": c["args"]} for c in res[r["id"]]["calls"]], schemas, risk)["passed"])
    us = [res[r["id"]]["us"] for r in rows]
    lo, hi = wilson(exact, len(answered))
    out = {
        "label": label, "rows": n, "call_rows": len(call_rows), "clarify_rows": len(clar),
        "answered": len(answered), "answered_share": len(answered) / n if n else 0,
        "exact": exact, "exact_share_of_answered": exact / len(answered) if answered else 0,
        "exact_ci95": [lo, hi],
        "answered_call_rows": len(answered_call), "exact_call_rows": exact_call,
        "wrong_on_clarify": len(wrong_clar), "wrong_on_clarify_share": len(wrong_clar) / len(clar) if clar else 0,
        "abstain_share": 1 - len(answered) / n if n else 0,
        "abstain_rows": len(abst), "abstain_rows_answered": len(abst_answered),
        "tiers": {k: {"rows": v[0], "wrong": v[1]} for k, v in sorted(tiers.items())},
        "web_search_rows": sum(1 for r in answered if res[r["id"]].get("web_search")),
        "wrong_answers": len(answered) - exact,
        "lat_us_p50": quantile(us, 0.5), "lat_us_p95": quantile(us, 0.95), "lat_us_p99": quantile(us, 0.99),
    }
    return out, misses, wrong_clar


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--cases")
    ap.add_argument("--platform", default="macos")
    ap.add_argument("--out")
    ap.add_argument("--show-misses", type=int, default=30)
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--bin-arg", action="append", default=[])
    a = ap.parse_args()
    spec = load_spec()
    schemas = {t["name"]: t["input_schema"] for t in spec["tools"]}
    risk = {t["name"]: t["risk"] for t in spec["tools"]}
    rows = load_rows(a.platform, a.cases)
    res = run_bin(a.bin, rows, a.bin_arg)
    groups = collections.OrderedDict()
    groups["suite dev, old rows (1.0.0 and 1.1.0)"] = [r for r in rows if r["set"] == "suite-old"]
    groups["suite dev, 1.2.0 additions"] = [r for r in rows if r["set"] == "suite-1.2.0"]
    groups["suite dev, 1.3.0 targeted additions"] = [r for r in rows if r["set"] == "suite-1.3.0"]
    groups["suite dev, 1.4.0 additions"] = [r for r in rows if r["set"] == "suite-1.4.0"]
    groups["suite dev, all (1.4.0)"] = [r for r in rows if r["set"] != "targeted"]
    if a.cases:
        groups["targeted cases"] = [r for r in rows if r["set"] == "targeted"]
    allsum, allmiss = {}, {}
    for label, rs in groups.items():
        if not rs:
            continue
        s, misses, wc = summarise(rs, res, schemas, risk, label)
        allsum[label], allmiss[label] = s, (misses, wc)
    if a.out:
        with open(a.out, "w") as fh:
            for r in rows:
                fh.write(json.dumps({"id": r["id"], "set": r["set"], "text": r["text"], "expect": r["expect"], "expected": r["calls"], **res[r["id"]]}, sort_keys=True) + "\n")
    if a.json:
        print(json.dumps(allsum, indent=1))
        return
    for label, s in allsum.items():
        print(f"\n== {label}: {s['rows']} rows ({s['call_rows']} call, {s['clarify_rows']} clarify)")
        print(f"answered {s['answered']} ({pct(s['answered_share'])}); exact {s['exact']} = {pct(s['exact_share_of_answered'])} of answered "
              f"(CI {pct(s['exact_ci95'][0])} to {pct(s['exact_ci95'][1])}); wrong answers {s['wrong_answers']}; "
              f"acted on clarify rows {s['wrong_on_clarify']}/{s['clarify_rows']}; abstain {pct(s['abstain_share'])}; "
              f"latency p50 {s['lat_us_p50']:.0f} us p95 {s['lat_us_p95']:.0f} us p99 {s['lat_us_p99']:.0f} us")
        if s["abstain_rows"]:
            print(f"rows that must abstain: {s['abstain_rows']}, answered anyway {s['abstain_rows_answered']}")
        if s["tiers"]:
            print("resolver tiers (answered rows using the tier, wrong among them): " + ", ".join(f"{k} {v['rows']}/{v['wrong']}" for k, v in s["tiers"].items()) + f"; web-search answers {s['web_search_rows']}")
    shown = 0
    for label in ("suite dev, all (1.4.0)", "targeted cases"):
        if label not in allmiss:
            continue
        misses, wc = allmiss[label]
        print(f"\n-- wrong answers in {label}")
        for r, d, f in misses[: a.show_misses]:
            print(f"  [{f}] {r['text']!r} -> {[(c['tool'], c['args']) for c in d['calls']]} expected {[(c['tool'], c['args']) for c in r['calls']] or 'clarify'}")
        print(f"-- clarify rows acted on in {label}")
        for r in wc:
            print(f"  {r['text']!r} -> {[(c['tool'], c['args']) for c in res[r['id']]['calls']]}")


if __name__ == "__main__":
    main()

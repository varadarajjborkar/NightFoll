#!/usr/bin/env python3
"""Build the cleaned GUIrilla test set and score base and v2 on it from existing per-row hits.

  build_clean.py --rows test500.jsonl --base base_test_res.json --v2 v2_test_res.json \
      --verdicts audit_clean_verdicts.json --out guirilla_test_clean.jsonl --summary clean_summary.json

Verdict codes: v valid, w wrong label, a ambiguous. Rows without a verdict were hit by both models and
are kept as `unaudited_hit`. Subsets: `clean` drops wrong labels, `strict` also drops ambiguous rows.
No model is run: hits come from the box evals.
"""
import argparse, json, math
from collections import Counter


def mcnemar(b, c):
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    p = sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n * 2
    return min(1.0, p)


def wilson(k, n, z=1.96):
    if n == 0:
        return (0.0, 0.0)
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return (c - h, c + h)


def main():
    ap = argparse.ArgumentParser()
    for k in ("rows", "base", "v2", "verdicts", "out", "summary"):
        ap.add_argument("--" + k, required=True)
    a = ap.parse_args()
    rows = [json.loads(l) for l in open(a.rows)]
    H = {r["id"]: r["hit"] for r in json.load(open(a.base))["per_row"]}
    V = {r["id"]: r["hit"] for r in json.load(open(a.v2))["per_row"]}
    ver = json.load(open(a.verdicts))
    name = {"v": "valid", "w": "wrong_label", "a": "ambiguous"}
    out = []
    for r in rows:
        v = ver.get(r["id"])
        audit = name[v["verdict"]] if v else "unaudited_hit"
        out.append({
            "id": r["id"], "image": r["image"], "width": r["width"], "height": r["height"],
            "instruction": r["instruction"], "bbox": r["bbox"], "role": r.get("role"), "text": r.get("text"),
            "app": r.get("app"), "audit": audit, "note": (v or {}).get("note", ""),
            "corrected_bbox": (v or {}).get("corrected_bbox"),
            "base_hit": H[r["id"]], "v2_hit": V[r["id"]],
        })
    with open(a.out, "w") as f:
        for r in out:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    summ = {"rows": len(out), "audit_counts": dict(Counter(r["audit"] for r in out))}
    miss = [r for r in out if not (r["base_hit"] and r["v2_hit"])]
    ctrl = [r for r in out if r["base_hit"] and r["v2_hit"] and r["audit"] != "unaudited_hit"]
    summ["misses_audited"] = {"n": len(miss), **Counter(r["audit"] for r in miss)}
    summ["control_audited"] = {"n": len(ctrl), **Counter(r["audit"] for r in ctrl)}
    summ["by_model_miss_audit"] = {
        m: dict(Counter(r["audit"] for r in out if not r[m + "_hit"])) for m in ("base", "v2")}
    subsets = {
        "original": lambda r: True,
        "clean (drop wrong labels)": lambda r: r["audit"] != "wrong_label",
        "strict (drop wrong and ambiguous)": lambda r: r["audit"] not in ("wrong_label", "ambiguous"),
        "audited valid only": lambda r: r["audit"] == "valid",
    }
    res = {}
    for k, f in subsets.items():
        s = [r for r in out if f(r)]
        n = len(s)
        e = {"n": n}
        for m in ("base", "v2"):
            hits = sum(r[m + "_hit"] for r in s)
            lo, hi = wilson(hits, n)
            e[m] = {"hits": hits, "acc": round(hits / n, 4), "ci95": [round(lo, 3), round(hi, 3)]}
        fixed = sum(1 for r in s if r["v2_hit"] and not r["base_hit"])
        broken = sum(1 for r in s if r["base_hit"] and not r["v2_hit"])
        e["v2_vs_base"] = {"fixed": fixed, "broken": broken, "diff_points": round(100 * (fixed - broken) / n, 2),
                           "mcnemar_p": round(mcnemar(fixed, broken), 5)}
        res[k] = e
    summ["scores"] = res
    # wrong-label rate in the control sample extrapolated to the unaudited both-hit rows
    unaud = sum(1 for r in out if r["audit"] == "unaudited_hit")
    cw = sum(1 for r in ctrl if r["audit"] == "wrong_label")
    summ["residual_noise_estimate"] = {"unaudited_hits": unaud, "control_wrong_rate": round(cw / max(len(ctrl), 1), 3),
                                       "expected_wrong_in_unaudited": round(unaud * cw / max(len(ctrl), 1), 1)}
    json.dump(summ, open(a.summary, "w"), indent=1)
    print(json.dumps(summ, indent=1))


main()

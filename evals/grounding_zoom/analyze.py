#!/usr/bin/env python3
"""Paired analysis of the zoom study: accuracy by arm and size bucket, McNemar, latency, trigger policies, near misses.

  analyze.py --rows test500.jsonl --passes passes_test.jsonl --name test --out result_test.json
"""
import argparse, json, math, statistics
from collections import defaultdict

BUCKETS = [("tiny", 0.0, 0.001), ("small", 0.001, 0.005), ("medium", 0.005, 0.02), ("large", 0.02, 9.0)]


def bucket(frac):
    for n, lo, hi in BUCKETS:
        if lo <= frac < hi:
            return n


def inbox(pt, b):
    return pt is not None and b[0] <= pt[0] <= b[2] and b[1] <= pt[1] <= b[3]


def dist_to_box(pt, b):
    dx = max(b[0] - pt[0], 0, pt[0] - b[2]); dy = max(b[1] - pt[1], 0, pt[1] - b[3])
    return math.hypot(dx, dy)


def mcnemar(a, b):
    """a, b: lists of 0/1. Returns (b_only, a_only, exact two-sided p) where b_only = rows b hits and a misses."""
    n10 = sum(1 for x, y in zip(a, b) if x and not y); n01 = sum(1 for x, y in zip(a, b) if y and not x)
    n = n10 + n01
    if n == 0:
        return n01, n10, 1.0
    k = min(n01, n10)
    p = sum(math.comb(n, i) for i in range(0, k + 1)) / 2 ** n * 2
    return n01, n10, min(1.0, p)


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, int(q * len(v)))] if v else None


def conf(p):
    """Confidence of one pass: mean probability of the digit tokens of the point."""
    lp = p.get("lp") or []
    ds = [math.exp(l) for t, l in lp if t.strip().isdigit()]
    return sum(ds) / len(ds) if ds else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", required=True); ap.add_argument("--passes", required=True)
    ap.add_argument("--name", default="set"); ap.add_argument("--out", required=True)
    a = ap.parse_args()
    rows = {}
    for l in open(a.rows):
        r = json.loads(l); rows[r["id"]] = r
    P = defaultdict(dict)
    for l in open(a.passes):
        p = json.loads(l); P[p["id"]][p["pass"]] = p
    ids = [i for i in rows if all(k in P[i] and P[i][k].get("pt") for k in ("p1", "z2", "z4", "c4"))]
    n_all = len(rows)
    info = {i: dict(frac=(rows[i]["bbox"][2] - rows[i]["bbox"][0]) * (rows[i]["bbox"][3] - rows[i]["bbox"][1]) / (rows[i]["width"] * rows[i]["height"]),
                    diag=math.hypot(rows[i]["width"], rows[i]["height"])) for i in ids}
    for i in ids:
        info[i]["bucket"] = bucket(info[i]["frac"])

    def pt(i, k): return P[i][k]["pt"]
    def hit(i, k): return int(inbox(pt(i, k), rows[i]["bbox"]))
    arms = {}
    arms["p1 (base)"] = (lambda i: pt(i, "p1"), lambda i: ["p1"])
    arms["z2 always"] = (lambda i: pt(i, "z2"), lambda i: ["p1", "z2"])
    arms["z4 always"] = (lambda i: pt(i, "z4"), lambda i: ["p1", "z4"])
    arms["cascade p1>z2>c4"] = (lambda i: pt(i, "c4"), lambda i: ["p1", "z2", "c4"])
    # disagreement gates: zoom result only if it moved the point by more than tau (fraction of image diagonal)
    for tau in (0.01, 0.03, 0.06):
        arms[f"z2 if moved>{tau}diag else p1"] = (lambda i, t=tau: pt(i, "z2") if math.dist(pt(i, "p1"), pt(i, "z2")) > t * info[i]["diag"] else pt(i, "p1"), lambda i: ["p1", "z2"])
    for tau in (0.03, 0.06):
        # zoom twice only if the first zoom disagreed; otherwise stop after z2 (2 calls vs 3)
        arms[f"z2, then c4 if moved>{tau}diag"] = (lambda i, t=tau: pt(i, "c4") if math.dist(pt(i, "p1"), pt(i, "z2")) > t * info[i]["diag"] else pt(i, "z2"),
                                                   lambda i, t=tau: ["p1", "z2", "c4"] if math.dist(pt(i, "p1"), pt(i, "z2")) > t * info[i]["diag"] else ["p1", "z2"])
    # confidence gate (needs only pass 1): zoom when pass-1 digit confidence is low
    cs = [conf(P[i]["p1"]) for i in ids if conf(P[i]["p1"]) is not None]
    for q in (0.25, 0.5):
        th = pct(cs, q)
        arms[f"z2 if p1 conf<q{int(q*100)}"] = (lambda i, th=th: pt(i, "z2") if (conf(P[i]["p1"]) or 0) < th else pt(i, "p1"), lambda i, th=th: ["p1", "z2"] if (conf(P[i]["p1"]) or 0) < th else ["p1"])
    # median of the three points (p1, z2, z4) per coordinate: a vote
    arms["median(p1,z2,z4)"] = (lambda i: [statistics.median(v) for v in zip(pt(i, "p1"), pt(i, "z2"), pt(i, "z4"))], lambda i: ["p1", "z2", "z4"])
    # nearest pair of three: take the mean of the two closest points
    def vote(i):
        c = [pt(i, "p1"), pt(i, "z2"), pt(i, "z4")]
        best = min(((math.dist(c[x], c[y]), x, y) for x in range(3) for y in range(x + 1, 3)))
        return [(c[best[1]][0] + c[best[2]][0]) / 2, (c[best[1]][1] + c[best[2]][1]) / 2]
    arms["closest-pair(p1,z2,z4)"] = (vote, lambda i: ["p1", "z2", "z4"])

    # accessibility snap with the label box as the only candidate element (an upper bound: no distractors, the
    # element list is perfect). Rule of Snap.swift / snap.rs: box at most 160x64, point within r px of it -> centre.
    def snapped(pt0, i, r):
        b = rows[i]["bbox"]
        if (b[2] - b[0]) <= 160 and (b[3] - b[1]) <= 64 and dist_to_box(pt0, b) <= r:
            return [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2]
        return pt0
    for r_px in (4, 8):
        arms[f"p1 + oracle snap {r_px}px"] = (lambda i, r=r_px: snapped(pt(i, "p1"), i, r), lambda i: ["p1"])
        arms[f"z2 + oracle snap {r_px}px"] = (lambda i, r=r_px: snapped(pt(i, "z2"), i, r), lambda i: ["p1", "z2"])
    res = {"name": a.name, "rows": len(ids), "rows_total": n_all, "arms": {}, "buckets": {b[0]: sum(1 for i in ids if info[i]["bucket"] == b[0]) for b in BUCKETS}}
    base_h = [int(inbox(arms["p1 (base)"][0](i), rows[i]["bbox"])) for i in ids]
    # per-call latency
    lat = {}
    for k in ("p1", "z2", "z4", "c4"):
        w = [P[i][k]["wall"] for i in ids]
        srv = [(P[i][k]["prompt_ms"] or 0) + (P[i][k]["predicted_ms"] or 0) for i in ids]
        lat[k] = dict(wall_p50=statistics.median(w), wall_p95=pct(w, .95), server_p50=statistics.median(srv) / 1000, server_p95=pct(srv, .95) / 1000)
    res["call_latency_s"] = lat
    for name, (fp, calls) in arms.items():
        h = [int(inbox(fp(i), rows[i]["bbox"])) for i in ids]
        b_only, a_only, p = mcnemar(base_h, h)
        per = {}
        for bn, _, _ in BUCKETS:
            sel = [j for j, i in enumerate(ids) if info[i]["bucket"] == bn]
            if sel:
                bb = [base_h[j] for j in sel]; hh = [h[j] for j in sel]
                x, y, pp = mcnemar(bb, hh)
                per[bn] = dict(n=len(sel), base=sum(bb) / len(sel), acc=sum(hh) / len(sel), fixed=x, broken=y, p=pp)
        # latency of the policy: sum of the passes the row would use
        tot, srvt, ncalls = [], [], []
        for i in ids:
            used = calls(i)
            ncalls.append(len(used))
            tot.append(sum(P[i][k]["wall"] for k in used))
            srvt.append(sum(((P[i][k]["prompt_ms"] or 0) + (P[i][k]["predicted_ms"] or 0)) / 1000 for k in used))
        dd = [y - x for x, y in zip(base_h, h)]
        md = statistics.mean(dd); se = statistics.stdev(dd) / math.sqrt(len(dd)) if len(dd) > 1 else 0.0
        res["arms"][name] = dict(acc=sum(h) / len(h), n=len(h), diff=md, diff_ci95=[md - 1.96 * se, md + 1.96 * se], fixed=b_only, broken=a_only, mcnemar_p=p, by_bucket=per,
                                 mean_calls=statistics.mean(ncalls),
                                 lat_wall_p50=statistics.median(tot), lat_wall_p95=pct(tot, .95),
                                 lat_server_p50=statistics.median(srvt), lat_server_p95=pct(srvt, .95))
    # near misses of p1 and of z2: distance from the point to the box, in pixels and as share of the diagonal
    for k in ("p1", "z2", "c4"):
        miss = [(dist_to_box(pt(i, k), rows[i]["bbox"]), info[i]["diag"]) for i in ids if not hit(i, k)]
        res[f"nearmiss_{k}"] = dict(misses=len(miss), **{f"within_{d}px": sum(1 for m, _ in miss if m <= d) for d in (5, 10, 20, 40, 80)},
                                    median_px=statistics.median([m for m, _ in miss]) if miss else None)
    # oracle: any of p1, z2, z4, c4 hits
    res["small_box_share"] = sum(1 for i in ids if (rows[i]["bbox"][2] - rows[i]["bbox"][0]) <= 160 and (rows[i]["bbox"][3] - rows[i]["bbox"][1]) <= 64) / len(ids)
    res["oracle_any"] = sum(1 for i in ids if any(hit(i, k) for k in ("p1", "z2", "z4", "c4"))) / len(ids)
    res["conf_hit_corr"] = dict(
        conf_hit=statistics.mean([conf(P[i]["p1"]) or 0 for i in ids if hit(i, "p1")]),
        conf_miss=statistics.mean([conf(P[i]["p1"]) or 0 for i in ids if not hit(i, "p1")]))
    json.dump(res, open(a.out, "w"), indent=1)
    print(f"{a.name}: rows {len(ids)}/{n_all}  buckets {res['buckets']}")
    for name, r in res["arms"].items():
        pb = " ".join(f"{b}:{v['base']:.2f}>{v['acc']:.2f}" for b, v in r["by_bucket"].items())
        print(f"{name:34s} acc {r['acc']:.3f} +{r['fixed']}/-{r['broken']} p={r['mcnemar_p']:.4f} d={r['diff']*100:+.1f} [{r['diff_ci95'][0]*100:+.1f},{r['diff_ci95'][1]*100:+.1f}] calls {r['mean_calls']:.2f} wall p50 {r['lat_wall_p50']:.1f}s p95 {r['lat_wall_p95']:.1f}s | {pb}")
    print("call latency", {k: {x: round(y, 2) for x, y in v.items()} for k, v in lat.items()})
    print("small box share (<=160x64)", round(res["small_box_share"], 3)); print("near miss p1", res["nearmiss_p1"]); print("oracle any", res["oracle_any"], res["conf_hit_corr"])


main()

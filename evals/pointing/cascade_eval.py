#!/usr/bin/env python3 -I
"""Offline replay of the pointer self-resolution cascade on the GUIrilla test rows.

The agent clicks a grounder point only when the first pass was confident and a second pass agrees
(`[pointer] min_conf`, `agree`), or an accessibility element under it fits the description. The
rest used to be a question. The cascade (`agent/crates/nf-screen/src/cascade.rs`, steps ax, text,
context, eliminate; the model vote is scored by `--votes`) tries to answer those from the
accessibility tree of the window first. GUIrilla rows carry that tree, so the cascade code of the
product runs here unchanged through `cargo run --example cascade_eval`.

  step 1, build the trees (needs pyarrow; the ml-train-cpu venv has it):
    ~/nightfoll-data/venvs/ml-train-cpu/bin/python -I evals/pointing/cascade_eval.py build \
        --parquet-dir ~/nightfoll-data/raw/guirilla_test/data --rows test500.jsonl --out trees.jsonl
  step 2, replay (standard library only):
    python3 -I evals/pointing/cascade_eval.py replay --rows test500.jsonl --passes live_test_clean.jsonl \
        --clean guirilla_test_clean.jsonl --trees trees.jsonl --bin agent/target/release/examples/cascade_eval

Two descriptions per row, because the label of an element and what the user says differ:
  task   the GUIrilla instruction ("Upload a video file"): a goal, rarely a label (the hard case)
  name   "click <the element's own accessibility name>": how a user names a thing on voice
         ("click on WhatsApp", "the Save button"); the case the cascade is built for.
A click is right when its point lies inside the target box. The baseline is the live rule: the first
pass is clicked when confidence >= min_conf and the second pass is within agree, or when an element
under the first point fits the description (then the click moves to that element). Reads files and
runs the binary; writes only what `--out` names.
"""
import argparse
import json
import math
import re
import subprocess
import sys


def build(a):
    import pyarrow.parquet as pq
    want = {}
    for l in open(a.rows, encoding="utf-8"):
        if l.strip():
            r = json.loads(l)
            want[r["id"]] = r
    seen = 0
    out = open(a.out, "w", encoding="utf-8")
    n = 0
    for f in sorted(__import__("pathlib").Path(a.parquet_dir).glob("test-*.parquet")):
        pf = pq.ParquetFile(f)
        cols = ["screen_id", "accessibility", "element_data"]
        for batch in pf.iter_batches(batch_size=16, columns=cols):
            for r in batch.to_pylist():
                seen += 1
                rid = f"guirilla_test:{r['screen_id']}:{seen}"
                row = want.get(rid)
                if row is None:
                    continue
                try:
                    acc = json.loads(r["accessibility"])
                    ed = json.loads(r["element_data"])
                    win_w = float(str(acc["size"]).split(";")[0])
                except (ValueError, KeyError, TypeError):
                    continue
                k = row["width"] / win_w if win_w else 1.0
                els = []

                def walk(node, depth):
                    # `position` and `size` are "x;y" and "w;h" relative to the window; `bbox` is
                    # often all zeros on inner nodes
                    try:
                        px, py = (float(v) for v in str(node["position"]).split(";"))
                        sw, sh = (float(v) for v in str(node["size"]).split(";"))
                    except (KeyError, ValueError):
                        px = py = sw = sh = 0.0
                    if not all(math.isfinite(v) for v in (px, py, sw, sh)):
                        px = py = sw = sh = 0.0
                    bb = [px, py, px + sw, py + sh]
                    role = str(node.get("role") or "").removeprefix("AX")
                    name = str(node.get("name") or "")
                    if name.startswith("empty-name"):
                        name = ""
                    label = name or str(node.get("description") or "")
                    if not label and isinstance(node.get("value"), str):
                        label = node["value"]
                    x0, y0, x1, y1 = (v * k for v in bb)
                    els.append([role, label, round(x0), round(y0), round(x1 - x0), round(y1 - y0),
                                bool(node.get("enabled", True)), depth])
                    for c in node.get("children") or []:
                        walk(c, depth + 1)

                walk(acc, 0)
                nm = str(ed.get("name") or "")
                out.write(json.dumps({"id": rid, "els": els, "name": "" if nm.startswith("empty-name") else nm}) + "\n")
                n += 1
    out.close()
    print(f"trees written: {n} of {len(want)} rows -> {a.out}")


def conf(p):
    ds = [math.exp(l) for t, l in (p.get("lp") or []) if t.strip().isdigit()]
    return sum(ds) / len(ds) if ds else None


def jl(path):
    return [json.loads(l) for l in open(path, encoding="utf-8") if l.strip()]


def inbox(pt, b):
    return pt is not None and b[0] <= pt[0] <= b[2] and b[1] <= pt[1] <= b[3]


def run_bin(binary, cases):
    p = subprocess.run([binary], input="\n".join(json.dumps(c) for c in cases) + "\n",
                       capture_output=True, text=True, check=True)
    return {o["id"]: o for o in map(json.loads, (l for l in p.stdout.split("\n") if l.strip()))}


def vote(points, tol, minimum):
    """`nf_screen::cascade::vote`: the largest group within `tol` of each other that holds `minimum`
    points and more than half of all of them; its centre."""
    best = None
    for p in points:
        g = [q for q in points if math.hypot(q[0] - p[0], q[1] - p[1]) <= tol]
        if len(g) >= minimum and len(g) * 2 > len(points) and (best is None or len(g) > best[1]):
            best = ((sum(q[0] for q in g) / len(g), sum(q[1] for q in g) / len(g)), len(g))
    return best


def attach_votes(cases, meta, out, rows, passes, votes, a):
    """Step 5 for the rows no earlier step resolved: the vote as `Agent::vote` takes it (a second
    pass exists only when the confidence floor was passed and the passes then disagreed), then
    `cascade::by_vote` (an element that fits must hold the voted point), run by the binary."""
    second = []
    for c in cases:
        i = c["id"]
        o = out[i]
        cf, d, p1 = meta[i]
        sure = cf is not None and cf >= a.min_conf and d is not None and d <= a.agree
        if sure or o["confirmed"] or o["step"] is not None or i not in votes:
            continue
        r, v, z2 = rows[i], votes[i], passes[i].get("z2")
        pts = [p1] + ([z2["pt"]] if z2 and z2.get("pt") else [])
        pts += [v[k] for k in ("v33", "v22") if k in v]
        if cf is not None and cf >= a.min_conf:
            pts += [v[k] for k in ("y50", "y33", "y22") if k in v]
            if "y50" in v:
                pts.append(z2["pt"])
        got = vote(pts, (a.vote_tol or a.agree) * math.hypot(r["width"], r["height"]), a.vote_min)
        if got:
            second.append(dict(c, vote_point=list(got[0])))
    if not second:
        return
    for i, o in run_bin(a.bin, second).items():
        if o["vote_ref"] is not None:
            out[i]["step"], out[i]["point"] = "vote", o["vote_point"]


def name_desc(name):
    return f"click on {name}"


def replay(a):
    rows = {r["id"]: r for r in jl(a.rows)}
    keep = {r["id"] for r in jl(a.clean) if r.get("audit") in ("valid", "unaudited_hit")} if a.clean else None
    passes = {}
    for p in jl(a.passes):
        passes.setdefault(p["id"], {})[p["pass"]] = p
    trees = {t["id"]: t for t in jl(a.trees)}
    ids = [i for i in rows if (keep is None or i in keep) and i in trees and "p1" in passes.get(i, {})
           and passes[i]["p1"].get("pt") is not None]
    rules = {"near": a.near, "exact_anywhere": a.exact_anywhere, "text_anywhere": a.text_anywhere}
    results = {}
    for variant in ("task", "name"):
        cases, meta = [], {}
        for i in ids:
            r, t = rows[i], trees[i]
            desc = r["instruction"] if variant == "task" else t["name"]
            if variant == "name" and (not desc.strip() or len(desc) > 60):
                continue
            p1, z2 = passes[i]["p1"], passes[i].get("z2")
            pts = [p1["pt"]] + ([z2["pt"]] if z2 and z2.get("pt") is not None else [])
            cases.append({"id": i, "desc": desc, "region": [0, 0, r["width"], r["height"]], "points": pts,
                          "ctx": [], "els": t["els"], "rules": rules})
            diag = math.hypot(r["width"], r["height"])
            d = (math.hypot(z2["pt"][0] - p1["pt"][0], z2["pt"][1] - p1["pt"][1]) / diag
                 if z2 and z2.get("pt") is not None else None)
            meta[i] = (conf(p1), d, p1["pt"])
        out = run_bin(a.bin, cases)
        results[variant] = (cases, meta, out)
    votes = {}
    if a.votes:
        for p in jl(a.votes):
            if p["pass"] != "done":
                votes.setdefault(p["id"], {})[p["pass"]] = p["pt"]
    for variant, (cases, meta, out) in results.items():
        attach_votes(cases, meta, out, rows, passes, votes, a)
        report(variant, cases, meta, out, rows, a, passes, votes)


def report(variant, cases, meta, out, rows, a, passes, votes):
    n = len(cases)
    stats = {"clicks": 0, "right": 0, "asked": 0, "base_clicks": 0, "base_right": 0,
             "conf_clicks": 0, "conf_right": 0}
    by_step = {}
    wrong_steps = {}
    right_ids = set()
    for c in cases:
        i = c["id"]
        r, o = rows[i], out[i]
        cf, d, p1 = meta[i]
        sure = cf is not None and cf >= a.min_conf and d is not None and d <= a.agree
        if sure:
            ok = inbox(p1, r["bbox"])
            stats["base_clicks"] += 1
            stats["base_right"] += ok
            stats["clicks"] += 1
            stats["right"] += ok
            continue
        if o["confirmed"]:
            # an element under the first point fits: the click moves to it (live behaviour)
            ok = inbox(p1, r["bbox"])
            stats["conf_clicks"] += 1
            stats["conf_right"] += ok
            stats["clicks"] += 1
            stats["right"] += ok
            continue
        step, point = o["step"], o["point"]
        if step is not None:
            ok = inbox(point, r["bbox"])
            s = by_step.setdefault(step, [0, 0])
            s[0] += 1
            s[1] += ok
            stats["clicks"] += 1
            stats["right"] += ok
            if not ok:
                wrong_steps[i] = step
            else:
                right_ids.add(i)
        else:
            stats["asked"] += 1
    resolved_ids = set(wrong_steps) | right_ids
    asked_before = n - stats["base_clicks"] - stats["conf_clicks"]
    resolved = sum(v[0] for v in by_step.values())
    print(f"\n### {variant}: {n} clean rows (min_conf {a.min_conf}, agree {a.agree}, near {a.near})")
    print("| rule | clicks | precision | false-click rate | ask rate |")
    print("|---|---|---|---|---|")
    bc, br = stats["base_clicks"], stats["base_right"]
    print(f"| confident and agreeing only | {bc} | {br / bc:.3f} | {(bc - br) / n:.3f} | {(n - bc) / n:.3f} |")
    cc = bc + stats["conf_clicks"]
    cr = br + stats["conf_right"]
    print(f"| plus an element under the point | {cc} | {cr / cc:.3f} | {(cc - cr) / n:.3f} | {(n - cc) / n:.3f} |")
    tc, tr = stats["clicks"], stats["right"]
    print(f"| plus the cascade (steps 1 to 4) | {tc} | {tr / tc:.3f} | {(tc - tr) / n:.3f} | {stats['asked'] / n:.3f} |")
    print(f"asked before the cascade: {asked_before} ({asked_before / n:.3f}); resolved by the cascade: {resolved}"
          f" ({resolved / max(asked_before, 1):.3f} of them)")
    for s, (k, ok) in sorted(by_step.items()):
        print(f"  step {s}: resolved {k}, right {ok}, precision {ok / k:.3f}, share of the asked {k / max(asked_before, 1):.3f}")
    # the question that remains: does it name the truth among its choices?
    named = tot = 0
    for c in cases:
        i = c["id"]
        r, o = rows[i], out[i]
        cf, d, p1 = meta[i]
        sure = cf is not None and cf >= a.min_conf and d is not None and d <= a.agree
        if sure or o["confirmed"] or o["step"] is not None or c["id"] in resolved_ids:
            continue
        tot += 1
        if any(inbox(p, r["bbox"]) for p in o["choices"]):
            named += 1
    if tot:
        print(f"remaining questions: {tot}; the right answer is among the named choices in {named} ({named / tot:.3f})")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build")
    b.add_argument("--parquet-dir", required=True)
    b.add_argument("--rows", required=True)
    b.add_argument("--out", required=True)
    r = sub.add_parser("replay")
    r.add_argument("--rows", required=True)
    r.add_argument("--passes", required=True)
    r.add_argument("--clean")
    r.add_argument("--trees", required=True)
    r.add_argument("--bin", required=True)
    r.add_argument("--min-conf", dest="min_conf", type=float, default=0.62)
    r.add_argument("--agree", type=float, default=0.05)
    r.add_argument("--near", type=float, default=0.12)
    r.add_argument("--votes", help="extra passes from vote_calibrate.py (step 5)")
    r.add_argument("--vote-min", dest="vote_min", type=int, default=3)
    r.add_argument("--vote-tol", dest="vote_tol", type=float, default=0.0, help="vote tolerance (default: agree)")
    r.add_argument("--exact-anywhere", dest="exact_anywhere", action="store_true")
    r.add_argument("--text-anywhere", dest="text_anywhere", action="store_true")
    a = ap.parse_args()
    build(a) if a.cmd == "build" else replay(a)


if __name__ == "__main__":
    sys.exit(main())

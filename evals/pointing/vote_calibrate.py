#!/usr/bin/env python3 -I
"""Extra grounder passes for the cascade's vote (step 5), over the rows the live rule asks about.

`live_calibrate.py` already holds p1 (the whole image) and z2 (a crop of 0.5 of each side around
p1). The vote adds crops of 0.33 and 0.22 around p1 (`v33`, `v22`) and, when z2 lands away from p1,
crops of 0.5, 0.33 and 0.22 around z2 (`y50`, `y33`, `y22`). `cascade_eval.py replay --votes` then
scores the vote exactly as `Agent::vote` takes it. Same safety as `live_calibrate.py`: evaluation
traffic to the laptop host only, stops when a `nightfoll-agent listen` runs, resumable.

  python3 -I evals/pointing/vote_calibrate.py --rows R.jsonl --images DIR --passes live.jsonl \\
      --out votes.jsonl [--clean C.jsonl] [--min-conf 0.62] [--agree 0.05]
"""
import argparse
import importlib.util
import json
import math
import os
import sys

from PIL import Image

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("live_calibrate", os.path.join(here, "live_calibrate.py"))
lc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lc)


def conf(p):
    ds = [math.exp(l) for t, l in (p.get("lp") or []) if t.strip().isdigit()]
    return sum(ds) / len(ds) if ds else None


def crop_ask(url, img, centre, fraction, instruction):
    w, h = img.size
    cw = max(min(round(w * fraction), w), min(256, w))
    ch = max(min(round(h * fraction), h), min(256, h))
    x0 = int(min(max(round(centre[0] - cw / 2), 0), w - cw))
    y0 = int(min(max(round(centre[1] - ch / 2), 0), h - ch))
    s = math.sqrt(lc.MAX_PIXELS / (cw * ch))
    zw, zh = lc.snap32(cw * s, ch * s)
    crop = img.crop((x0, y0, x0 + cw, y0 + ch)).resize((zw, zh), Image.LANCZOS)
    xy, lp, wall = lc.ask(url, crop, instruction)
    if xy is None:
        return None
    return {"pt": [x0 + xy[0] / 1000 * cw, y0 + xy[1] / 1000 * ch], "lp": lp, "wall": wall}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", required=True)
    ap.add_argument("--images", required=True)
    ap.add_argument("--passes", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--clean")
    ap.add_argument("--min-conf", type=float, default=0.62)
    ap.add_argument("--agree", type=float, default=0.05)
    ap.add_argument("--url", default="http://192.168.1.20:8081")
    a = ap.parse_args()
    rows = {r["id"]: r for r in (json.loads(l) for l in open(a.rows, encoding="utf-8") if l.strip())}
    if a.clean:
        ok = {r["id"] for r in map(json.loads, open(a.clean, encoding="utf-8"))
              if r.get("audit") in ("valid", "unaudited_hit")}
        rows = {i: r for i, r in rows.items() if i in ok}
    passes = {}
    for l in open(a.passes, encoding="utf-8"):
        if l.strip():
            p = json.loads(l)
            passes.setdefault(p["id"], {})[p["pass"]] = p
    todo = []
    for i, r in rows.items():
        p1, z2 = passes.get(i, {}).get("p1"), passes.get(i, {}).get("z2")
        if not p1 or p1.get("pt") is None:
            continue
        diag = math.hypot(r["width"], r["height"])
        d = (math.hypot(z2["pt"][0] - p1["pt"][0], z2["pt"][1] - p1["pt"][1]) / diag
             if z2 and z2.get("pt") is not None else None)
        c = conf(p1)
        if not (c is not None and c >= a.min_conf and d is not None and d <= a.agree):
            todo.append((i, r, p1, z2, d))
    done = set()
    if os.path.exists(a.out):
        done = {json.loads(l)["id"] for l in open(a.out, encoding="utf-8") if l.strip()}
    print(f"rows the rule asks about: {len(todo)}; done {len(done)}", file=sys.stderr)
    with open(a.out, "a", encoding="utf-8") as out:
        for n, (i, r, p1, z2, d) in enumerate(todo):
            if i in done:
                continue
            if n % 5 == 0 and lc.demo_running():
                print("a demo is running: stopping", file=sys.stderr)
                return 2
            img = Image.open(os.path.join(a.images, r["image"]))
            jobs = [("v33", p1["pt"], 0.33), ("v22", p1["pt"], 0.22)]
            if z2 and z2.get("pt") is not None and d is not None and d > a.agree:
                jobs += [("y50", z2["pt"], 0.5), ("y33", z2["pt"], 0.33), ("y22", z2["pt"], 0.22)]
            for name, c, f in jobs:
                res = crop_ask(a.url, img, c, f, r["instruction"])
                if res:
                    out.write(json.dumps({"id": i, "pass": name, **res}) + "\n")
            out.write(json.dumps({"id": i, "pass": "done"}) + "\n")
            out.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())

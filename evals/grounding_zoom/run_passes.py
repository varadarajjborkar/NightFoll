#!/usr/bin/env python3
"""Run the grounder passes for the paired zoom study and cache every response (resumable).

Passes (all temperature 0, same prompt as the training evals):
  p1  full screenshot
  z2  crop of 1/2 of each side around the p1 point
  z4  crop of 1/4 of each side around the p1 point
  c4  crop of 1/4 around the z2 point (cascade: p1 -> z2 -> c4)
Phases run over all rows pass by pass, so a partial run is already usable.

  run_passes.py --rows test500.jsonl --images test/ --out passes_test.jsonl [--url http://192.168.1.20:8081]
"""
import argparse, json, sys, time
from pathlib import Path
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
import zoomlib as z

PASSES = ["p1", "z2", "z4", "c4"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", required=True); ap.add_argument("--images", required=True); ap.add_argument("--out", required=True)
    ap.add_argument("--url", default="http://192.168.1.20:8081"); ap.add_argument("--model", default="holo")
    ap.add_argument("--passes", nargs="+", default=PASSES); ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    assert a.url.startswith(("http://127.0.0.1:", "http://192.168.1.20:")), "only the local hosts may be called"
    rows = [json.loads(l) for l in open(a.rows)]
    if a.limit:
        rows = rows[: a.limit]
    done = {}
    out = Path(a.out)
    if out.exists():
        for l in open(out):
            r = json.loads(l); done[(r["id"], r["pass"])] = r
    f = open(out, "a")
    cache = {}
    for ps in a.passes:
        t0 = time.time(); n = 0
        for r in rows:
            k = (r["id"], ps)
            if k in done:
                continue
            need = {"p1": None, "z2": "p1", "z4": "p1", "c4": "z2"}[ps]
            src = done.get((r["id"], need)) if need else None
            if need and (src is None or src.get("pt") is None):
                continue
            p = Path(a.images) / r["image"]
            if p not in cache:
                cache.clear(); cache[p] = Image.open(p).convert("RGB")
            img = cache[p]
            for attempt in range(3):
                try:
                    if ps == "p1":
                        res = z.ground_full(a.url, a.model, img, r["instruction"])
                    else:
                        res = z.ground_crop(a.url, a.model, img, r["instruction"], *src["pt"], 0.5 if ps == "z2" else 0.25)
                    break
                except Exception as e:  # network blip or server restart: wait and retry
                    print("retry", r["id"], ps, repr(e)[:120], flush=True); time.sleep(5 * (attempt + 1))
            else:
                continue
            res.update(id=r["id"], **{"pass": ps})
            done[k] = res; f.write(json.dumps(res) + "\n"); f.flush(); n += 1
            if n % 25 == 0:
                print(ps, n, f"{(time.time() - t0) / n:.2f}s/row", flush=True)
        print("phase", ps, "done", n, flush=True)


main()

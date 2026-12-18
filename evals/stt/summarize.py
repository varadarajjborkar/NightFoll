#!/usr/bin/env python3
"""Build the results table from ~/nightfoll-data/voice/results/*.json.

Indian-English WER is shown on the common first N clips (default 60) so engines that were
only run on a subset are comparable; the full-150 figure is shown when available.
"""
import glob
import json
import os
import sys

from common import DATA, load_set, score

N = int(sys.argv[1]) if len(sys.argv) > 1 else 60
ind = load_set("indian")[:N]
res = {}
for p in sorted(glob.glob(os.path.join(DATA, "results", "*.json"))):
    d = json.load(open(p))
    s = d["summary"]
    res.setdefault(s["engine"], {})[s["set"]] = d
print(f"| Engine | Cmd WER | Cmd entity acc | Indian WER (first {N}) | Indian WER (all 150) | Cmd latency p50 / p95 ms | cpu RTF | Peak RAM MB |")
print("|---|---|---|---|---|---|---|---|")
for e, v in res.items():
    c, i = v.get("commands"), v.get("indian")
    cs = c["summary"] if c else {}
    w60 = w150 = "-"
    if i:
        hy = {h["id"]: h["hyp"] for h in i["hyps"]}
        sub = [r for r in ind if r["id"] in hy]
        if len(sub) == len(ind):
            w60 = f"{100 * score(sub, [hy[r['id']] for r in sub])['wer']:.1f}%"
        if i["summary"]["n"] == 150:
            w150 = f"{100 * i['summary']['wer']:.1f}%"
    print(f"| {e} | {100 * cs['wer']:.1f}% | {100 * cs.get('entity_acc', 0):.1f}% | {w60} | {w150} | "
          f"{cs.get('lat_p50_ms', '-')} / {cs.get('lat_p95_ms', '-')} | {cs.get('cpu_rtf', '-')} | {cs.get('peak_rss_mb', '-')} |" if c else f"| {e} | - |")

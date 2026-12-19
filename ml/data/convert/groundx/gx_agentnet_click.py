#!/usr/bin/env python3
"""AgentNet (MIT, real macOS and Windows desktop recordings) click steps -> point-grounding rows.

Input : the packed shard files agentnet.jsonl of the kernels nfdata-agentnet0..3 (attached as kernel sources). Images stay there:
        a row's `image` is relative to the shard folder named in `image_job` (agentnet0..3), nothing is copied.
A step becomes a row when it holds exactly one left single click (`ui_click`, count 1) and the step has a low-level description
(`action_desc`, for example "Click on the star icon next to the repository name"). The label is the human click point (x1000, y1000
of the packed step, which stays scale free), stored as a 12 px box like the other point rows (size_bucket "point").
At most --per-traj steps per trajectory, platforms capped separately (macOS first: --cap macos=15000,windows=3000). The descriptions were
written by a closed LLM at the dataset authors (flagged in the card); the click is a human action, but AgentNet clicks are noisy when the
screen changed between recording and click, which the hand check measures.
Filters: gx_common text filter, descriptions without a click verb or mentioning coordinates, repeated description on one screenshot,
screens within 1 bit of one already used, eval-leak phash guard (extended hash file).
"""
from __future__ import annotations

import argparse
import json
import random
import re
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gx_common import LeakGuard, Sink, bad_text, phash_hex, split_of  # noqa: E402

CLICKY = re.compile(r"^\W*(left[- ]click|click|select|choose|press|tap|open|expand|collapse|check|uncheck|toggle|activate|navigate|go to|enter)\b", re.I)
COORDS = re.compile(r"\(\s*\d+(\.\d+)?\s*,\s*\d+(\.\d+)?\s*\)|x\s*=\s*\d|coordinate", re.I)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--shards", nargs="+", required=True)
    ap.add_argument("--job", default="gxagentnet")
    ap.add_argument("--per-traj", type=int, default=3)
    ap.add_argument("--cap", default="macos=15000,windows=3000")
    ap.add_argument("--limit", type=int, default=0)
    a = ap.parse_args()
    cap = {k: int(v) for k, v in (x.split("=") for x in a.cap.split(","))}
    guard = LeakGuard(a.root)
    from PIL import Image
    sinks: dict[str, Sink] = {}
    made: Counter = Counter()
    drop: Counter = Counter()
    seen: list[int] = []
    for sp in sorted(a.shards):
        shard = Path(sp).parent
        job = shard.name
        sink = sinks[job] = Sink(a.out, job, f"gx_{job}_click", "MIT", guard)
        for line in open(sp):
            r = json.loads(line)
            plat = r.get("platform")
            if plat not in cap or made[plat] >= cap[plat]:
                continue
            rng = random.Random(r["id"])
            cands = []
            for s in r["steps"]:
                acts = s.get("actions") or []
                if len(acts) != 1 or acts[0]["name"] != "ui_click":
                    continue
                ar = acts[0]["arguments"]
                if ar.get("button", "left") != "left" or int(ar.get("count", 1)) != 1:
                    continue
                txt = (s.get("action_desc") or "").strip()
                why = bad_text(txt)
                if why or not CLICKY.match(txt) or COORDS.search(txt):
                    drop[why or "not_click_text"] += 1
                    continue
                if "x1000" not in ar or not (0 <= ar["x1000"] <= 1000 and 0 <= ar["y1000"] <= 1000):
                    drop["no_point"] += 1
                    continue
                cands.append((s, ar, txt))
            rng.shuffle(cands)
            kept = 0
            texts: set[str] = set()
            for s, ar, txt in cands:
                if kept >= a.per_traj or made[plat] >= cap[plat]:
                    break
                if a.limit and sum(made.values()) >= a.limit:
                    break
                p = shard / s["screenshot"]
                try:
                    im = Image.open(p)
                    im.draft("RGB", (256, 256))
                    ph = phash_hex(im.convert("RGB"))
                except Exception:  # noqa: BLE001
                    drop["image_unreadable"] += 1
                    continue
                key = txt.lower()
                if key in texts:
                    drop["same_text_on_trajectory"] += 1
                    continue
                leak = guard.leaks(ph)
                if leak:
                    sink.drop["leak_" + leak] += 1
                    continue
                v = int(ph, 16)
                if any(bin(o ^ v).count("1") <= 1 for o in seen[-3000:]):
                    drop["near_duplicate"] += 1
                    continue
                seen.append(v)
                texts.add(key)
                w, h = s["width"], s["height"]
                x, y = ar["x1000"] / 1000 * w, ar["y1000"] / 1000 * h
                c = {"instruction": txt, "box": [x - 6, y - 6, x + 6, y + 6], "inst_type": "step_desc", "crowd": 0, "text": "", "role": "", "point": True}
                if sink.add(rid=f"gx_{job}:{r['id'].split(':', 1)[1][:30]}:{s['index']}", rel=s["screenshot"], w=w, h=h, scale=1.0, c=c, platform=plat,
                            app=r.get("app") or "", phash=ph, split=split_of("gxan:" + r["id"])):
                    made[plat] += 1
                    kept += 1
        print(f"{job}: made {dict(made)}", flush=True)
        if a.limit and sum(made.values()) >= a.limit:
            break
    cards = {j: s.close({"note": "descriptions written by a closed LLM at the dataset authors; click points are human"}) for j, s in sinks.items()}
    (a.out / "gx_agentnet_click.card.json").write_text(json.dumps({"made": dict(made), "dropped": dict(drop), "shards": {j: c["rows"] for j, c in cards.items()}}, indent=1))
    print(json.dumps({"made": dict(made), "dropped": dict(drop)}))


if __name__ == "__main__":
    main()

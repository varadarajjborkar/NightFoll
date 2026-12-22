#!/usr/bin/env python3 -I
"""Pointing on saved real screens: ask the served grounder, apply the agent's click rule, report
right clicks, wrong clicks and questions.

The screens and labels are private and live outside git (default ~/nightfoll-data/realscreen).
One case per line of cases.jsonl:

  {"id": "...", "screen": "screens/x.jpg",       image of the whole display
   "target": "the yellow one",                   what the agent sends today
   "truth": [[x0, y0, x1, y1], ...] | null,      screen points; null = nothing may be clicked
   "app": "...", "window": "...", "noun": "...", front app, window title, thing being chosen
   "win": [x0, y0, x1, y1],                      front window, screen points
   "tree": [{"label": "...", "box": [...]}],     matching elements (hints of arm H4)
   "tree_source": "saved" | "rebuilt",
   "prev": "screens/y.jpg"}                      optional earlier frame

The first pass and the second pass mirror nf-grounder (`ground`, `verify_encoded`) and the rule
mirrors `locate_inner` without the accessibility confirmation, so limits can be swept offline
(`--report` re-grades a result file without any model call).

  python3 -I evals/realscreen/run.py --out out.jsonl --arms H0,H3
  python3 -I evals/realscreen/run.py --out out.jsonl --report
"""
import argparse
import base64
import io
import json
import math
import os
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.request

from PIL import Image

MAX_PIXELS = 1_003_520
POINTS = (1440, 900)
PROMPT = (
    "Localize an element on the GUI image according to the provided target and output a click "
    "position.\n * You must output a valid JSON following the format: {'properties': {'x': "
    "{'description': 'X coordinate as integer in [0, 1000]', 'maximum': 1000, 'minimum': 0, "
    "'title': 'X', 'type': 'integer'}, 'y': {'description': 'Y coordinate as integer in [0, 1000]', "
    "'maximum': 1000, 'minimum': 0, 'title': 'Y', 'type': 'integer'}}, 'required': ['x', 'y'], "
    "'title': 'VisualLocalizerOutput', 'type': 'object'}\n Your target is:\n"
)


def demo_running():
    out = subprocess.run(["ps", "-axo", "comm="], capture_output=True, text=True).stdout
    return any(line.strip().endswith("nightfoll/agent/target/release/nightfoll-agent") for line in out.splitlines())


def snap32(w, h):
    return max(int(w) // 32 * 32, 32), max(int(h) // 32 * 32, 32)


def scaled(w, h, pixels, up):
    k = math.sqrt(pixels / (w * h))
    return snap32(w * (k if up else min(k, 1.0)), h * (k if up else min(k, 1.0)))


def wait_healthy(url, limit=180):
    end = time.time() + limit
    while time.time() < end:
        try:
            urllib.request.urlopen(url + "/health", timeout=5).read()
            return
        except OSError:
            time.sleep(5)


def ask(url, images, instruction):
    content = []
    for img in images:
        buf = io.BytesIO()
        img.convert("RGB").save(buf, "JPEG", quality=95)
        data = base64.b64encode(buf.getvalue()).decode()
        content.append({"type": "image_url", "image_url": {"url": "data:image/jpeg;base64," + data}})
    content.append({"type": "text", "text": PROMPT + instruction})
    body = {"model": "holo", "messages": [{"role": "user", "content": content}], "temperature": 0,
            "max_tokens": 48, "stream": False, "logprobs": True, "chat_template_kwargs": {"enable_thinking": False}}
    req = urllib.request.Request(url + "/v1/chat/completions", json.dumps(body).encode(),
                                 {"Content-Type": "application/json"})
    start = time.time()
    for attempt in range(4):
        try:
            reply = json.load(urllib.request.urlopen(req, timeout=90))
            break
        except urllib.error.HTTPError:
            raise
        except (urllib.error.URLError, ConnectionError, TimeoutError):
            # the laptop dropped off the network: wait for it and ask the same case again
            if attempt == 3:
                raise
            wait_healthy(url)
            start = time.time()
    wall = time.time() - start
    choice = reply["choices"][0]
    try:
        pt = json.loads(choice["message"]["content"])
        xy = (min(max(float(pt["x"]), 0), 1000), min(max(float(pt["y"]), 0), 1000))
    except (ValueError, KeyError, TypeError):
        return None, None, wall, 0
    logs = (choice.get("logprobs") or {}).get("content") or []
    digits = [math.exp(t["logprob"]) for t in logs if t["token"].strip().isdigit()]
    conf = sum(digits) / len(digits) if digits else None
    return xy, conf, wall, reply.get("usage", {}).get("prompt_tokens", 0)


def context_text(case, wording):
    """The target text with the conversation and the window added. Generic: app, window title and
    the noun of the thing being chosen; nothing per site."""
    target, app, window, noun = case["target"], case["app"], case["window"], case["noun"]
    if wording == "w1":
        return f"{target} (in the {window} window of {app})"
    if wording == "w2":
        return f"{target}. This is in {app}, window \"{window}\". The user is choosing a {noun} shown in that window."
    if wording == "w3":
        return f"In the {app} window \"{window}\", the {noun} the user means by: {target}"
    if wording == "w4":
        # w3 with no noun from the labels: what the agent has when the request names no kind
        return f"In the {app} window \"{window}\", the thing the user means by: {target}"
    raise ValueError(wording)


def hints(case, region):
    out = []
    for e in case.get("tree", [])[:12]:
        x = ((e["box"][0] + e["box"][2]) / 2 - region[0]) / (region[2] - region[0]) * 1000
        y = ((e["box"][1] + e["box"][3]) / 2 - region[1]) / (region[3] - region[1]) * 1000
        if 0 <= x <= 1000 and 0 <= y <= 1000:
            out.append(f"\"{e['label']}\" at ({x:.0f}, {y:.0f})")
    return (" Elements on screen: " + "; ".join(out) + ".") if out else ""


def run_case(url, root, case, arm, fraction=0.5):
    img = Image.open(os.path.join(root, case["screen"])).convert("RGB")
    if img.size != POINTS and img.size[0] < POINTS[0]:
        img = img.resize(POINTS, Image.LANCZOS)
    px = img.size[0] / POINTS[0]
    region = [0, 0, POINTS[0], POINTS[1]]
    base, _, extra = arm.partition("-")
    wording = next((p for p in extra.split("+") if p.startswith("w")), "w1")
    if "win" in extra.split("+") or base == "H2":
        region = case["win"]
        img = img.crop(tuple(round(v * px) for v in region))
    text = case["target"]
    if base in ("H3", "H4", "H5"):
        text = context_text(case, wording)
    if base == "H4":
        text += hints(case, region)
    w, h = img.size
    first = img.resize(scaled(w, h, MAX_PIXELS, base == "H2" or region != [0, 0, *POINTS]), Image.LANCZOS)
    frames = [first]
    if base == "H5":
        prev = Image.open(os.path.join(root, case.get("prev") or case["screen"])).convert("RGB")
        frames = [prev.resize(first.size, Image.LANCZOS), first]
        text = "The first image is the screen before the last action; answer on the second image. " + text
    xy, conf, wall, tokens = ask(url, frames, text)

    def to_points(x, y, box):
        return [region[0] + (box[0] + x / 1000 * (box[2] - box[0])) / px,
                region[1] + (box[1] + y / 1000 * (box[3] - box[1])) / px]

    out = {"id": case["id"], "arm": arm, "conf": conf, "ms": round(wall * 1000), "tokens": tokens,
           "first": None, "second": None, "distance": None, "verify_ms": 0}
    if xy is None:
        return out
    out["first"] = [round(v) for v in to_points(*xy, (0, 0, w, h))]
    # second pass: a crop of `fraction` of each side around the first point, filled to the budget
    cx, cy = xy[0] / 1000 * w, xy[1] / 1000 * h

    def side(full, centre):
        length = min(max(round(full * fraction), 256), full)
        start = round(min(max(centre - length / 2, 0), full - length))
        return start, start + length

    x0, x1 = side(w, cx)
    y0, y1 = side(h, cy)
    crop = img.crop((x0, y0, x1, y1)).resize(scaled(x1 - x0, y1 - y0, MAX_PIXELS, True), Image.LANCZOS)
    xy2, _, wall2, _ = ask(url, [crop], text)
    out["verify_ms"] = round(wall2 * 1000)
    if xy2 is None:
        return out
    second = to_points(*xy2, (x0, y0, x1, y1))
    out["second"] = [round(v) for v in second]
    diag = math.hypot(w, h) / px
    out["distance"] = math.hypot(second[0] - out["first"][0], second[1] - out["first"][1]) / diag
    return out


def inside(point, boxes, slack=4):
    return any(b[0] - slack <= point[0] <= b[2] + slack and b[1] - slack <= point[1] <= b[3] + slack for b in boxes)


def decide(row, min_conf=0.62, skip_verify=0.70, agree=0.05, verify_below=False):
    """'click' or 'ask', as `locate_inner` without the accessibility check."""
    conf, dist = row["conf"], row["distance"]
    if row["first"] is None:
        return "ask"
    low = conf is not None and conf < min_conf
    if low and not verify_below:
        return "ask"
    if not low and conf is not None and conf >= skip_verify:
        return "click"
    return "click" if dist is not None and dist <= agree else "ask"


def grade(row, truth, **rule):
    if decide(row, **rule) == "ask":
        return "asked"
    return "right" if truth and inside(row["first"], truth) else "wrong"


def agree(rows, cases, a_arm, b_arm, near=40.0):
    """The frozen agreement rule: click where the two first points are within `near` points of each
    other, ask otherwise. A close, delete, send or buy (`risky`) also needs a tree element under the
    point that shares a word with the request."""
    by = {(r["id"], r["arm"]): r["first"] for r in rows}
    got = {}
    for c in cases:
        a, b = by.get((c["id"], a_arm)), by.get((c["id"], b_arm))
        if (c["id"], a_arm) not in by or (c["id"], b_arm) not in by:
            continue
        click = bool(a and b and math.hypot(a[0] - b[0], a[1] - b[1]) <= near)
        if click and c.get("risky"):
            said = set(c["target"].lower().split()) - {"the", "a", "of", "on", "at", "in", "this"}
            click = any(inside(a, [e["box"]]) and said & set(e["label"].lower().split()) for e in c.get("tree", []))
        got[c["id"]] = "asked" if not click else "right" if c["truth"] and inside(a, c["truth"]) else "wrong"
    return got


def compare_rules(rows, cases, today_arm, pairs):
    """Today's rule (the confidence limits) against the agreement rule, on the cases all of them ran."""
    truth = {c["id"]: c["truth"] for c in cases}
    rules = {f"today ({today_arm})": {r["id"]: grade(r, truth[r["id"]]) for r in rows if r["arm"] == today_arm and r["id"] in truth}}
    for a, b in pairs:
        rules[f"agree {a} + {b}"] = agree(rows, cases, a, b)
    ids = set.intersection(*(set(v) for v in rules.values()))
    absent = {i for i in ids if not truth[i]}
    print(f"{len(ids)} cases, {len(absent)} with the thing not on the screen")
    print(f"{'rule':34} {'right':>5} {'wrong':>5} {'asked':>5}   present r/w/a    absent w/a")
    for name, got in rules.items():
        n = lambda v, s: sum(got[i] == v for i in s)
        print(f"{name:34} {n('right', ids):5} {n('wrong', ids):5} {n('asked', ids):5}   "
              f"{n('right', ids - absent)}/{n('wrong', ids - absent)}/{n('asked', ids - absent):<8} "
              f"{n('wrong', absent)}/{n('asked', absent)}")


def report(rows, cases):
    truth = {c["id"]: c["truth"] for c in cases}
    arms = sorted({r["arm"] for r in rows})
    print(f"{'arm':14} {'n':>3} {'right':>5} {'wrong':>5} {'asked':>5} {'point ok':>9} {'conf ok':>7} {'conf bad':>8} {'ms':>6} {'tokens':>6}")
    for arm in arms:
        mine = [r for r in rows if r["arm"] == arm and r["id"] in truth]
        got = [grade(r, truth[r["id"]]) for r in mine]
        real = [r for r in mine if truth[r["id"]] and r["first"]]
        ok = [r for r in real if inside(r["first"], truth[r["id"]])]
        bad = [r for r in real if r not in ok]
        med = lambda v: f"{statistics.median(v):.2f}" if v else "-"
        print(f"{arm:14} {len(mine):3} {got.count('right'):5} {got.count('wrong'):5} {got.count('asked'):5} "
              f"{len(ok):4}/{len(real):<4} {med([r['conf'] for r in ok if r['conf']]):>7} {med([r['conf'] for r in bad if r['conf']]):>8} "
              f"{statistics.median([r['ms'] + (r['verify_ms'] if decide(r) == 'click' and (r['conf'] or 0) < 0.70 else 0) for r in mine]):6.0f} "
              f"{statistics.median([r['tokens'] for r in mine]):6.0f}")


def sweep(rows, cases, arm):
    truth = {c["id"]: c["truth"] for c in cases}
    mine = [r for r in rows if r["arm"] == arm]
    print(f"limit sweep, arm {arm} (right/wrong/asked)")
    print("min_conf  as today      verify below the limit")
    for limit in (0.0, 0.3, 0.4, 0.45, 0.5, 0.55, 0.6, 0.62, 0.65, 0.7):
        cells = []
        for below in (False, True):
            got = [grade(r, truth[r["id"]], min_conf=limit, verify_below=below) for r in mine]
            cells.append(f"{got.count('right')}/{got.count('wrong')}/{got.count('asked')}")
        print(f"{limit:8.2f}  {cells[0]:13} {cells[1]}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=os.path.expanduser("~/nightfoll-data/realscreen"))
    ap.add_argument("--out", required=True)
    ap.add_argument("--arms", default="H0")
    ap.add_argument("--url", default="http://192.168.1.20:8081")
    ap.add_argument("--report", action="store_true")
    ap.add_argument("--sweep", help="arm whose confidence limit to sweep")
    ap.add_argument("--rules", action="store_true", help="compare today's rule with the agreement rule")
    a = ap.parse_args()
    cases = [json.loads(line) for line in open(os.path.join(a.root, "cases.jsonl"), encoding="utf-8") if line.strip()]
    done = []
    if os.path.exists(a.out):
        done = [json.loads(line) for line in open(a.out, encoding="utf-8")]
    if not (a.report or a.sweep):
        seen = {(r["id"], r["arm"]) for r in done}
        with open(a.out, "a", encoding="utf-8") as f:
            for arm in a.arms.split(","):
                for case in cases:
                    if (case["id"], arm) in seen:
                        continue
                    if demo_running():
                        sys.exit("a demo is running; stopped")
                    row = run_case(a.url, a.root, case, arm)
                    f.write(json.dumps(row) + "\n")
                    f.flush()
                    done.append(row)
    report(done, cases)
    if a.sweep:
        sweep(done, cases, a.sweep)
    if a.rules:
        compare_rules(done, cases, "H3-w3", [("H0", "H4-w1+win"), ("H3-w3", "H4-w1+win"), ("H3-w4", "H4-w1+win")])


if __name__ == "__main__":
    main()

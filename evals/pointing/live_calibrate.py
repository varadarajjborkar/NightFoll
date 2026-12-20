#!/usr/bin/env python3 -I
"""Run the agent's two grounder passes against the served grounder over labelled rows and write
them in the format of the zoom study (`{"id","pass","pt","lp",...}`), so that `offline_agree.py`
can score the agreement rule and the confidence floor for the model that is actually served.

Pass p1 mirrors `Grounder::ground` (the whole image fitted to about 1 MP, sides multiples of 32),
pass z2 mirrors `Grounder::verify_encoded` (a crop of `--fraction` of each side, at least 256 px,
centred on the p1 point, filled to about 1 MP). Points are in original image pixels.

Safe by construction: read-only on the Mac, evaluation traffic to the laptop host only, stops at
once when a `nightfoll-agent listen` process exists (the user is demoing), resumable (rows already
in the output are skipped). Needs Pillow.

  python3 -I evals/pointing/live_calibrate.py --rows R.jsonl --images DIR --out passes.jsonl \\
      [--clean C.jsonl] [--limit N] [--url http://192.168.1.20:8081]
"""
import argparse
import base64
import io
import json
import math
import os
import subprocess
import sys
import time
import urllib.request

from PIL import Image

MAX_PIXELS = 1_003_520
PROMPT = (
    "Localize an element on the GUI image according to the provided target and output a click "
    "position.\n * You must output a valid JSON following the format: {'properties': {'x': "
    "{'description': 'X coordinate as integer in [0, 1000]', 'maximum': 1000, 'minimum': 0, "
    "'title': 'X', 'type': 'integer'}, 'y': {'description': 'Y coordinate as integer in [0, 1000]', "
    "'maximum': 1000, 'minimum': 0, 'title': 'Y', 'type': 'integer'}}, 'required': ['x', 'y'], "
    "'title': 'VisualLocalizerOutput', 'type': 'object'}\n Your target is:\n"
)


def demo_running():
    out = subprocess.run(["ps", "-axo", "comm=,args="], capture_output=True, text=True).stdout
    for line in out.splitlines():
        comm, _, args = line.strip().partition(" ")
        if os.path.basename(comm) == "nightfoll-agent" and " listen" in " " + args:
            return True
    return False


def snap32(w, h):
    return max(int(w) // 32 * 32, 32), max(int(h) // 32 * 32, 32)


def ask(url, img, instruction):
    buf = io.BytesIO()
    img.convert("RGB").save(buf, "JPEG", quality=90)
    b64 = base64.b64encode(buf.getvalue()).decode()
    body = {
        "model": "holo",
        "messages": [{"role": "user", "content": [
            {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64," + b64}},
            {"type": "text", "text": PROMPT + instruction}]}],
        "temperature": 0, "max_tokens": 48, "stream": False, "logprobs": True,
        "chat_template_kwargs": {"enable_thinking": False},
    }
    req = urllib.request.Request(url + "/v1/chat/completions", json.dumps(body).encode(),
                                 {"Content-Type": "application/json"})
    t = time.time()
    c = json.load(urllib.request.urlopen(req, timeout=90))["choices"][0]
    wall = time.time() - t
    try:
        pt = json.loads(c["message"]["content"])
        xy = (float(pt["x"]), float(pt["y"]))
    except (ValueError, KeyError, TypeError):
        return None, [], wall
    lp = [[t["token"], t["logprob"]] for t in c.get("logprobs", {}).get("content", [])]
    return xy, lp, wall


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", required=True)
    ap.add_argument("--images", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--clean")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--fraction", type=float, default=0.5)
    ap.add_argument("--url", default="http://192.168.1.20:8081")
    a = ap.parse_args()
    rows = [json.loads(l) for l in open(a.rows, encoding="utf-8") if l.strip()]
    if a.clean:
        ok = {r["id"] for r in map(json.loads, open(a.clean, encoding="utf-8"))
              if r.get("audit") in ("valid", "unaudited_hit")}
        rows = [r for r in rows if r["id"] in ok]
    if a.limit:
        rows = rows[: a.limit]
    done = set()
    if os.path.exists(a.out):
        done = {json.loads(l)["id"] for l in open(a.out, encoding="utf-8") if l.strip()}
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    with open(a.out, "a", encoding="utf-8") as out:
        for n, r in enumerate(rows):
            if r["id"] in done:
                continue
            if n % 10 == 0 and demo_running():
                print("a demo is running: stopping", file=sys.stderr)
                return 2
            img = Image.open(os.path.join(a.images, r["image"]))
            w, h = img.size
            scale = min(1.0, math.sqrt(MAX_PIXELS / (w * h)))
            fw, fh = snap32(w * scale, h * scale)
            first_img = img if (fw, fh) == (w, h) else img.resize((fw, fh), Image.LANCZOS)
            xy, lp, wall = ask(a.url, first_img, r["instruction"])
            if xy is None:
                continue
            p1 = [xy[0] / 1000 * w, xy[1] / 1000 * h]
            out.write(json.dumps({"id": r["id"], "pass": "p1", "pt": p1, "lp": lp, "wall": wall}) + "\n")
            # z2
            cw = max(min(round(w * a.fraction), w), min(256, w))
            ch = max(min(round(h * a.fraction), h), min(256, h))
            x0 = int(min(max(round(p1[0] - cw / 2), 0), w - cw))
            y0 = int(min(max(round(p1[1] - ch / 2), 0), h - ch))
            s = math.sqrt(MAX_PIXELS / (cw * ch))
            zw, zh = snap32(cw * s, ch * s)
            crop = img.crop((x0, y0, x0 + cw, y0 + ch)).resize((zw, zh), Image.LANCZOS)
            zxy, zlp, zwall = ask(a.url, crop, r["instruction"])
            if zxy is not None:
                z = [x0 + zxy[0] / 1000 * cw, y0 + zxy[1] / 1000 * ch]
                out.write(json.dumps({"id": r["id"], "pass": "z2", "pt": z, "lp": zlp, "wall": zwall}) + "\n")
            out.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())

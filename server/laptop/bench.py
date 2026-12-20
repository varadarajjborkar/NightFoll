#!/usr/bin/env python3
"""Benchmark an OpenAI-compatible llama-server (stdlib only; runs on the Mac or the laptop).

  bench.py plan  --url http://HOST:8080 --model qwen --tools spec/versions/tools.0.3.2.json
  bench.py ground --url http://HOST:8081 --model holo --cases cases.json --widths 960 1280

cases.json: [{"image": "path.png", "instruction": "...", "box": [x0, y0, x1, y1]}] with box in
image pixel coordinates of the original image. Grounding uses Holo's [0,1000] normalized output.
Images are resized with `sips` (macOS) or Pillow if available.
"""
import argparse, base64, json, os, re, statistics, subprocess, sys, tempfile, time, urllib.request

def post(url, body, timeout=300):
    req = urllib.request.Request(url, json.dumps(body).encode(), {"Content-Type": "application/json"})
    t0 = time.perf_counter()
    with urllib.request.urlopen(req, timeout=timeout) as r:
        data = json.load(r)
    return data, time.perf_counter() - t0

def stream_ttft(url, body):
    body = dict(body, stream=True)
    req = urllib.request.Request(url, json.dumps(body).encode(), {"Content-Type": "application/json"})
    t0 = time.perf_counter(); first = None; n = 0
    with urllib.request.urlopen(req, timeout=300) as r:
        for line in r:
            line = line.strip()
            if not line.startswith(b"data:") or line.endswith(b"[DONE]"):
                continue
            d = json.loads(line[5:])
            ch = d.get("choices") or []
            if ch and (ch[0].get("delta", {}).get("content") or ch[0].get("delta", {}).get("tool_calls")):
                n += 1
                if first is None:
                    first = time.perf_counter() - t0
    return first, time.perf_counter() - t0, n

def timings(d):
    t = d.get("timings", {})
    return dict(prompt_n=t.get("prompt_n"), cache_n=t.get("cache_n"), prompt_ms=t.get("prompt_ms"),
                predicted_n=t.get("predicted_n"), predicted_ms=t.get("predicted_ms"),
                prefill_tps=t.get("prompt_per_second"), decode_tps=t.get("predicted_per_second"))

def resize(path, width):
    out = os.path.join(tempfile.gettempdir(), f"nf_{os.path.basename(path)}_{width}.jpg")
    try:
        from PIL import Image
        im = Image.open(path).convert("RGB"); w, h = im.size
        width = min(width, w)
        im.resize((width, round(h * width / w))).save(out, quality=90)
        return out, im.size
    except ImportError:
        subprocess.run(["sips", "-Z", str(width), "-s", "format", "jpeg", path, "--out", out], check=True, capture_output=True)
        w = int(re.search(r"pixelWidth: (\d+)", subprocess.run(["sips", "-g", "pixelWidth", path], capture_output=True, text=True).stdout).group(1))
        h = int(re.search(r"pixelHeight: (\d+)", subprocess.run(["sips", "-g", "pixelHeight", path], capture_output=True, text=True).stdout).group(1))
        return out, (w, h)

def plan(a):
    spec = json.load(open(a.tools))
    tools = [{"type": "function", "function": {"name": t["name"], "description": t["description"], "parameters": t["input_schema"]}} for t in spec["tools"]]
    sysmsg = ("You are NightFoll, a voice assistant that controls a computer. Platform: windows. Frontmost app: Google Chrome. "
              "Call exactly the tool(s) needed for the request. Never answer in prose when a tool fits.")
    cmds = [("turn the volume down twenty percent", "audio_change_volume"), ("open spotify", "app_open"),
            ("close this tab", "browser_tab_close"), ("show me the bluetooth settings", "settings_open"),
            ("mute the sound", "audio_mute"), ("switch to tab three", "browser_tab_switch"),
            ("remove slack from the taskbar", "dock_remove"), ("turn on the camera", "camera_open"),
            ("make the screen brighter by ten percent", "display_change_brightness"), ("take a screenshot", "system_screenshot")]
    rows = []
    for i, (cmd, want) in enumerate(cmds * a.repeat):
        body = {"model": a.model, "messages": [{"role": "system", "content": sysmsg}, {"role": "user", "content": cmd}],
                "tools": tools, "tool_choice": "auto", "temperature": 0, "max_tokens": 200, "cache_prompt": True,
                "chat_template_kwargs": {"enable_thinking": False}}
        d, dt = post(a.url + "/v1/chat/completions", body)
        calls = d["choices"][0]["message"].get("tool_calls") or []
        got = calls[0]["function"]["name"] if calls else None
        tm = timings(d)
        rows.append(dict(cmd=cmd, want=want, got=got, args=calls[0]["function"]["arguments"] if calls else d["choices"][0]["message"].get("content"), wall=dt, **tm))
        print(json.dumps(rows[-1]))
    ok = sum(r["got"] == r["want"] for r in rows)
    warm = [r["wall"] for r in rows[1:]]
    print(f"SUMMARY plan: tool-name match {ok}/{len(rows)}; wall first {rows[0]['wall']:.2f}s warm median {statistics.median(warm):.2f}s "
          f"prompt_n {rows[0]['prompt_n']} (+cache {rows[-1]['cache_n']}) decode_tps {statistics.median([r['decode_tps'] or 0 for r in rows]):.1f}")
    # time to first token (cold = new prefix vs cached)
    body = dict(body, messages=[{"role": "system", "content": sysmsg + " (variant)"}, {"role": "user", "content": "open notepad"}])
    ft, tot, n = stream_ttft(a.url + "/v1/chat/completions", body)
    print(f"SUMMARY plan ttft cold-prefix {ft:.2f}s total {tot:.2f}s")
    ft, tot, n = stream_ttft(a.url + "/v1/chat/completions", body)
    print(f"SUMMARY plan ttft warm-prefix {ft:.2f}s total {tot:.2f}s")

PROMPT = ("Localize the UI element described below in the image. Reply with the click point as (x, y) with integers in "
          "[0, 1000] normalized to the image, origin at the top-left.\nElement: {inst}")

def ground(a):
    cases = json.load(open(a.cases))
    for c in cases:
        c["image"] = os.path.expanduser(c["image"])
    for w in a.widths:
        rows = []
        for c in cases:
            small, (W, H) = resize(c["image"], w)
            b64 = base64.b64encode(open(small, "rb").read()).decode()
            body = {"model": a.model, "temperature": 0, "max_tokens": 48, "cache_prompt": False,
                    "chat_template_kwargs": {"enable_thinking": False},
                    "messages": [{"role": "user", "content": [
                        {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64," + b64}},
                        {"type": "text", "text": PROMPT.format(inst=c["instruction"])}]}]}
            d, dt = post(a.url + "/v1/chat/completions", body)
            txt = d["choices"][0]["message"].get("content") or ""
            m = re.findall(r"-?\d+(?:\.\d+)?", txt)
            hit = None; pt = None
            if len(m) >= 2:
                x, y = float(m[0]) / 1000 * W, float(m[1]) / 1000 * H
                x0, y0, x1, y1 = c["box"]
                pt = (round(x), round(y)); hit = x0 <= x <= x1 and y0 <= y <= y1
            tm = timings(d)
            rows.append(dict(w=w, inst=c["instruction"], out=txt.strip(), pt=pt, hit=hit, wall=dt, **tm))
            print(json.dumps(rows[-1]))
        hits = sum(1 for r in rows if r["hit"])
        walls = [r["wall"] for r in rows]
        print(f"SUMMARY ground w={w}: hit {hits}/{len(rows)}; wall median {statistics.median(walls):.2f}s min {min(walls):.2f}s max {max(walls):.2f}s; "
              f"prompt_n median {statistics.median([r['prompt_n'] or 0 for r in rows])} prefill_tps {statistics.median([r['prefill_tps'] or 0 for r in rows]):.0f}")

if __name__ == "__main__":
    p = argparse.ArgumentParser(); s = p.add_subparsers(dest="cmd", required=True)
    a1 = s.add_parser("plan"); a1.add_argument("--url", required=True); a1.add_argument("--model", default="qwen")
    a1.add_argument("--tools", default="spec/versions/tools.0.3.2.json"); a1.add_argument("--repeat", type=int, default=2)
    a2 = s.add_parser("ground"); a2.add_argument("--url", required=True); a2.add_argument("--model", default="holo")
    a2.add_argument("--cases", required=True); a2.add_argument("--widths", type=int, nargs="+", default=[960, 1280])
    a = p.parse_args()
    {"plan": plan, "ground": ground}[a.cmd](a)

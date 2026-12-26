#!/usr/bin/env python3
"""Make a page of a recorded run: each request with its picture, what was pressed and why.

usage: run_view.py <folder of a run>     writes index.html into it and prints its path
"""
import html
import json
import sys
from pathlib import Path

CSS = """body{font:15px/1.45 -apple-system,sans-serif;margin:0;background:#f6f6f4;color:#1c1c1a}
main{max-width:1180px;margin:0 auto;padding:24px}h1{font-size:20px}article{background:#fff;border:1px solid #ddd;border-radius:10px;
margin:14px 0;padding:14px;display:grid;grid-template-columns:minmax(280px,1fr) 2fr;gap:16px}.bad{border-left:5px solid #c0392b}
.slow b.ms{color:#b9770e}h2{font-size:16px;margin:0 0 6px}p{margin:4px 0}code{font-size:12px;color:#555;word-break:break-all}
.pic{position:relative}.pic img{width:100%;display:block;border-radius:6px}.dot{position:absolute;border:3px solid #e74c3c;border-radius:6px;
box-sizing:border-box;min-width:14px;min-height:14px}.dot i{position:absolute;top:-20px;left:0;background:#e74c3c;color:#fff;font:bold 12px sans-serif;
padding:1px 5px;border-radius:4px}nav label{margin-right:14px}@media(prefers-color-scheme:dark){body{background:#1b1b1a;color:#eee}
article{background:#262625;border-color:#3a3a38}code{color:#aaa}}"""
JS = """function f(){const b=document.getElementById('bad').checked,s=document.getElementById('slow').checked;
document.querySelectorAll('article').forEach(a=>a.hidden=(b&&!a.classList.contains('bad'))||(s&&!a.classList.contains('slow')))}"""


def marks(r):
    """Boxes over the picture, in percent, for what was pressed or scrolled."""
    region = r.get("region")
    if not region or not region[2] or not region[3]:
        return ""
    x0, y0, w, h = region
    out = []
    for n, c in enumerate(r.get("calls", [])):
        a, frame = c.get("args") or {}, (r.get("frames") or [None] * 99)[n]
        if frame is None and a.get("x") is not None and a.get("y") is not None:
            frame = [a["x"] - 7, a["y"] - 7, 14, 14]
        if not frame:
            continue
        left, top = (frame[0] - x0) / w * 100, (frame[1] - y0) / h * 100
        if -5 <= left <= 100 and -5 <= top <= 100:
            out.append(
                f'<span class="dot" style="left:{left:.2f}%;top:{top:.2f}%;width:{frame[2] / w * 100:.2f}%;'
                f'height:{frame[3] / h * 100:.2f}%"><i>{n + 1}</i></span>'
            )
    return "".join(out)


def article(r, before):
    e = html.escape
    calls = r.get("calls", [])
    bad = r.get("route") in ("error", "refused") or any(c.get("ok") is False for c in calls)
    ms = r.get("total_ms", 0)
    kind = ("bad " if bad else "") + ("slow" if ms > 2000 else "")
    steps = "".join(
        f"<p>{n + 1}. <b>{e(c['tool'])}</b> <code>{e(json.dumps(c.get('args'), ensure_ascii=False))}</code><br>"
        f"{'ok' if c.get('ok') else 'FAILED'}: {e(str(c.get('summary', '')))}</p>"
        for n, c in enumerate(calls)
    )
    stages = ", ".join(f"{s['stage']} {s['micros'] / 1000:.0f}" for s in r.get("stages", []) if s["micros"] > 50000)
    picture = r.get("picture")
    shown = picture or before
    pic = f'<div class="pic"><img loading="lazy" src="{e(shown)}">{marks(r) if picture else ""}</div>' if shown else ""
    return (
        f'<article class="{kind}"><div><h2>{e(r.get("transcript", ""))}</h2>'
        f"<p>{e(r.get('message') or r.get('reply') or '(nothing done)')}</p>"
        f"<p><b class='ms'>{ms / 1000:.2f} s</b> · {e(str(r.get('route')))}</p><p><code>{e(', '.join(r.get('rules', [])))}</code></p>"
        f"{steps}<p><code>{e(stages)}</code></p></div>{pic}</article>"
    ), shown


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1]).expanduser()
    rows = [json.loads(x) for x in (folder / "requests.jsonl").read_text().splitlines() if x.strip()]
    rows.sort(key=lambda r: r.get("at", 0))
    parts, before = [], None
    for r in rows:
        one, before = article(r, before)
        parts.append(one)
    slow = sum(r.get("total_ms", 0) > 2000 for r in rows)
    page = (
        f'<!doctype html><meta charset="utf-8"><title>NightFoll run</title><style>{CSS}</style><main>'
        f"<h1>{html.escape(folder.name)}: {len(rows)} requests, {slow} over 2 s</h1>"
        f'<nav><label><input type="checkbox" id="bad" onchange="f()"> only failed</label>'
        f'<label><input type="checkbox" id="slow" onchange="f()"> only slow</label></nav>{"".join(parts)}</main><script>{JS}</script>'
    )
    out = folder / "index.html"
    out.write_text(page)
    print(out)


if __name__ == "__main__":
    main()

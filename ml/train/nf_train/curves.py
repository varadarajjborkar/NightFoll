"""Turn a supervised run's logs into one PNG and one markdown table so the loss landscape can be read at a glance.

    python -m nf_train.curves --run ~/nightfoll-data/runs/ground_sft [--out DIR]

Reads `curves.jsonl` (train loss, grad norm, LR per log; HF eval loss; task metric per evaluation) and
`supervisor_log.jsonl` (interventions) from the run directory and writes `curves.png` and `curves.md` next to them. The PNG is
drawn with Pillow only, so it works on a bare training box. Panels: train loss (raw and smoothed) with validation loss, the task
metric with the best point marked, the grad norm (clip level and cap), and the LR scale. Vertical lines mark interventions: red
rollback, orange LR reduction, black stop.
"""

from __future__ import annotations

import argparse
import json
import math
import os
from typing import Any


def _read(path: str) -> list[dict[str, Any]]:
    if not os.path.exists(path):
        return []
    out = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                try:
                    out.append(json.loads(line))
                except json.JSONDecodeError:
                    pass
    return out


def _ema(vals: list[float], d: float = 0.9) -> list[float]:
    out, e = [], None
    for v in vals:
        e = v if e is None else d * e + (1 - d) * v
        out.append(e)
    return out


def _fmt(v: Any, nd: int = 4) -> str:
    if v is None:
        return ""
    if isinstance(v, float):
        return f"{v:.{nd}f}"
    return str(v)


def _font(size: int):
    from PIL import ImageFont

    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def _panel(d, box, title, series, vlines, xmax, ylog=False, hlines=()):
    """series: list of (points [(x, y)], color, style) with style 'line' or 'dot'."""
    x0, y0, x1, y1 = box
    f, fs = _font(18), _font(13)
    d.rectangle(box, outline=(120, 120, 125), width=1)
    d.text((x0 + 8, y0 + 4), title, fill=(20, 20, 25), font=f)
    ys = [y for pts, _, _ in series for _, y in pts if y is not None and math.isfinite(y) and (y > 0 or not ylog)]
    ys += [h for h, _ in hlines if math.isfinite(h) and (h > 0 or not ylog)]
    if not ys:
        d.text((x0 + 10, (y0 + y1) // 2), "no data", fill=(120, 120, 125), font=f)
        return
    tf = (lambda v: math.log10(v)) if ylog else (lambda v: v)
    lo, hi = min(tf(v) for v in ys), max(tf(v) for v in ys)
    pad = (hi - lo) * 0.08 or 0.5
    lo, hi = lo - pad, hi + pad
    px0, py0, px1, py1 = x0 + 52, y0 + 30, x1 - 12, y1 - 24

    def X(x):
        return px0 + (px1 - px0) * x / max(xmax, 1)

    def Y(v):
        return py1 - (py1 - py0) * (tf(v) - lo) / (hi - lo)

    for k in range(5):  # y grid and labels
        gv = lo + (hi - lo) * k / 4
        yy = py1 - (py1 - py0) * k / 4
        d.line([px0, yy, px1, yy], fill=(225, 225, 228))
        d.text((x0 + 4, yy - 7), f"{(10 ** gv if ylog else gv):.3g}", fill=(90, 90, 95), font=fs)
    for k in range(5):
        xv = xmax * k / 4
        d.text((X(xv) - 12, py1 + 4), f"{xv:.0f}", fill=(90, 90, 95), font=fs)
    for h, col in hlines:
        if h > 0 or not ylog:
            d.line([px0, Y(h), px1, Y(h)], fill=col, width=1)
    for step, col in vlines:
        d.line([X(step), py0, X(step), py1], fill=col, width=2)
    for pts, color, style in series:
        pts = [(x, y) for x, y in pts if y is not None and math.isfinite(y) and (y > 0 or not ylog)]
        if style == "line":
            for a, b in zip(pts, pts[1:]):
                d.line([X(a[0]), Y(a[1]), X(b[0]), Y(b[1])], fill=color, width=2)
        else:
            for x, y in pts:
                d.ellipse([X(x) - 4, Y(y) - 4, X(x) + 4, Y(y) + 4], fill=color)


def render(run_dir: str, out_dir: str | None = None) -> dict[str, str]:
    from PIL import Image, ImageDraw

    out_dir = out_dir or run_dir
    curves = _read(os.path.join(run_dir, "curves.jsonl"))
    events = _read(os.path.join(run_dir, "supervisor_log.jsonl"))
    tr = [(c["step"], c["loss"]) for c in curves if c.get("loss") is not None]
    gn = [(c["step"], c["grad_norm"]) for c in curves if c.get("grad_norm") is not None]
    sc = [(c["step"], c.get("lr_scale", 1.0)) for c in curves if "lr_scale" in c and "loss" in c]
    el = [(c["step"], c["eval_loss"]) for c in curves if c.get("eval_loss") is not None]
    mt = [(c["step"], c["metric"]) for c in curves if c.get("metric") is not None]
    vl = [(c["step"], c["val_loss"]) for c in curves if c.get("val_loss") is not None]
    xmax = max([s for s, _ in tr + gn + mt + el] + [1])
    vlines = []
    for e in events:
        if e["event"] == "rollback":
            vlines.append((e["step"], (200, 40, 40)))
        elif e["event"] == "reduce_lr":
            vlines.append((e["step"], (230, 140, 20)))
        elif e["event"] == "stop":
            vlines.append((e["step"], (20, 20, 20)))
    W, H = 1500, 1000
    img = Image.new("RGB", (W, H), (250, 250, 252))
    d = ImageDraw.Draw(img)
    blue, grey, green, purple = (40, 100, 200), (170, 190, 220), (30, 150, 90), (150, 60, 170)
    boxes = [(10, 10, 745, 495), (755, 10, 1490, 495), (10, 505, 745, 990), (755, 505, 1490, 990)]
    _panel(d, boxes[0], "train loss (grey raw, blue EMA); validation loss (green HF eval, purple per-source mean)",
           [(tr, grey, "line"), (list(zip([s for s, _ in tr], _ema([v for _, v in tr]))), blue, "line"), (el, green, "dot"), (vl, purple, "dot")], vlines, xmax)
    best = max(mt, key=lambda p: p[1]) if mt else None
    _panel(d, boxes[1], "task metric on the dev set (green) and best (red)", [(mt, green, "line"), (mt, green, "dot")] + ([([best], (200, 40, 40), "dot")] if best else []), vlines, xmax)
    _panel(d, boxes[2], "grad norm (log); clip level 1.0", [(gn, blue, "line")], vlines, xmax, ylog=True, hlines=[(1.0, (200, 160, 160))])
    _panel(d, boxes[3], "learning-rate scale (1.0 = schedule as configured)", [(sc, purple, "line")], vlines, xmax)
    png = os.path.join(out_dir, "curves.png")
    img.save(png)
    md = os.path.join(out_dir, "curves.md")
    with open(md, "w", encoding="utf-8") as f:
        f.write(_markdown(run_dir, events, tr, el))
    return {"png": png, "md": md}


def _markdown(run_dir: str, events: list[dict[str, Any]], tr, el) -> str:
    ev = [e for e in events if e["event"] == "eval"]
    lines = ["# Training curves", "", f"Run: `{run_dir}`", "", "![curves](curves.png)", ""]
    if tr:
        lines += [f"Train loss: first log {_fmt(tr[0][1])}, last log {_fmt(tr[-1][1])}, minimum {_fmt(min(v for _, v in tr))}.", ""]
    if ev:
        probe_keys = sorted({k for e in ev for k in (e.get("probes") or {}) if k not in ("n", "by_tag")})
        srcs = sorted({k for e in ev for k in (e.get("source_loss") or {})})
        head = ["step", "task metric", "train loss ema"] + [f"loss[{s}]" for s in srcs] + probe_keys + ["best"]
        lines += ["## Evaluations", "", "| " + " | ".join(head) + " |", "|" + "|".join("---" for _ in head) + "|"]
        for e in ev:
            row = [str(e["step"]), _fmt(e.get("metric")), _fmt(e.get("train_loss_ema"))]
            row += [_fmt((e.get("source_loss") or {}).get(s)) for s in srcs]
            row += [_fmt((e.get("probes") or {}).get(k), 3) for k in probe_keys]
            row += ["yes" if e.get("best") else ""]
            lines.append("| " + " | ".join(row) + " |")
        lines.append("")
    inter = [e for e in events if e["event"] in ("rollback", "reduce_lr", "stop", "warn", "select_best", "drill", "resume")]
    if inter:
        lines += ["## Interventions", "", "| step | event | why |", "|---|---|---|"]
        for e in inter:
            lines.append(f"| {e['step']} | {e['event']} | {str(e.get('reason', '')).replace('|', '/')} |")
        lines.append("")
    rep = [e for e in events if e["event"] == "report"]
    if rep:
        r = rep[-1]
        lines += ["## Verdict", "", f"- stop reason: {r.get('stop_reason') or 'schedule finished'}", f"- best step {r.get('best_step')} with task metric {_fmt(r.get('best_metric'))}; final weights from step {r.get('selected_step')}",
                  f"- rollbacks {r.get('rollbacks')}, LR reductions {r.get('lr_reductions')}, overfit flag {r.get('overfit')}, underfit flag {r.get('underfit')}"]
        for a in r.get("advice") or []:
            lines.append(f"- advice: {a}")
        lines.append("")
    return "\n".join(lines).rstrip("\n") + "\n"


def main(argv: list[str] | None = None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--run", required=True)
    ap.add_argument("--out", default=None)
    a = ap.parse_args(argv)
    print(json.dumps(render(os.path.expanduser(a.run), a.out and os.path.expanduser(a.out)), indent=1))


if __name__ == "__main__":
    main()

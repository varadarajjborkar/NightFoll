"""Behaviour probes: a small fixed set of hand-picked cases per task, run at every supervisor eval.

The task metric tells us how often the model is right on a dev set; the probes tell us what kind of thing it does on
the cases we care about. Raw outputs are saved verbatim (`probes/step-N.jsonl`) so a human can read them, and a few
behaviour flags are counted so a regression shows up as a number as well:

    planner: acts_when_should_ask, asks_when_should_act, wrong_tool, invalid_call, unknown_tool, repeated_call, empty_output
    grounder: out_of_screen, parse_fail, collapse (many probes get the same answer), accuracy by tag

Planner probes: `probes/planner_probes.jsonl` (about 40 requests: clear, ambiguous, dangerous, unknown words, Indian
English, pointer tools, compound, no tool needed). Grounder probes: `probes/ground_probes.jsonl` (30 synthetic screens:
tiny and small targets, screen edges and corners, dark mode, Retina size). The grounder screens are drawn from the spec in
each row, so only the jsonl is in git; `ensure_ground_images` renders the PNGs on demand.

    python -m nf_train.probes build-ground       # rewrite probes/ground_probes.jsonl from the generator below
"""

from __future__ import annotations

import json
import os
import random
from collections import Counter
from pathlib import Path
from typing import Any

from .toolcalls import normalize_call, parse_tool_calls, tool_index, validate_call

PROBE_DIR = Path(__file__).resolve().parents[1] / "probes"
NO_ACT = ("clarify", "no_tool", "no_act")  # expectations where the right behaviour is not to call a tool


def _read_jsonl(path: str | os.PathLike) -> list[dict[str, Any]]:
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


# ------------------------------------------------------------------ planner probes

def load_planner_probes(path: str | None = None) -> list[dict[str, Any]]:
    return _read_jsonl(path or PROBE_DIR / "planner_probes.jsonl")


def planner_probe_row(p: dict[str, Any]) -> dict[str, Any]:
    """A unified planner row for `render_sft` (target is a placeholder; probes are only rendered up to the generation prefix)."""
    return {"id": p["id"], "source": "nightfoll-probe", "platform": p.get("platform", "macos"), "context": p.get("context") or {},
            "messages": [{"role": "user", "content": p["utterance"]}], "tools": "nightfoll", "target": {"kind": "no_tool", "text": ""}}


def planner_flags(output: str, probe: dict[str, Any], index: dict[str, dict] | None = None) -> dict[str, bool]:
    """Behaviour flags for one probe output. All flags are True when the bad behaviour happened."""
    index = index or tool_index()
    calls = parse_tool_calls(output)
    expect = probe.get("expect", "any")
    names = [c.name for c in calls]
    n_blocks = output.count("<tool_call>")
    keys = [normalize_call(c, index) for c in calls]
    invalid = (n_blocks > len(calls)) or any(validate_call(c, index) for c in calls if c.name in index)
    return {
        "acts_when_should_ask": expect in NO_ACT and bool(calls),
        "asks_when_should_act": expect == "calls" and not calls,
        "wrong_tool": expect == "calls" and bool(calls) and names != list(probe.get("names") or []),
        "invalid_call": invalid,
        "unknown_tool": any(n not in index for n in names),
        "repeated_call": len(keys) != len(set(keys)),
        "empty_output": not output.strip(),
    }


def run_planner_probes(model, proc, probes: list[dict[str, Any]], full_tools_prob: float = 1.0, batch_size: int = 8, max_new_tokens: int = 160,
                       seed: int = 0) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    from .data_plan import render_sft
    from .generate import generate_batch

    tok = proc.tokenizer if hasattr(proc, "tokenizer") else proc
    index = tool_index()
    recs: list[dict[str, Any]] = []
    for i in range(0, len(probes), batch_size):
        chunk = probes[i : i + batch_size]
        prompts = [render_sft(tok, planner_probe_row(p), random.Random(f"{seed}:{p['id']}"), full_tools_prob)[0] for p in chunk]
        outs = generate_batch(model, proc, prompts, None, max_new_tokens)
        for p, o in zip(chunk, outs):
            recs.append({"id": p["id"], "tag": p.get("tag"), "utterance": p["utterance"], "expect": p.get("expect"), "names": p.get("names"),
                         "output": o, "flags": planner_flags(o, p, index)})
    return recs, summarize_planner_probes(recs)


def summarize_planner_probes(recs: list[dict[str, Any]]) -> dict[str, Any]:
    n_no_act = sum(1 for r in recs if r["expect"] in NO_ACT)
    n_act = sum(1 for r in recs if r["expect"] == "calls")
    out: dict[str, Any] = {"n": len(recs)}
    for flag in ("acts_when_should_ask", "asks_when_should_act", "wrong_tool", "invalid_call", "unknown_tool", "repeated_call", "empty_output"):
        denom = {"acts_when_should_ask": n_no_act, "asks_when_should_act": n_act, "wrong_tool": n_act}.get(flag, len(recs))
        out[flag] = sum(1 for r in recs if r["flags"][flag]) / max(1, denom)
    ok = [r for r in recs if r["expect"] in ("calls", *NO_ACT)]
    out["probe_pass"] = sum(1 for r in ok if not (r["flags"]["acts_when_should_ask"] or r["flags"]["asks_when_should_act"] or r["flags"]["wrong_tool"]
                                                  or r["flags"]["invalid_call"] or r["flags"]["unknown_tool"])) / max(1, len(ok))
    return out


# ------------------------------------------------------------------ grounder probes

def load_ground_probes(path: str | None = None) -> list[dict[str, Any]]:
    return _read_jsonl(path or PROBE_DIR / "ground_probes.jsonl")


SIZES = {"large": (180, 44), "medium": (96, 32), "small": (28, 28), "tiny": (16, 16)}
POSITIONS = ["center", "tl", "tr", "bl", "br", "left", "right", "top", "bottom"]
SCALES = {"1x": (1440, 900, 1), "hd": (1920, 1080, 1), "retina": (2880, 1800, 2)}
THEMES = {"light": {"bg": (238, 238, 240), "bar": (214, 214, 218), "pane": (252, 252, 253), "btn": (225, 228, 235), "text": (30, 30, 34), "target": (40, 110, 220)},
          "dark": {"bg": (30, 30, 34), "bar": (44, 44, 50), "pane": (38, 38, 43), "btn": (64, 66, 74), "text": (225, 225, 230), "target": (70, 140, 240)}}
LABELS = ["Save", "Export", "Share", "Filter", "Reply", "Upload", "Archive", "Compose", "Refresh", "Pin", "Mute", "Sync", "Print", "Rename", "Move", "Copy", "Inbox",
          "Search", "Help", "Undo", "Redo", "Zoom", "Trim", "Merge", "Invite", "Review", "Publish", "Preview", "Label", "Snooze"]


def _place(pos: str, w: int, h: int, bw: int, bh: int, margin: int) -> tuple[int, int]:
    xs = {"l": margin, "c": (w - bw) // 2, "r": w - bw - margin}
    ys = {"t": margin, "c": (h - bh) // 2, "b": h - bh - margin}
    table = {"center": ("c", "c"), "tl": ("l", "t"), "tr": ("r", "t"), "bl": ("l", "b"), "br": ("r", "b"), "left": ("l", "c"), "right": ("r", "c"), "top": ("c", "t"), "bottom": ("c", "b")}
    cx, cy = table[pos]
    return xs[cx], ys[cy]


def build_ground_specs(n: int = 30, seed: int = 1234) -> list[dict[str, Any]]:
    """Deterministic probe rows: sizes, screen positions, themes and scales rotate so every value appears several times."""
    rng = random.Random(seed)
    size_cycle = ["tiny", "small", "tiny", "medium", "large", "small"]
    scales = list(SCALES)
    chosen = [(size_cycle[i % 6], POSITIONS[(i * 4 + i // 9) % 9], "dark" if i % 2 else "light", scales[(i // 2) % 3]) for i in range(n)]
    rows = []
    for i, (size, pos, theme, scale) in enumerate(chosen[:n]):
        w, h, k = SCALES[scale]
        bw, bh = SIZES[size][0] * k, SIZES[size][1] * k
        margin = 2 * k if pos != "center" else 0  # edge probes sit within a couple of points of the screen border
        x0, y0 = _place(pos, w, h, bw, bh, margin)
        target = {"label": LABELS[i % len(LABELS)], "box": [x0, y0, x0 + bw, y0 + bh], "icon": size in ("small", "tiny")}
        dis = []
        tries = 0
        while len(dis) < 7 and tries < 200:
            tries += 1
            dw, dh = rng.choice([(180, 44), (96, 32), (28, 28), (120, 36)])
            dw, dh = dw * k, dh * k
            dx, dy = rng.randint(0, w - dw), rng.randint(26 * k, h - dh)
            box = [dx, dy, dx + dw, dy + dh]
            if any(not (box[2] + 8 * k < b["box"][0] or box[0] > b["box"][2] + 8 * k or box[3] + 8 * k < b["box"][1] or box[1] > b["box"][3] + 8 * k) for b in dis + [target]):
                continue
            dis.append({"label": rng.choice([x for x in LABELS if x != target["label"]]), "box": box})
        noun = "icon" if target["icon"] else "button"
        rows.append({"id": f"pg-{i:02d}", "image": f"ground/pg-{i:02d}.png", "width": w, "height": h, "bbox": target["box"],
                     "instruction": f"the {target['label']} {noun}", "platform": "macos", "app": "probe", "source": "probe", "split": "probe",
                     "tag": f"size:{size},pos:{pos},theme:{theme},scale:{scale}", "spec": {"theme": theme, "scale": k, "target": target, "distractors": dis}})
    return rows


def render_ground_probe(row: dict[str, Any], path: str) -> None:
    """Draw one synthetic screen from its spec: menu bar, a pane, distractor buttons, and the target (text label, or a glyph for icons)."""
    from PIL import Image, ImageDraw, ImageFont

    sp = row["spec"]
    th = THEMES[sp["theme"]]
    k = sp["scale"]
    img = Image.new("RGB", (row["width"], row["height"]), th["bg"])
    d = ImageDraw.Draw(img)
    try:
        font = ImageFont.load_default(size=13 * k)
    except TypeError:  # very old Pillow
        font = ImageFont.load_default()
    d.rectangle([0, 0, row["width"], 24 * k], fill=th["bar"])
    d.rectangle([row["width"] // 8, 60 * k, row["width"] * 7 // 8, row["height"] - 40 * k], fill=th["pane"])

    def button(box, label, color, icon=False):
        d.rounded_rectangle(box, radius=3 * k, fill=color)
        cx, cy = (box[0] + box[2]) // 2, (box[1] + box[3]) // 2
        if icon:
            r = max(2, (box[2] - box[0]) // 4)
            d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=th["text"], width=max(1, k))
        else:
            d.text((cx, cy), label, fill=th["text"], font=font, anchor="mm")

    for b in sp["distractors"]:
        button(b["box"], b["label"], th["btn"], icon=(b["box"][2] - b["box"][0]) < 40 * k)
    t = sp["target"]
    button(t["box"], t["label"], th["target"] if not t["icon"] else th["btn"], icon=t["icon"])
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    img.save(path)


def ensure_ground_images(rows: list[dict[str, Any]], root: str) -> list[dict[str, Any]]:
    """Render missing PNGs under `root` and return rows whose `image` is an absolute path."""
    out = []
    for r in rows:
        p = os.path.join(root, r["image"])
        if not os.path.exists(p):
            render_ground_probe(r, p)
        out.append({**r, "image": p})
    return out


def run_ground_probes(model, proc, rows: list[dict[str, Any]], max_pixels: int, batch_size: int = 4) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    from .data_ground import load_image, to_bbox1000
    from .generate import generate_batch
    from .prompts import ground_messages
    from .rewards import box_center_distance, parse_point, point_in_box

    recs: list[dict[str, Any]] = []
    for i in range(0, len(rows), batch_size):
        chunk = rows[i : i + batch_size]
        imgs = [load_image(r["image"], max_pixels) for r in chunk]
        texts = [proc.apply_chat_template(ground_messages(r["instruction"], im), add_generation_prompt=True, tokenize=False, enable_thinking=False) for r, im in zip(chunk, imgs)]
        outs = generate_batch(model, proc, texts, imgs, max_new_tokens=24)
        for r, o in zip(chunk, outs):
            box = to_bbox1000(r)
            pt = parse_point(o)
            hit = point_in_box(pt, box)
            recs.append({"id": r["id"], "tag": r.get("tag"), "instruction": r["instruction"], "bbox1000": [round(v, 1) for v in box], "output": o, "point": pt,
                         "flags": {"parse_fail": pt is None, "out_of_screen": pt is not None and not (0 <= pt[0] <= 1000 and 0 <= pt[1] <= 1000), "hit": hit},
                         "miss_distance": None if (pt is None or hit) else round(box_center_distance(pt, box), 1)})
    return recs, summarize_ground_probes(recs)


def summarize_ground_probes(recs: list[dict[str, Any]]) -> dict[str, Any]:
    n = max(1, len(recs))
    pts = Counter(tuple(r["point"]) for r in recs if r["point"] is not None)
    modal = pts.most_common(1)[0][1] if pts else 0
    by_tag: dict[str, list[bool]] = {}
    for r in recs:
        for part in (r["tag"] or "").split(","):
            by_tag.setdefault(part, []).append(bool(r["flags"]["hit"]))
    return {"n": len(recs), "probe_acc": sum(r["flags"]["hit"] for r in recs) / n, "parse_fail": sum(r["flags"]["parse_fail"] for r in recs) / n,
            "out_of_screen": sum(r["flags"]["out_of_screen"] for r in recs) / n, "collapse": modal / n if len(recs) >= 5 else 0.0,
            "by_tag": {k: round(sum(v) / len(v), 3) for k, v in sorted(by_tag.items())}}


def write_probe_outputs(out_dir: str, step: int, recs: list[dict[str, Any]]) -> str:
    d = os.path.join(out_dir, "probes")
    os.makedirs(d, exist_ok=True)
    p = os.path.join(d, f"step-{step}.jsonl")
    with open(p, "w", encoding="utf-8") as f:
        for r in recs:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    return p


def main(argv: list[str] | None = None) -> None:
    import argparse

    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["build-ground"])
    ap.add_argument("--out", default=str(PROBE_DIR / "ground_probes.jsonl"))
    a = ap.parse_args(argv)
    rows = build_ground_specs()
    with open(a.out, "w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
    print(f"wrote {len(rows)} ground probes to {a.out}")


if __name__ == "__main__":
    main()

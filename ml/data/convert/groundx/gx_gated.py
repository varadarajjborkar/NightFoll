#!/usr/bin/env python3
"""Gated Hugging Face grounding sets (ScreenRef, UGround-V1-Data) -> click-point rows, shard by shard (one shard on disk at a time).

  gx_gated.py --kind screenref --repo PrentisAI/ScreenRef --files data/train-00002-of-00447.parquet ... --root R --out O --job gxscreenref
  gx_gated.py --kind uground --repo osunlp/UGround-V1-Data --files web_hybrid_773k_max_25qa_filtered/part-00000-....parquet ...
  add --inspect to print the schema and the first conversations of the first file and stop.

The Hugging Face token is read by huggingface_hub from the environment or ~/.cache/huggingface/token; it is never printed or stored in rows.
Both sets give one click point per row, normalized to a 1000 x 1000 space; the point is stored as a 12 px box (size_bucket "point").
Licence tags: ScreenRef rows get `license` "research-only" (restricted research licence, no redistribution: keep out of any published mix),
UGround rows "CC-BY-NC-SA-4.0". Filters: gx_common text filter, instructions that name a gesture other than a click (right-click, double-click,
hover, drag, long-press: ScreenRef notes 3.6 percent of its video rows), abstain rows, text_box tasks, screens within 1 bit of one already used,
eval-leak phash guard within --leak-bits (root/eval_hashes.jsonl must hold every eval hash, including the clean GUIrilla test).
At most --per-image rows per screenshot. --max-side sets the stored long side (ScreenRef Ubuntu is 1920x1080: 1920 keeps it above 2 megapixels).
"""
from __future__ import annotations

import argparse
import json
import os
import random
import re
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gx_common  # noqa: E402
from gx_common import LeakGuard, Sink, bad_text, download, open_img, phash_hex, split_of  # noqa: E402

GESTURE = re.compile(r"\b(right[- ]?click|double[- ]?click|hover|drag|long[- ]?press|long press|scroll|type|enter text|swipe)\b", re.I)
TOOL = re.compile(r'"coordinate"\s*:\s*\[\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*\]')
PAIR = re.compile(r"\(\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*\)")
BOXRE = re.compile(r"\[\[\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*\]\]")


def turns(conv) -> tuple[str, str]:
    if isinstance(conv, str):
        conv = json.loads(conv)
    human = next((t["value"] for t in conv if t["from"] in ("human", "user")), "")
    gpt = next((t["value"] for t in conv if t["from"] in ("gpt", "assistant")), "")
    return human, gpt


def clean_instruction(human: str) -> str:
    t = human.replace("<image>", " ")
    t = re.sub(r"\s+", " ", t).strip()
    return t


def parse_screenref(row: dict) -> list | str:
    human, gpt = turns(row["conversations"])
    if "abstain" in gpt:
        return "abstain"
    if "<box>" in gpt:
        return "text_box"
    m = TOOL.search(gpt)
    if not m:
        return "no_point"
    return [(clean_instruction(human), float(m.group(1)), float(m.group(2)), row.get("task", ""))]


DESC = re.compile(r"Description:\s*(.*?)\s*(?:\n\s*)*Answer:", re.S)


def parse_uground(row: dict) -> list | str:
    """Multi-turn rows: every human turn holds `Description: ... Answer:`, the next gpt turn `(x, y)` in a 0-999 space."""
    conv = json.loads(row["conversations"]) if isinstance(row["conversations"], str) else row["conversations"]
    out = []
    for i in range(0, len(conv) - 1, 2):
        d = DESC.search(conv[i]["value"])
        m = PAIR.search(conv[i + 1]["value"])
        if d and m and "<br" not in d.group(1):
            out.append((re.sub(r"\s+", " ", d.group(1)).strip(), float(m.group(1)), float(m.group(2)), "web_hybrid"))
    return out or "no_point"


def inspect(path: Path) -> None:
    import pyarrow.parquet as pq
    pf = pq.ParquetFile(path)
    print(pf.schema_arrow)
    print("rows", pf.metadata.num_rows, "row groups", pf.metadata.num_row_groups)
    b = next(pf.iter_batches(batch_size=4, columns=[c for c in pf.schema_arrow.names if c != "image"]))
    for r in b.to_pylist():
        print(json.dumps(r, ensure_ascii=False)[:1800])


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--kind", choices=["screenref", "uground"], required=True)
    ap.add_argument("--repo", required=True)
    ap.add_argument("--files", nargs="+", required=True)
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--scratch", type=Path, required=True)
    ap.add_argument("--job", required=True)
    ap.add_argument("--leak-bits", type=int, default=6)
    ap.add_argument("--per-image", type=int, default=4)
    ap.add_argument("--max-side", type=int, default=1536)
    ap.add_argument("--max-rows", type=int, default=0)
    ap.add_argument("--platform", default="desktop")
    ap.add_argument("--inspect", action="store_true")
    a = ap.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    gx_common.MAX_SIDE = a.max_side
    lic = "research-only" if a.kind == "screenref" else "CC-BY-NC-SA-4.0"
    parse = parse_screenref if a.kind == "screenref" else parse_uground
    guard = LeakGuard(a.root, max_dist=a.leak_bits)
    state_p = a.out / "state.json"
    state = json.loads(state_p.read_text()) if state_p.exists() else {"done": [], "rows": 0}
    keep_lines: list[str] = []
    if state["done"]:
        keep_lines = open(a.out / f"gx_{a.job}.jsonl").readlines()[: state["rows"]]
    sink = Sink(a.out, a.job, f"gx_{a.job}", lic, guard)
    for ln in keep_lines:  # resume: rows of the files that finished before a stop; a partial file is redone
        sink.f.write(ln)
    sink.rows = len(keep_lines)
    drop: Counter = Counter()
    import pyarrow.parquet as pq
    for fn in a.files:
        if fn in state["done"]:
            continue
        p = download(a.repo, fn, a.scratch)
        if a.inspect:
            inspect(p)
            return
        pf = pq.ParquetFile(p)
        per: Counter = Counter()
        for batch in pf.iter_batches(batch_size=8):
            for r in batch.to_pylist():
                if a.max_rows and sink.rows >= a.max_rows:
                    break
                res = parse(r)
                if isinstance(res, str):
                    drop[res] += 1
                    continue
                try:
                    im = open_img(r["image"])
                    im.load()
                except Exception:  # noqa: BLE001
                    drop["image_unreadable"] += 1
                    continue
                ph = phash_hex(_small(im))
                leak = guard.leaks(ph)
                if leak:
                    sink.drop["leak_" + leak] += 1
                    continue
                if ph not in per and sink.near_dup(ph):
                    drop["near_duplicate"] += 1
                    continue
                random.Random(ph).shuffle(res)
                saved = None
                for txt, x1000, y1000, task in res:
                    if per[ph] >= a.per_image:
                        drop["per_image_cap"] += 1
                        break
                    why = bad_text(txt)
                    if why:
                        drop[why] += 1
                        continue
                    if GESTURE.search(txt):
                        drop["other_gesture"] += 1
                        continue
                    if not (0 <= x1000 <= 1000 and 0 <= y1000 <= 1000):
                        drop["point_outside"] += 1
                        continue
                    if saved is None:
                        saved = sink.save_image(im, "|".join([a.job, ph]))
                    rel, w, h, sc = saved
                    x, y = x1000 / 1000 * w, y1000 / 1000 * h
                    plat = a.platform
                    if a.kind == "screenref":
                        plat = "linux" if "ubuntu" in task else "desktop"
                    c = {"instruction": txt, "box": [(x - 6) / sc, (y - 6) / sc, (x + 6) / sc, (y + 6) / sc], "inst_type": task or "instruction", "crowd": 0,
                         "text": "", "role": "", "point": True}
                    if sink.add(rid=f"gx_{a.job}:{ph}:{per[ph]}", rel=rel, w=w, h=h, scale=sc, c=c, platform=plat, app="", phash=ph,
                                split=split_of(f"{a.job}:{ph}")):
                        per[ph] += 1
        print(f"{fn.split('/')[-1][:40]}: rows {sink.rows} drops {dict(drop)}", flush=True)
        try:  # drop the shard from the page cache, then delete it (the laptop has little free RAM)
            if hasattr(os, "posix_fadvise"):
                fd = os.open(p, os.O_RDONLY)
                os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
                os.close(fd)
            os.remove(p)
        except OSError:
            pass
        sink.f.flush()
        state["done"].append(fn)
        state["rows"] = sink.rows
        state_p.write_text(json.dumps(state))
    card = sink.close({"note": "click points normalized to 1000; stored as 12 px boxes", "drops_pre_sink": dict(drop)})
    print(json.dumps({"rows": card["rows"], "dropped": card["dropped"], "pre": dict(drop)}))


def _small(im):
    s = im.copy()
    s.draft("RGB", (256, 256))
    return s.convert("RGB")


if __name__ == "__main__":
    main()

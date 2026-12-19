#!/usr/bin/env python3
"""OS-Atlas desktop_domain, Windows and Linux parts (OS-Copilot/OS-Atlas-data, Apache-2.0) -> grounding rows.

The screenshots sit in a split zip (Windows, 71 GB in four parts) or a zip (Linux, 3 GB); members are read one by one with range
requests through gx_common.RemoteConcat, so nothing big is downloaded. Annotations (windows_splited.json, linux_splited.json) give
accessibility-tree element names and normalised boxes. The same screenshot appears in several entries (different element subsets),
they are merged. The element name is the only label, so rows are kept only for short, widget-like names:
  dropped: "Class: ..." names, URLs, page titles (4 or more words, or a " - " title), anything over 60 characters, names that appear
  twice on one screenshot (ambiguous), boxes over 12 percent of the screen or thinner than 3 px, identifier-like names, and ghost
  elements (the pixels under the box are uniform: hidden, scrolled away or covered; the hand check found about 8 of 48 such rows).
Names that occur on at least 20 screenshots of the whole file (Close, Minimize, Back, Start, Task View, Extensions, ...) get a
higher sampling weight, which brings window controls, taskbar and toolbar icons in. The instruction is the name, either bare or
inside a short click phrase (chosen per row, seeded), the bare name is kept in `text`.
"""
from __future__ import annotations

import argparse
import io
import json
import random
import re
import sys
import zipfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gx_common import RemoteConcat, Sink, WEIGHTS, LeakGuard, bad_box, bucket, crowd_counts, download, drop_ambiguous, flat_box, open_img, pick, split_of  # noqa: E402

REPO = "OS-Copilot/OS-Atlas-data"
PARTS = {"windows": ["desktop_domain/windows_image_aa", "desktop_domain/windows_image_ab", "desktop_domain/windows_image_ac", "desktop_domain/windows_image_ad"],
         "linux": ["desktop_domain/linux_images.zip"]}
JSONS = {"windows": "desktop_domain/windows_splited.json", "linux": "desktop_domain/linux_splited.json"}
PHRASES = ["{}", "{}", "Click {}", "Click on {}", "Select {}", "Open {}", "Press {}"]
URLISH = re.compile(r"(https?://|www\.|\.com\b|\.org\b|\.net\b|^class:|^domnode|^\W*$|^[\d\W]+$)", re.I)


def clean_name(n: str) -> str | None:
    n = " ".join((n or "").split())
    if len(n) < 2 or len(n) > 60 or URLISH.search(n):
        return None
    if len(n.split()) >= 4 or " - " in n or " | " in n:
        return None
    if "automationid" in n.lower() or re.search(r"[a-z]{2}[A-Z][a-z]+[A-Z]", n) or n.lower().endswith((".desktop", ".json", ".png")):
        return None  # identifier-like names
    return n


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--job", default="gxosatlaswin")
    ap.add_argument("--platform", choices=["windows", "linux"], required=True)
    ap.add_argument("--scratch", type=Path, default=Path("/tmp/gx_scratch"))
    ap.add_argument("--target-rows", type=int, default=15000)
    ap.add_argument("--per-image", type=int, default=4)
    ap.add_argument("--workers", type=int, default=8)
    ap.add_argument("--max-images", type=int, default=0, help="stop after this many images (tests)")
    a = ap.parse_args()
    plat = a.platform
    data = json.load(open(download(REPO, JSONS[plat], a.scratch)))
    imgs: dict[str, dict[tuple, dict]] = {}
    freq: Counter = Counter()
    for e in data:
        d = imgs.setdefault(e["img_filename"], {})
        for el in e["elements"]:
            n = clean_name(el["instruction"])
            if n and len(el["bbox"]) == 4:
                d[tuple(round(v, 4) for v in el["bbox"]) + (n.lower(),)] = {"name": n, "bbox": el["bbox"], "role": el.get("data_type") or ""}
    for d in imgs.values():
        for n in {v["name"].lower() for v in d.values()}:
            freq[n] += 1
    del data
    names = sorted(imgs)
    random.Random(0).shuffle(names)
    sink = Sink(a.out, a.job, f"gx_osatlas_{plat}", "Apache-2.0", LeakGuard(a.root))
    sink.drop["json_images"] = len(names)

    zi = zipfile.ZipFile(RemoteConcat(REPO, PARTS[plat]))
    infos: dict[str, zipfile.ZipInfo] = {}
    for i in zi.infolist():
        infos.setdefault(i.filename, i)
    sink.drop["zip_images"] = len(infos)
    names = [n for n in names if n in infos]
    import threading
    local = threading.local()

    def fetch(name: str):
        try:
            z = getattr(local, "z", None)
            if z is None:
                z = local.z = zipfile.ZipFile(RemoteConcat(REPO, PARTS[plat]))
            with z.open(infos[name]) as f:
                return name, f.read()
        except Exception as ex:  # a failed member is skipped and counted
            return name, repr(ex)[:80]

    done = 0
    with ThreadPoolExecutor(a.workers) as ex:
        for lo in range(0, len(names), a.workers * 4):
            if sink.rows >= a.target_rows or (a.max_images and done >= a.max_images):
                break
            for name, raw in ex.map(fetch, names[lo:lo + a.workers * 4]):
                done += 1
                sink.drop["images_seen"] += 1
                if isinstance(raw, str):
                    sink.drop["read_error"] += 1
                    continue
                try:
                    im = open_img(raw)
                    im.load()
                except Exception:
                    sink.drop["decode_error"] += 1
                    continue
                w, h = im.size
                if min(w, h) < 700:
                    sink.drop["small_image"] += 1
                    continue
                els = list(imgs[name].values())
                boxes = [[v["bbox"][0] * w, v["bbox"][1] * h, v["bbox"][2] * w, v["bbox"][3] * h] for v in els]
                crowd = crowd_counts(boxes)
                cands = []
                for v, bx, cr in zip(els, boxes, crowd):
                    why = bad_box(bx, w, h)
                    if why:
                        sink.drop[why] += 1
                        continue
                    if (bx[2] - bx[0]) * (bx[3] - bx[1]) / (w * h) > 0.12:
                        sink.drop["large"] += 1
                        continue
                    if flat_box(im, bx):
                        sink.drop["ghost_flat"] += 1
                        continue
                    cands.append({"instruction": v["name"], "box": bx, "inst_type": "name", "crowd": cr, "text": v["name"], "role": v["role"]})
                cands, amb = drop_ambiguous(cands)
                sink.drop["ambiguous_text"] += amb
                if not cands:
                    continue
                ph, why = sink.image_ok(im)
                if why:
                    sink.drop[why] += 1
                    continue
                rng = random.Random(name)
                wts = [WEIGHTS[bucket((c["box"][2] - c["box"][0]) * (c["box"][3] - c["box"][1]) / (w * h))] * (1.6 if freq[c["text"].lower()] >= 20 else 1.0) * (1 + min(c["crowd"], 5) / 5)
                       for c in cands]
                chosen = pick(rng, cands, wts, a.per_image)
                rel, w2, h2, sc = sink.save_image(im, f"gxosa{plat}:{name}")
                for j, c in enumerate(chosen):
                    c = dict(c, instruction=rng.choice(PHRASES).format(c["text"]))
                    sink.add(rid=f"gx_osatlas_{plat}:{name[:40]}:{j}", rel=rel, w=w2, h=h2, scale=sc, c=c, platform=plat, app="", phash=ph, split=split_of(f"gxosa{plat}:{name}"))
            if done % 400 < a.workers * 4:
                print(f"images {done}: rows {sink.rows}", flush=True)
    print(json.dumps(sink.close({"per_image": a.per_image, "named_on_20_plus_images": sum(1 for v in freq.values() if v >= 20)}))[:1500])


if __name__ == "__main__":
    main()

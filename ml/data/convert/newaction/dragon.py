#!/usr/bin/env python3
"""DragOn (Hcompany/DragOn, Apache-2.0, ungated) -> ui_drag rows, a capped and balanced subset of the four domains.

Each train tar holds all images first and all task JSONs after them (not in the same order), so the job streams the first
--images images of a domain, finds the start of the tasks section by binary search on tar headers, streams that section
and keeps the tasks of the chosen images. The public eval folder (250 images per domain) becomes split=test and is never trained on.
Each task has start_bbox and end_bbox in image pixels: the call is ui_drag from the centre of the start box to the centre of the end box
(for `ordered` false, text highlight and cell selection, the order is arbitrary). The pages are renders, so platform is "unknown",
coord_space "image" and screen_per_pixel 1. Splits are by domain variant (slider), else by image, never by example.
"""
from __future__ import annotations

import argparse
import json
import random
import tarfile
from collections import defaultdict
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hf_http as H  # noqa: E402
from na_common import NaWriter, split_of  # noqa: E402
from common import DEFAULT_ROOT  # noqa: E402

REPO = "Hcompany/DragOn"
DOMAINS = ["text_highlight", "sheet", "slide_resize", "slider"]


def center(b):
    return (b[0] + b[2]) / 2, (b[1] + b[3]) / 2


def pick(tasks: list[dict], k: int, rnd: random.Random) -> list[dict]:
    """Up to k tasks of one image, spread over subtypes."""
    by = defaultdict(list)
    for t in tasks:
        by[t.get("subtype") or ""].append(t)
    out = []
    keys = sorted(by)
    while len(out) < k and any(by.values()):
        for s in keys:
            if by[s] and len(out) < k:
                out.append(by[s].pop(rnd.randrange(len(by[s]))))
    return out


def emit(w: NaWriter, root: Path, dom: str, iid: str, img_rel: str, size: tuple[int, int], tasks: list[dict], split: str | None, per_image: int, rnd) -> None:
    for j, t in enumerate(pick(tasks, per_image, rnd)):
        (sx, sy), (ex, ey) = center(t["start_bbox"]), center(t["end_bbox"])
        if (sx - ex) ** 2 + (sy - ey) ** 2 < 16:
            continue
        md = t.get("metadata") or {}
        grp = f"dragon:{dom}:{md.get('variant') or iid}"
        w.write({"id": f"dragon:{dom}:{iid}:{j}", "source": "dragon", "license": "Apache-2.0", "license_note": "H company DragOn; paper CC BY 4.0",
                 "experimental": False, "platform": "unknown", "app": "", "domain": dom, "task": "", "instruction": t["intent"],
                 "image": img_rel, "image_job": "nadrag", "width": size[0], "height": size[1], "origin_x": 0, "origin_y": 0,
                 "screen_per_pixel": 1.0, "coord_space": "image", "tool": "ui_drag",
                 "args": {"from_x": round(sx, 1), "from_y": round(sy, 1), "to_x": round(ex, 1), "to_y": round(ey, 1)},
                 "tags": [t.get("subtype") or dom], "flags": ["no_path", "no_duration", "box_centre_endpoints", "synthetic_render"] + ([] if t.get("ordered") else ["order_free"]),
                 "split": split or split_of(grp, 0.03), "traj": iid, "step": j,
                 "extra": {"start_bbox": t["start_bbox"], "end_bbox": t["end_bbox"], "subtype": t.get("subtype"), "ordered": t.get("ordered")}})


def main() -> None:
    from PIL import Image
    import io
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--images", type=int, default=5000, help="train images per domain")
    ap.add_argument("--per-image", type=int, default=4)
    ap.add_argument("--domains", default=",".join(DOMAINS))
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    root = a.root.expanduser()
    rnd = random.Random(a.seed)
    w = NaWriter(root / "processed/newaction/dragon_na.jsonl")
    xdir = root / "x/dragon"
    for dom in a.domains.split(","):
        # eval (test split)
        files = [s["rfilename"] for s in H.api(f"datasets/{REPO}")["siblings"] if s["rfilename"].startswith(f"eval/{dom}/")]
        for f in sorted(x for x in files if x.endswith(".json")):
            iid = Path(f).stem
            tasks = json.loads(H.get_bytes(H.resolve(REPO, f)))
            img = xdir / "eval" / dom / f"{iid}.jpg"
            img.parent.mkdir(parents=True, exist_ok=True)
            img.write_bytes(H.get_bytes(H.resolve(REPO, f"eval/{dom}/images/{iid}.jpg")))
            with Image.open(img) as im:
                size = im.size
            emit(w, root, dom, iid, str(img.relative_to(root)), size, tasks, "test", a.per_image, rnd)
        # train subset
        url = H.resolve(REPO, f"train/{dom}.tar")
        total = H.size_of(url)
        ids: dict[str, tuple[str, tuple[int, int]]] = {}
        for name, data in H.stream_tar_prefix(url, lambda n: n.endswith(".jpg") and "/images/" in n and "/._" not in n, a.images):
            iid = Path(name).stem
            p = xdir / "train" / dom / f"{iid}.jpg"
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(data)
            with Image.open(io.BytesIO(data)) as im:
                ids[iid] = (str(p.relative_to(root)), im.size)
        start = H.find_section_start(url, total, "/tasks/")
        print(dom, "images", len(ids), "tasks start", start, flush=True)
        found = 0
        with H.open_url(url, (start, None), timeout=600) as r:
            tf = tarfile.open(fileobj=r, mode="r|")
            for m in tf:
                if not m.isfile() or "/._" in m.name or not m.name.endswith(".json"):
                    continue
                iid = Path(m.name).stem
                if iid not in ids:
                    continue
                tasks = json.loads(tf.extractfile(m).read())
                rel, size = ids[iid]
                emit(w, root, dom, iid, rel, size, tasks, None, a.per_image, rnd)
                found += 1
                if found >= len(ids):
                    break
        print(dom, "images with tasks", found, flush=True)
    w.close()
    card = {"title": "DragOn new-action rows (subset)", "license": "Apache-2.0", **w.card()}
    (root / "processed/newaction/dragon_na.card.json").write_text(json.dumps(card, indent=1) + "\n")
    print(json.dumps(card["counts"].get("domain", {})))


if __name__ == "__main__":
    main()

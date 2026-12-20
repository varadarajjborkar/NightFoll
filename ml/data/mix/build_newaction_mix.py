#!/usr/bin/env python3
"""Build the new-action grounding mix (drag endpoints, scroll point, hover target) from the phase 1 rows. CPU only, no images are read.

  python3 -I build_newaction_mix.py --config newaction_mix_v1.json --out ~/nightfoll-data/mixes/newaction_v1

What the grounder learns (see docs/design/pointer-grounding.md): WHERE. One new-action row (one tool call, one screenshot) becomes
1 to 2 grounding rows in the usual grounder format (image, instruction, bbox, ...): the instruction carries the role of the point
("Start point of the drag: ...", "End point of the drag: ...", "Scroll area: ...", "Hover target: ...") and the bbox is the target
box (DragOn gives boxes) or a tolerance box centred on the labelled point, so the training target (the centre) is the real point
and the point-in-box eval is a tolerance check.

Steps (counts in manifest.json):
 1. load the rows of every source named in the config (T2T from the Mac copy), drop what cannot teach WHERE (see `why_out` in the config);
 2. quality: CJK text, instruction length, instruction fit (the text must describe the action), points inside the image, drags of at least
    `min_drag_px`, scroll amount not zero, dedupe;
 3. leak filter: phash within `leak_bits` (6, stricter than the converters' 4) of any eval hash (ScreenSpot-v2, ScreenSpot-Pro, UI-Vision, AgentNetBench,
    OSWorld-G, GUIrilla test, dev slices). The same check against the v2 grounder VAL rows (selection set), and for held-out rows against the v2 TRAIN rows;
 4. units: screenshots within `near_group_bits` of each other are one unit, an AgentNet app (or trajectory) is one unit, a trajectory is one unit; whole units
    go to test, val or train, never split;
 5. test and val sets drawn first by source quota (never trained on), then train tasks per (action, source, platform) quota in two tiers, stratified
    over domain and width, at most `max_per_image` tasks per screenshot. Tier 1 is the fallback run; tier 2 is added for the main run.
Outputs: ground_train.jsonl (tier field), ground_val.jsonl, ground_test.jsonl, tasks_train.jsonl, tasks_val.jsonl, tasks_test.jsonl (task level, for the planner
builder), files_<job>.txt (image lists), manifest.json.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "convert"))

CJK = re.compile(r"[\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uac00-\ud7af]")
POP16 = np.array([bin(i).count("1") for i in range(1 << 16)], dtype=np.uint8)


def ex(p: str) -> Path:
    return Path(p).expanduser()


def hex64(h: str | None) -> int | None:
    try:
        return int(h, 16) if h else None
    except ValueError:
        return None


def popcount(a: np.ndarray) -> np.ndarray:
    a = a.astype(np.uint64)
    return (POP16[(a & 0xFFFF).astype(np.intp)].astype(np.int16) + POP16[((a >> 16) & 0xFFFF).astype(np.intp)] + POP16[((a >> 32) & 0xFFFF).astype(np.intp)]
            + POP16[((a >> 48) & 0xFFFF).astype(np.intp)])


def near_any(hashes: np.ndarray, ref: np.ndarray, bits: int) -> np.ndarray:
    """Boolean per hash: within `bits` of any hash in ref."""
    out = np.zeros(len(hashes), dtype=bool)
    for e in ref:
        out |= popcount(hashes ^ np.uint64(e)) <= bits
    return out


def clean(s: str, limit: int) -> str:
    s = re.sub(r"\s+", " ", (s or "").replace("\t", " ")).strip()
    if len(s) > limit:
        cut = max(s.rfind(". ", 0, limit), s.rfind("; ", 0, limit))
        s = s[: cut + 1] if cut > 60 else s[:limit].rsplit(" ", 1)[0]
    return s


def to_px(r: dict, args_key_x: str, args_key_y: str, v=None):
    spp = r["screen_per_pixel"] or 1.0
    a = r["args"]
    return ((a[args_key_x] - r["origin_x"]) / spp, (a[args_key_y] - r["origin_y"]) / spp)


def load_rows(cfg: dict, drops: Counter) -> list[dict]:
    rows = []
    proc = ex(cfg["processed"])
    for name, sc in cfg["sources"].items():
        f = sc["file"]
        path = ex(cfg["t2t_root"]) / "processed/newaction/t2t_na.jsonl" if f == "@t2t" else proc / f
        if not path.exists():
            drops[f"{name}:file_missing"] += 1
            continue
        n = 0
        for l in open(path):
            r = json.loads(l)
            n += 1
            r["src"] = name
            if sc.get("split_platform") and r["platform"] in ("macos", "windows"):
                r["sp"] = f"{name}_{r['platform']}"
            else:
                r["sp"] = name
            if r["tool"] not in sc["tools"]:
                drops[f"{name}:out_of_scope_{'eval_only' if sc.get('eval_only') else 'source'}"] += 1
                continue
            r["restricted"] = bool(sc.get("restricted"))
            r["generated_instruction"] = bool(sc.get("generated_instruction"))
            rows.append(r)
    return rows


def prepare(r: dict, cfg: dict, drops: Counter) -> dict | None:
    """Quality and fit checks; returns the task record or None."""
    W, H = r["width"], r["height"]
    tool, a = r["tool"], r["args"]
    sc = cfg["sources"][r["src"]]
    if tool == "ui_scroll" and r["generated_instruction"]:
        d = "down" if a.get("dy", 0) > 0 else "up"
        ins = f"Scroll {d} the main content"
    else:
        ins = clean(r.get("instruction") or "", cfg["max_instruction_chars"])
    if len(ins) < 6:
        drops[f"{r['sp']}:no_instruction"] += 1
        return None
    if len(CJK.findall(ins)) / max(len(ins), 1) > cfg["max_cjk_frac"]:
        drops[f"{r['sp']}:cjk_text"] += 1
        return None
    fit = {"ui_drag": cfg["drag_fit"], "ui_scroll": cfg["scroll_fit"], "ui_move": cfg["hover_fit"]}[tool]
    if r["src"] in ("agentnet", "t2t", "webchain") and not r["generated_instruction"] and not re.search(fit, ins, re.I):
        if not (tool == "ui_move" and r["src"] == "agentnet"):  # AgentNet moves are named by the click they prepare
            drops[f"{r['sp']}:instruction_does_not_fit_{tool}"] += 1
            return None
    if r["src"] == "webchain" and tool == "ui_move" and not ins.lower().startswith("hover"):
        drops["webchain:hover_not_named"] += 1
        return None
    if r["src"] == "webchain" and tool == "ui_drag":
        ins = ins[:120]
    if ("(x=" in ins or "px" in ins.lower() and r["src"] == "molmoweb"):
        drops[f"{r['sp']}:coordinates_in_text"] += 1
        return None
    pts = {}
    if tool == "ui_drag":
        pts["drag_start"] = to_px(r, "from_x", "from_y")
        pts["drag_end"] = to_px(r, "to_x", "to_y")
        if math.dist(pts["drag_start"], pts["drag_end"]) < cfg["min_drag_px"]:
            drops[f"{r['sp']}:drag_too_short"] += 1
            return None
    elif tool == "ui_scroll":
        if "x" not in a:
            drops[f"{r['sp']}:scroll_without_point"] += 1
            return None
        pts["scroll"] = to_px(r, "x", "y")
        if not a.get("dy") and not a.get("dx"):
            return None
    else:
        pts["hover"] = to_px(r, "x", "y")
    for k, (x, y) in pts.items():
        if not (0 <= x <= W and 0 <= y <= H):
            drops[f"{r['sp']}:point_outside"] += 1
            return None
    boxes = {}
    ex_ = r.get("extra") or {}
    spp = r["screen_per_pixel"] or 1.0
    if r["src"] == "dragon" and ex_.get("start_bbox") and ex_.get("end_bbox"):
        for k, b in (("drag_start", ex_["start_bbox"]), ("drag_end", ex_["end_bbox"])):
            boxes[k] = [(b[0] - r["origin_x"]) / spp, (b[1] - r["origin_y"]) / spp, (b[2] - r["origin_x"]) / spp, (b[3] - r["origin_y"]) / spp]
    if r["src"] == "webchain" and tool == "ui_drag":
        pts.pop("drag_end")
    return {"tid": r["id"], "source": r["src"], "sp": r["sp"], "tool": tool, "args": a, "platform": r["platform"], "app": r.get("app", ""),
            "domain": r.get("domain", ""), "task": r.get("task", ""), "instruction": ins, "image": r["image"], "image_job": r["image_job"], "width": W, "height": H,
            "phash": r.get("phash"), "pts": pts, "boxes": boxes, "flags": r.get("flags", []), "restricted": r["restricted"], "generated_instruction": r["generated_instruction"],
            "traj": r.get("traj", ""), "src_split": r.get("split", "train"), "license": r.get("license", "")}


def window_box(pt, W, H, kind, cfg) -> list[float]:
    lo, frac = cfg["tol"][kind]
    t = max(lo, frac * max(W, H))
    x, y = pt
    hx = min(t, x, W - x)
    hy = min(t, y, H - y)
    hx, hy = max(hx, 1.0), max(hy, 1.0)
    return [x - hx, y - hy, x + hx, y + hy]


def ground_rows(t: dict, cfg: dict, split: str, tier: int) -> list[dict]:
    out = []
    W, H = t["width"], t["height"]
    for role, pt in t["pts"].items():
        kind = "drag" if role.startswith("drag") else role
        box = t["boxes"].get(role) or window_box(pt, W, H, kind, cfg)
        box = [max(0.0, box[0]), max(0.0, box[1]), min(float(W), box[2]), min(float(H), box[3])]
        ins = cfg["roles"][role] + t["instruction"]
        job = t["image_job"]
        out.append({
            "id": f"na:{t['tid']}#{role}", "image": f"{job}/{t['image']}", "image_job": job, "width": W, "height": H, "instruction": ins,
            "bbox": [round(v, 1) for v in box], "bbox_norm": [round(box[0] / W, 5), round(box[1] / H, 5), round(box[2] / W, 5), round(box[3] / H, 5)],
            "point": [round(pt[0], 1), round(pt[1], 1)], "role": role, "action": t["tool"], "platform": t["platform"] if t["platform"] != "unknown" else "web",
            "platform_raw": t["platform"], "app": t["app"], "source": f"na_{t['source']}", "mix_source": t["sp"], "license": t["license"], "restricted": t["restricted"],
            "split": split, "tier": tier, "phash": t["phash"], "flags": t["flags"], "task_id": t["tid"], "generated_instruction": t["generated_instruction"],
            "box_kind": "label_box" if t["boxes"].get(role) else "tolerance_box",
        })
    return out


class UF:
    def __init__(self):
        self.p = {}

    def find(self, x):
        self.p.setdefault(x, x)
        while self.p[x] != x:
            self.p[x] = self.p[self.p[x]]
            x = self.p[x]
        return x

    def union(self, a, b):
        ra, rb = self.find(a), self.find(b)
        if ra != rb:
            self.p[rb] = ra


def units_of(tasks: list[dict], bits: int, app_cap: int = 300) -> None:
    """Sets t['unit']: near-identical screenshots, trajectories and (small) apps are one unit."""
    uf = UF()
    app_n = Counter((t["sp"], t["app"]) for t in tasks if t["app"])
    buckets = defaultdict(list)
    for i, t in enumerate(tasks):
        h = hex64(t["phash"])
        t["_h"] = h
        uf.find(("t", i))
        if t["traj"]:
            uf.union(("t", i), ("traj", t["source"], t["traj"]))
        if t["app"] and app_n[(t["sp"], t["app"])] <= app_cap:
            uf.union(("t", i), ("app", t["sp"], t["app"]))
        if h is not None:
            uf.union(("t", i), ("h", h))
            for c in range(4):
                buckets[(c, (h >> (16 * c)) & 0xFFFF)].append(h)
    for key, hs in buckets.items():
        hs = sorted(set(hs))
        if len(hs) < 2 or len(hs) > 60:
            continue
        for i in range(len(hs)):
            for j in range(i + 1, len(hs)):
                if bin(hs[i] ^ hs[j]).count("1") <= bits:
                    uf.union(("h", hs[i]), ("h", hs[j]))
    for i, t in enumerate(tasks):
        t["unit"] = str(uf.find(("t", i)))


def stratified(pool: list[dict], n: int, rng: random.Random, max_per_image: int, key_extra=None) -> list[dict]:
    """Round-robin over (domain, width bucket) strata; at most max_per_image tasks per screenshot; dedupe on image and start point."""
    strata = defaultdict(list)
    for t in pool:
        strata[(t["domain"], t["width"] // 400)].append(t)
    for v in strata.values():
        rng.shuffle(v)
    keys = sorted(strata)
    rng.shuffle(keys)
    out, per_img, seen = [], Counter(), set()
    while len(out) < n and any(strata[k] for k in keys):
        for k in keys:
            while strata[k]:
                t = strata[k].pop()
                im = t["phash"] or t["image"]
                sig = (im, tuple(round(v / 6) for p in t["pts"].values() for v in p))
                if per_img[im] >= max_per_image or sig in seen:
                    continue
                per_img[im] += 1
                seen.add(sig)
                out.append(t)
                break
            if len(out) >= n:
                break
    return out


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    cfg = json.load(open(a.config))
    out = ex(a.out)
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(cfg["seed"])
    drops: Counter = Counter()
    man: dict = {"config": cfg, "drops": {}}

    raw = load_rows(cfg, drops)
    man["loaded"] = dict(Counter(r["sp"] for r in raw))
    tasks, noimg = [], 0
    t2t_root = ex(cfg["t2t_root"])
    for r in raw:
        t = prepare(r, cfg, drops)
        if t is None:
            continue
        if r["src"] == "t2t" and not (t2t_root / t["image"]).exists():
            drops["t2t:image_missing"] += 1
            continue
        if not t["phash"] and r["src"] == "t2t":
            from common import phash_file  # noqa: PLC0415
            t["phash"] = phash_file(t2t_root / t["image"])
        if not t["phash"]:
            drops[f"{t['sp']}:no_phash"] += 1
            continue
        tasks.append(t)
    man["after_quality"] = dict(Counter((t["sp"], t["tool"]) .__str__() for t in tasks))

    # leak filter
    ev = []
    for f in cfg["eval_hash_files"]:
        for l in open(ex(f)):
            h = hex64(json.loads(l).get("phash"))
            if h is not None:
                ev.append((h, json.loads(l).get("set", "?")))
    evh = np.array(sorted({h for h, _ in ev}), dtype=np.uint64)
    H = np.array([hex64(t["phash"]) for t in tasks], dtype=np.uint64)
    leak = near_any(H, evh, cfg["leak_bits"])
    leak4 = near_any(H, evh, 4)
    man["leak"] = {"eval_hashes": int(len(evh)), "bits": cfg["leak_bits"], "dropped_tasks": int(leak.sum()), "dropped_at_4_bits": int(leak4.sum()),
                   "per_source": dict(Counter(t["sp"] for t, l in zip(tasks, leak) if l))}
    tasks = [t for t, l in zip(tasks, leak) if not l]

    # near v2 val (selection set) and v2 train (held-out rows must not be in it)
    def hashes_of(p):
        return np.array(sorted({hex64(json.loads(l).get("phash")) for l in open(ex(p)) if hex64(json.loads(l).get("phash")) is not None}), dtype=np.uint64)

    v2val, v2train = hashes_of(cfg["v2_val"]), hashes_of(cfg["v2_train"])
    H = np.array([hex64(t["phash"]) for t in tasks], dtype=np.uint64)
    nv = near_any(H, v2val, 4)
    nt = near_any(H, v2train, 4)
    for t, a_, b_ in zip(tasks, nv, nt):
        t["near_v2val"], t["near_v2train"] = bool(a_), bool(b_)
    man["leak"]["near_v2_val_dropped"] = int(nv.sum())
    man["leak"]["near_v2_train_flagged"] = int(nt.sum())
    tasks = [t for t in tasks if not t["near_v2val"]]

    units_of(tasks, cfg["near_group_bits"])
    unit_n = Counter(t["unit"] for t in tasks)
    man["units"] = {"tasks": len(tasks), "units": len(unit_n), "largest": unit_n.most_common(3)}

    # held-out sets
    used_units: set[str] = set()
    sets: dict[str, list[dict]] = {"test": [], "val": []}
    for split in ("test", "val"):
        for tool, per_sp in cfg["eval_tasks"][split].items():
            for sp, q in per_sp.items():
                cand = [t for t in tasks if t["sp"] == sp and t["tool"] == tool and t["unit"] not in used_units and not t["near_v2train"] and unit_n[t["unit"]] <= 60]
                if sp == "dragon" and split == "test":
                    cand = [t for t in cand if t["src_split"] == "test"] or cand
                by_unit = defaultdict(list)
                for t in cand:
                    by_unit[t["unit"]].append(t)
                us = sorted(by_unit)
                rng.shuffle(us)
                got = []
                for u in us:
                    if len(got) >= q:
                        break
                    rng.shuffle(by_unit[u])
                    got.extend(by_unit[u][:3])
                    used_units.add(u)
                sets[split].extend(got[:q])
    for s in sets.values():
        for t in s:
            used_units.add(t["unit"])
    train_pool = [t for t in tasks if t["unit"] not in used_units]
    man["pool_after_holdout"] = dict(Counter((t["sp"], t["tool"]).__str__() for t in train_pool))

    # train, two tiers
    chosen: list[tuple[dict, int]] = []
    short = {}
    for tool, qs in cfg["quota_tasks"].items():
        if tool == "comment":
            continue
        for sp, (n1, n2) in qs.items():
            pool = [t for t in train_pool if t["sp"] == sp and t["tool"] == tool]
            mpi = cfg["max_per_image"].get(pool[0]["source"], cfg["max_per_image"]["default"]) if pool else 3
            pick = stratified(pool, n1 + n2, rng, mpi)
            if len(pick) < n1 + n2:
                short[f"{tool}|{sp}"] = {"wanted": n1 + n2, "got": len(pick), "pool": len(pool)}
            for i, t in enumerate(pick):
                chosen.append((t, 1 if i < n1 else 2))
    tr_rows, ev_rows = [], {"val": [], "test": []}
    for t, tier in chosen:
        tr_rows.extend(ground_rows(t, cfg, "train", tier))
    for split in ("val", "test"):
        for t in sets[split]:
            ev_rows[split].extend(ground_rows(t, cfg, split, 0))
    man["short_quota"] = short

    def wr(name, rows):
        with open(out / name, "w") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
        return hashlib.sha256((out / name).read_bytes()).hexdigest()

    sha = {}
    sha["ground_train.jsonl"] = wr("ground_train.jsonl", tr_rows)
    sha["ground_val.jsonl"] = wr("ground_val.jsonl", ev_rows["val"])
    sha["ground_test.jsonl"] = wr("ground_test.jsonl", ev_rows["test"])
    strip = lambda t, split, tier: {k: v for k, v in t.items() if not k.startswith("_")} | {"split": split, "tier": tier}  # noqa: E731
    sha["tasks_train.jsonl"] = wr("tasks_train.jsonl", [strip(t, "train", tier) for t, tier in chosen])
    sha["tasks_val.jsonl"] = wr("tasks_val.jsonl", [strip(t, "val", 0) for t in sets["val"]])
    sha["tasks_test.jsonl"] = wr("tasks_test.jsonl", [strip(t, "test", 0) for t in sets["test"]])
    man["sha256"] = sha

    # image lists per job
    by_job = defaultdict(set)
    for r in tr_rows + ev_rows["val"] + ev_rows["test"]:
        by_job[r["image_job"]].add(r["image"].split("/", 1)[1])
    for job, s in by_job.items():
        (out / f"files_{job}.txt").write_text("\n".join(sorted(s)) + "\n")
    man["images_per_job"] = {j: len(s) for j, s in sorted(by_job.items())}

    # summaries
    def summ(rows):
        d = {"rows": len(rows)}
        for k in ("action", "role", "source", "mix_source", "platform", "split"):
            d[f"by_{k}"] = dict(Counter(r[k] for r in rows).most_common())
        d["by_action_source_platform"] = dict(Counter(f"{r['action']}|{r['mix_source']}|{r['platform']}" for r in rows))
        d["restricted_rows"] = sum(r["restricted"] for r in rows)
        return d

    man["train"] = {"all": summ(tr_rows), "tier1": summ([r for r in tr_rows if r["tier"] == 1])}
    man["val"], man["test"] = summ(ev_rows["val"]), summ(ev_rows["test"])
    man["max_source_share_train"] = round(max(Counter(r["mix_source"] for r in tr_rows).values()) / max(len(tr_rows), 1), 3)
    man["drops"] = dict(drops)
    # self-checks
    tu = {t["unit"] for t, _ in chosen}
    eu = {t["unit"] for s in sets.values() for t in s}
    man["checks"] = {"train_eval_unit_overlap": len(tu & eu), "train_test_val_task_overlap": len({t["tid"] for t, _ in chosen} & {t["tid"] for s in sets.values() for t in s}),
                     "train_tasks": len(chosen)}
    (out / "manifest.json").write_text(json.dumps(man, indent=1, ensure_ascii=False, default=str) + "\n")
    print(json.dumps({"train_rows": len(tr_rows), "tier1": man["train"]["tier1"]["rows"], "val": len(ev_rows["val"]), "test": len(ev_rows["test"]), "checks": man["checks"],
                      "short": short, "max_source_share": man["max_source_share_train"]}, indent=1))
    return man


if __name__ == "__main__":
    main()

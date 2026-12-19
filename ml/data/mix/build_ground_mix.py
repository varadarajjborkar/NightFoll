#!/usr/bin/env python3
"""Build the grounder training mix v2 as a manifest (row files with ids, no images, nothing goes into git).

  python3 -I build_ground_mix.py --config ground_mix_v2.json --out ~/nightfoll-data/mixes/ground_v2 [--total 40000] [--seed 0]

Steps (each one counted in manifest.json):
 1. load every source file named in the config (rows keep their `image_job`, the Kaggle kernel output folder that holds the image);
 2. label-quality filter (simple, see quality_reason): box sanity, instruction sanity, instruction vs element text/role agreement;
 3. strict leak filter: phash within `leak_bits` (default 6, the converters used 4) of ANY hash of every eval set, also reported at 4 bits;
 4. screenshot groups: images whose phash is within 2 bits are one group, across sources, so a screenshot never sits in train and val;
 5. held-out validation split by group (at least `val_min_rows`, spread over the sources, same quality and leak filters);
 6. train rows balanced by source weight and, inside a source, by target size (share of a bucket proportional to sqrt of its pool count),
    at most `max_per_image` rows per screenshot;
 7. sources marked `experimental` (MolmoPoint) are filtered the same way but written to their own file and never enter train or val.
Outputs: train.jsonl, val.jsonl, experimental_<name>.jsonl, manifest.json (config, counts, drops, distributions, sha256 of the files).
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

ROLE_WORDS = {
    "button", "btn", "icon", "menu", "tab", "field", "link", "checkbox", "radio", "slider", "toggle", "dropdown", "textbox", "input",
    "list", "item", "option", "entry", "box", "bar", "image", "label", "text", "title", "close", "minimize", "maximize", "cell", "row",
    "column", "header", "tool", "toolbar", "search", "scroll", "arrow", "switch", "select", "combo", "press", "click", "open", "toggle",
}
CURSOR_RE = re.compile(r"\b(mouse|cursor|pointer)\b", re.I)
TOK_RE = re.compile(r"\w+", re.UNICODE)


def tokens(s: str) -> set[str]:
    return {t[:5] for t in TOK_RE.findall(s.lower()) if len(t) >= 2}


def size_bucket_of(row: dict, point_source: bool) -> str:
    if point_source:
        return "point"
    b = row.get("size_bucket")
    if b:
        return b
    x0, y0, x1, y1 = row["bbox_norm"]
    a = max(x1 - x0, 0) * max(y1 - y0, 0)
    return "tiny" if a < 0.001 else "small" if a < 0.01 else "medium" if a < 0.05 else "large"


def quality_reason(row: dict, check_text: bool, point_source: bool, drop_cursor: bool = False) -> str | None:
    """Return the drop reason or None. Kept deliberately simple: three groups of checks."""
    w, h = row.get("width", 0), row.get("height", 0)
    try:
        x0, y0, x1, y1 = row["bbox"]
    except (KeyError, ValueError, TypeError):
        return "box_missing"
    if not (w > 0 and h > 0):
        return "image_size_missing"
    bw, bh = x1 - x0, y1 - y0
    if bw <= 0 or bh <= 0:
        return "box_degenerate"
    if x0 < -2 or y0 < -2 or x1 > w + 2 or y1 > h + 2:
        return "box_outside"
    if bw < 3 or bh < 3:
        return "box_near_zero"
    area = bw * bh / (w * h)
    if not point_source:
        if area > 0.35:
            return "box_whole_window"
        if max(bw / bh, bh / bw) > 40:
            return "box_thin"
        if area < 2e-5:
            return "box_near_zero"
    ins = (row.get("instruction") or "").strip()
    letters = sum(1 for c in ins if c.isalpha() and not 0xE000 <= ord(c) <= 0xF8FF)
    cjk = any(0x3040 <= ord(c) <= 0x9FFF or 0xAC00 <= ord(c) <= 0xD7AF for c in ins)
    if len(ins) > 400 or letters < (1 if cjk else 2):
        return "instruction_unusable"
    if drop_cursor and CURSOR_RE.search(ins):
        return "instruction_cursor_phrasing"
    text = (row.get("text") or "").strip()
    if check_text and len(text) >= 3:
        it, tt = tokens(ins), tokens(text) | tokens(row.get("role") or "")
        if not (it & tt) and not (it & ROLE_WORDS) and ins.lower() != text.lower():
            return "text_disagrees"
    return None


def load_label_filter():
    """The grounding-zoom label filter (evals/grounding_zoom/label_filter.py), used here only to FLAG rows (see manifest)."""
    import importlib.util
    path = Path(__file__).resolve().parents[3] / "evals" / "grounding_zoom" / "label_filter.py"
    spec = importlib.util.spec_from_file_location("label_filter", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def popcount64(a: np.ndarray) -> np.ndarray:
    a = a - ((a >> np.uint64(1)) & np.uint64(0x5555555555555555))
    a = (a & np.uint64(0x3333333333333333)) + ((a >> np.uint64(2)) & np.uint64(0x3333333333333333))
    a = (a + (a >> np.uint64(4))) & np.uint64(0x0F0F0F0F0F0F0F0F)
    return (a * np.uint64(0x0101010101010101)) >> np.uint64(56)


def min_distance(hashes: list[str], ref: np.ndarray) -> dict[str, int]:
    """Smallest Hamming distance of each hash to the reference set (chunked, exact)."""
    uniq = sorted(set(hashes))
    arr = np.array([int(h, 16) for h in uniq], dtype=np.uint64)
    best = np.full(len(arr), 64, dtype=np.int64)
    for i in range(0, len(arr), 2000):
        x = arr[i:i + 2000, None] ^ ref[None, :]
        best[i:i + 2000] = popcount64(x).min(axis=1).astype(np.int64)
    return dict(zip(uniq, best.tolist()))


def load_eval_hashes(paths: list[str]) -> tuple[np.ndarray, Counter]:
    seen, per = set(), Counter()
    for p in paths:
        pp = Path(p).expanduser()
        if not pp.exists():
            sys.exit(f"eval hash file missing: {pp}")
        for line in open(pp):
            r = json.loads(line)
            h = r.get("phash")
            if h:
                seen.add(h)
                per[r.get("set") or r.get("source") or pp.name] += 1
    return np.array(sorted(int(h, 16) for h in seen), dtype=np.uint64), per


class DSU:
    def __init__(self) -> None:
        self.p: dict = {}

    def find(self, x):
        self.p.setdefault(x, x)
        while self.p[x] != x:
            self.p[x] = self.p[self.p[x]]
            x = self.p[x]
        return x

    def union(self, a, b) -> None:
        self.p[self.find(a)] = self.find(b)


def screenshot_groups(rows: list[dict], bits: int = 2) -> dict[tuple, str]:
    """Map (image_job, image) to a group id; phash within `bits` bits merges images (banding on four 16-bit parts)."""
    dsu = DSU()
    ph_of: dict[tuple, int] = {}
    for r in rows:
        ph_of[(r["image_job"], r["image"])] = int(r["phash"], 16)
    bands: list[dict[int, list]] = [defaultdict(list) for _ in range(4)]
    for k, v in ph_of.items():
        dsu.find(k)
        for b in range(4):
            bands[b][(v >> (16 * b)) & 0xFFFF].append(k)
    for b in range(4):
        for members in bands[b].values():
            if len(members) < 2 or len(members) > 400:
                continue
            for i in range(len(members)):
                for j in range(i + 1, len(members)):
                    if bin(ph_of[members[i]] ^ ph_of[members[j]]).count("1") <= bits:
                        dsu.union(members[i], members[j])
    return {k: str(dsu.find(k)) for k in ph_of}


def load_source(name: str, spec: dict, root: Path, a_no_ro: bool = False) -> list[dict]:
    rows = []
    for rel in spec["files"]:
        p = Path(rel).expanduser() if rel.startswith(("/", "~")) else root / rel
        if not p.exists():
            sys.exit(f"source file missing for {name}: {p}")
        for line in open(p):
            r = json.loads(line)
            if spec.get("platform") and r.get("platform") not in spec["platform"]:
                continue
            if a_no_ro and r.get("license") == "research-only":
                continue
            r["image_job"] = r.get("image_job") or spec["image_job"]
            r["mix_source"] = name
            if spec.get("inst_type") and not r.get("inst_type"):
                r["inst_type"] = spec["inst_type"]
            rows.append(r)
    return rows


def area_stats(rows: list[dict]) -> dict:
    n = len(rows) or 1
    c = Counter(r["_bucket"] for r in rows)
    u32 = sum(1 for r in rows if r["_bucket"] != "point" and max(r["bbox"][2] - r["bbox"][0], r["bbox"][3] - r["bbox"][1]) / max(r["width"], 1) * 1920 < 32)
    nonpoint = (len(rows) - c.get("point", 0)) or 1
    return {"rows": len(rows), "bucket_pct": {k: round(100 * v / n, 1) for k, v in sorted(c.items())},
            "above_2mp_pct": round(100 * sum(1 for r in rows if r["width"] * r["height"] > 2e6) / n, 2),
            "long_side_1536_pct": round(100 * sum(1 for r in rows if max(r["width"], r["height"]) >= 1536) / n, 1),
            "under32px_at_1080p_pct": round(100 * u32 / n, 1), "under32px_pct_of_non_point": round(100 * u32 / nonpoint, 1)}


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def sqrt_alloc(quota: int, pools: dict[str, int]) -> dict[str, int]:
    """Split `quota` over buckets proportional to sqrt(pool count), capped by each pool, leftovers spread again."""
    out = {b: 0 for b in pools}
    left = min(quota, sum(pools.values()))
    active = {b for b, c in pools.items() if c > 0}
    while left > 0 and active:
        tot = sum(math.sqrt(pools[b]) for b in active)
        spent = 0
        for b in sorted(active):
            give = min(int(left * math.sqrt(pools[b]) / tot), pools[b] - out[b])
            out[b] += give
            spent += give
        if spent == 0:
            for b in sorted(active, key=lambda b: -(pools[b] - out[b])):
                if left == 0:
                    break
                if out[b] < pools[b]:
                    out[b] += 1
                    left -= 1
            break
        left -= spent
        active = {b for b in active if out[b] < pools[b]}
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--total", type=int, default=0)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--no-research-only", action="store_true", help="leave out rows tagged license research-only (ScreenRef); use for anything that is published")
    a = ap.parse_args()
    cfg = json.loads(a.config.read_text())
    total = a.total or cfg["total_train"]
    root = Path(cfg["root"]).expanduser()
    rng = random.Random(a.seed)
    man: dict = {"config": cfg, "total_requested": total, "seed": a.seed, "sources": {}}
    ref, per_set = load_eval_hashes(cfg["eval_hash_files"])
    man["eval_hashes"] = {"unique": int(len(ref)), "per_set": dict(per_set)}

    lf = load_label_filter()
    pools: dict[str, list[dict]] = {}
    all_rows: list[dict] = []
    for name, spec in cfg["sources"].items():
        rows = load_source(name, spec, root, a.no_research_only)
        info = {"loaded": len(rows), "quality_drops": Counter(), "leak_drops_bits_%d" % cfg["leak_bits"]: 0, "leak_drops_bits_4": 0}
        point = bool(spec.get("point_source"))
        kept = []
        for r in rows:
            reason = quality_reason(r, bool(spec.get("check_text")), point, bool(spec.get("drop_cursor_phrasing")))
            if reason:
                info["quality_drops"][reason] += 1
                continue
            r["_bucket"] = size_bucket_of(r, point)
            # zoom-agent filter: flag only. Dropping needs "flagged AND the final grounder misses the row"; there are no
            # predictions yet, so rows stay and carry lf_flagged / lf_drop_if_miss, label_score "unscored".
            fl = lf.flags_for(r) if r.get("width") and r.get("height") else []
            r["lf_flags"] = fl
            r["lf_drop_if_miss"] = bool(fl) and lf.drop(fl, r)
            r["label_score"] = "unscored"
            kept.append(r)
        dist = min_distance([r["phash"] for r in kept], ref)
        clean = []
        for r in kept:
            d = dist[r["phash"]]
            if d <= 4:
                info["leak_drops_bits_4"] += 1
            if d <= cfg["leak_bits"]:
                info["leak_drops_bits_%d" % cfg["leak_bits"]] += 1
                continue
            clean.append(r)
        info["quality_drops"] = dict(info["quality_drops"])
        info["lf_flagged_after_quality"] = sum(1 for r in clean if r["lf_flags"])
        info["lf_drop_if_miss"] = sum(1 for r in clean if r["lf_drop_if_miss"])
        info["after_filters"] = len(clean)
        man["sources"][name] = info
        pools[name] = clean
        all_rows += clean

    groups = screenshot_groups(all_rows)
    for r in all_rows:
        r["_group"] = groups[(r["image_job"], r["image"])]

    # validation split by screenshot group, from the non-experimental sources, spread by source weight
    mix_sources = {n: s for n, s in cfg["sources"].items() if not s.get("experimental")}
    wsum = sum(s["weight"] for s in mix_sources.values())
    val_target = max(cfg["val_min_rows"], int(total * cfg["val_frac"]))
    val_groups: set[str] = set()
    val_rows: list[dict] = []
    for name, spec in mix_sources.items():
        want = max(int(val_target * spec["weight"] / wsum), cfg["val_min_per_source"])
        by_g: dict[str, list[dict]] = defaultdict(list)
        for r in pools[name]:
            by_g[r["_group"]].append(r)
        gl = sorted(by_g)
        rng.shuffle(gl)
        got = 0
        for g in gl:
            if got >= want:
                break
            if g in val_groups:
                continue
            take = by_g[g][: spec.get("max_per_image", cfg["max_per_image"])]
            val_groups.add(g)
            val_rows += take
            got += len(take)
    # groups chosen for val are removed from every source's pool (cross-source near duplicates included)
    train_pool = {n: [r for r in pools[n] if r["_group"] not in val_groups] for n in mix_sources}

    capped_pool: dict[str, list[dict]] = {}
    for name, spec in mix_sources.items():
        by_img: dict[tuple, list[dict]] = defaultdict(list)
        for r in train_pool[name]:
            by_img[(r["image_job"], r["image"])].append(r)
        capped = []
        for k in sorted(by_img):
            rs = by_img[k]
            rng.shuffle(rs)
            capped += rs[: spec.get("max_per_image", cfg["max_per_image"])]
        capped_pool[name] = capped
    # source quotas: proportional to weight, a source with a smaller pool gives its shortfall to the others (water filling)
    quotas = {n: 0 for n in mix_sources}
    open_src = set(mix_sources)
    left = total
    while left > 0 and open_src:
        ws = sum(mix_sources[n]["weight"] for n in open_src)
        gave = 0
        for n in sorted(open_src):
            give = min(int(left * mix_sources[n]["weight"] / ws), len(capped_pool[n]) - quotas[n])
            quotas[n] += give
            gave += give
        left -= gave
        open_src = {n for n in open_src if quotas[n] < len(capped_pool[n]) and mix_sources[n]["weight"] > 0}
        if gave == 0:
            break
    train: list[dict] = []
    for name, spec in mix_sources.items():
        quota = quotas[name]
        by_b: dict[str, list[dict]] = defaultdict(list)
        for r in capped_pool[name]:
            by_b[r["_bucket"]].append(r)
        alloc = sqrt_alloc(quota, {b: len(v) for b, v in by_b.items()})
        pick = []
        for b, n in alloc.items():
            rng.shuffle(by_b[b])
            pick += by_b[b][:n]
        man["sources"][name].update({"train_pool": len(capped_pool[name]), "weight_quota": int(round(total * spec["weight"] / wsum)),
                                     "train_quota": quota, "train_rows": len(pick), "train_bucket_alloc": alloc})
        train += pick
    rng.shuffle(train)
    rng.shuffle(val_rows)

    out = a.out.expanduser()
    out.mkdir(parents=True, exist_ok=True)

    def dump(rows: list[dict], path: Path, split: str) -> None:
        with open(path, "w") as f:
            for r in rows:
                o = {k: v for k, v in r.items() if not k.startswith("_")}
                o["split"] = split
                o["size_bucket"] = r["_bucket"]
                o["screenshot_group"] = r["_group"]
                o["megapixels"] = round(r["width"] * r["height"] / 1e6, 3)
                o["downscaled_hint"] = max(r["width"], r["height"]) >= 1536
                f.write(json.dumps(o, ensure_ascii=False) + "\n")

    dump(train, out / "train.jsonl", "train")
    dump(val_rows, out / "val.jsonl", "val")
    man["files"] = {}
    for name, spec in cfg["sources"].items():
        if spec.get("experimental"):
            rows = pools[name]
            dump(rows, out / f"experimental_{name}.jsonl", "train")
            man["files"][f"experimental_{name}.jsonl"] = {"rows": len(rows)}
    for fn in ["train.jsonl", "val.jsonl"] + [k for k in man["files"]]:
        man["files"].setdefault(fn, {})["sha256"] = sha256(out / fn)
    man["files"]["train.jsonl"]["rows"] = len(train)
    man["files"]["val.jsonl"]["rows"] = len(val_rows)

    def comp(rows: list[dict]) -> dict:
        return {"by_source": dict(Counter(r["mix_source"] for r in rows).most_common()),
                "by_platform": dict(Counter(r.get("platform") or "unknown" for r in rows).most_common()),
                "by_image_job": dict(Counter(r["image_job"] for r in rows).most_common()),
                "by_license": dict(Counter(r.get("license") or "unknown" for r in rows).most_common()),
                "images": len({(r["image_job"], r["image"]) for r in rows}),
                "size": area_stats(rows)}

    man["train"] = comp(train)
    man["val"] = comp(val_rows)
    man["train"]["size_by_source"] = {n: area_stats([r for r in train if r["mix_source"] == n]) for n in mix_sources}
    man["train"]["platform_by_size"] = {p: area_stats([r for r in train if (r.get("platform") or "unknown") == p]) for p in sorted({r.get("platform") or "unknown" for r in train})}
    man["overlap_train_val_groups"] = len({r["_group"] for r in train} & {r["_group"] for r in val_rows})
    man["overlap_train_val_images"] = len({(r["image_job"], r["image"]) for r in train} & {(r["image_job"], r["image"]) for r in val_rows})
    (out / "manifest.json").write_text(json.dumps(man, indent=1, ensure_ascii=False) + "\n")
    print(json.dumps({"train": len(train), "val": len(val_rows), "overlap_groups": man["overlap_train_val_groups"],
                      "by_source": man["train"]["by_source"], "platform": man["train"]["by_platform"]}, indent=1))


if __name__ == "__main__":
    main()

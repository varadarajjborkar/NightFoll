#!/usr/bin/env python3
"""Android share of the v3 session: planner rows and grounder rows for phone actions (small, tagged, droppable).

    ~/nightfoll-data/venvs/nahash/bin/python -I ml/data/mix/build_android_data.py \
        --ac ~/nightfoll-data/raw/androidcontrol --odyssey ~/nightfoll-data/processed/newaction/odyssey_na.jsonl \
        --out ~/nightfoll-data/datasets/android_na3 --exclude ~/nightfoll-data/datasets/ab/exclude_hashes.txt

Needs pyarrow, Pillow, imagehash (the nahash venv). Inputs: parquet shards of smolagents/android-control (repack of google-research/android_control, Apache-2.0 repo licence,
human-written step instructions; `train-*.parquet` feed training, `test-*.parquet` feed the held-out sets) and the GUI-Odyssey swipe rows of processed/newaction.

Output (OUT):
  planner_android/android_{train,val,eval}.jsonl   planner rows (android_train.jsonl = train plus val rows), platform android, tags synthetic | odyssey | androidcontrol (nf_train.nf_android)
  ground_android_{train,test}.jsonl                grounder rows (AndroidControl click steps: human step text, tap point, tolerance box), image "android/<file>.jpg", image_job android
  android.tar                                      the images of both files, arcnames android/<file>.jpg (extract in the grounder data root /workspace/gdata_na)
  manifest.json                                    counts, drops, sha256 of the files

Leak rule as for the other grounder sources: rows whose screenshot is within 6 bits (pHash) of any eval hash (ScreenSpot v2 and Pro, UI-Vision, OSWorld-G, AgentNetBench,
GUIrilla test, dev slices) are dropped, and train rows within 2 bits of a test row are dropped. Odyssey gives no grounder rows: its instruction is the whole task, not the target.
Plain taps are grounder rows only; planner rows are swipes, navigation, app opens, typing, long presses, volume and media (nf_train/nf_android.py).
"""
from __future__ import annotations

import argparse
import base64
import glob
import hashlib
import io
import json
import os
import random
import sys
import tarfile
from collections import Counter, defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "train"))

HALF_BOX = 36  # px half-width of the tolerance box around a tap (1080 px wide screens: about 17 dp)


def rd(p):
    return [json.loads(l) for l in open(os.path.expanduser(p)) if l.strip()]


def popcount(x: int) -> int:
    return bin(x).count("1")


def near_any(h: int, buckets: dict, bits: int) -> bool:
    for c in range(4):
        for g in buckets.get((c, (h >> (16 * c)) & 0xFFFF), ()):
            if popcount(h ^ g) <= bits:
                return True
    return False


def make_buckets(hashes) -> dict:
    b: dict = defaultdict(list)
    for h in hashes:
        for c in range(4):
            b[(c, (h >> (16 * c)) & 0xFFFF)].append(h)
    return b


def eval_hashes(paths) -> set[int]:
    out = set()
    for p in paths:
        p = os.path.expanduser(p)
        if os.path.exists(p):
            for r in rd(p):
                if r.get("phash"):
                    out.add(int(r["phash"], 16))
    return out


def read_episodes(shards: list[str], with_images: bool, max_clicks_per_episode: int, rng: random.Random):
    """Yield (episode dict, [(step, jpeg bytes, width, height)]) for every episode of the shards. Images only for click steps (capped per episode)."""
    import pyarrow.parquet as pq
    from PIL import Image

    for sh in shards:
        f = pq.ParquetFile(sh)
        for g in range(f.num_row_groups):
            t = f.read_row_group(g, columns=["episode_id", "goal", "actions", "step_instructions"]).to_pylist()
            shots = f.read_row_group(g, columns=["screenshots_b64"]).to_pylist() if with_images else None
            for k, ep in enumerate(t):
                clicks = []
                if with_images:
                    idxs = [i for i, a in enumerate(ep["actions"]) if a["action_type"] == "click" and a["x"] is not None and i < len(ep["step_instructions"]) and i < len(shots[k]["screenshots_b64"])]
                    rng.shuffle(idxs)
                    for i in sorted(idxs[:max_clicks_per_episode]):
                        im = Image.open(io.BytesIO(base64.b64decode(shots[k]["screenshots_b64"][i]))).convert("RGB")
                        buf = io.BytesIO()
                        im.save(buf, "JPEG", quality=88)
                        clicks.append((i, buf.getvalue(), im.width, im.height, im))
                yield ep, clicks


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--ac", required=True, help="folder with train-*.parquet and test-*.parquet")
    ap.add_argument("--odyssey", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--exclude", default="", help="sealed utterance hashes, one per line")
    ap.add_argument("--eval-hashes", nargs="*", default=["~/nightfoll-data/eval_hashes_ext.jsonl", "~/nightfoll-data/eval_hashes.jsonl", "~/nightfoll-data/guirilla_test_hashes.jsonl",
                                                         "~/nightfoll-data/eval_hashes_zoom.jsonl"])
    ap.add_argument("--max-clicks-per-episode", type=int, default=4)
    ap.add_argument("--max-ground-train", type=int, default=1200)
    ap.add_argument("--n-syn-train", type=int, default=450)
    ap.add_argument("--n-syn-eval", type=int, default=160)
    ap.add_argument("--n-syn-val", type=int, default=60)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)

    from nf_train.data_plan import utterance_hash
    from nf_train.nf_android import from_android_control, from_odyssey, split_episode, synthetic, to_planner_row  # noqa: F401
    from nf_train.nf_newaction import dumps

    out = os.path.expanduser(a.out)
    os.makedirs(os.path.join(out, "planner_android"), exist_ok=True)
    img_dir = os.path.join(out, "images")
    os.makedirs(img_dir, exist_ok=True)
    rng = random.Random(a.seed)
    excl = {l.strip() for l in open(os.path.expanduser(a.exclude)) if l.strip()} if a.exclude else set()
    forbidden = lambda u: utterance_hash(u) in excl  # noqa: E731
    man: dict = {"licence": {"androidcontrol": "Apache-2.0 (google-research/android_control repo; smolagents repack has no tag)", "odyssey": "CC-BY-4.0"}}

    train_shards = sorted(glob.glob(os.path.join(os.path.expanduser(a.ac), "train-*.parquet")))
    test_shards = sorted(glob.glob(os.path.join(os.path.expanduser(a.ac), "test-*.parquet")))
    assert train_shards and test_shards, "need train-*.parquet and test-*.parquet in --ac"
    man["shards"] = {"train": [os.path.basename(s) for s in train_shards], "test": [os.path.basename(s) for s in test_shards]}

    # ---------------------------------------------------------------- pass 1: episodes (text only), planner rows
    tr_eps = [ep for ep, _ in read_episodes(train_shards, False, 0, rng)]
    te_eps = [ep for ep, _ in read_episodes(test_shards, False, 0, rng)]
    ody = rd(a.odyssey)
    ev_syn = synthetic(a.n_syn_eval + a.n_syn_val, a.seed, "eval")
    ody_val = [e for e, _ in from_odyssey([r for r in ody if r["split"] == "val"], a.seed)]
    ac_te = [e for e, _ in from_android_control(te_eps, a.seed)]
    ev_utts = {e.utterance.casefold() for e in ev_syn + ody_val + ac_te}
    tr_syn = synthetic(a.n_syn_train + 100, a.seed, "train", exclude=ev_utts)
    ody_tr = [e for e, _ in from_odyssey([r for r in ody if r["split"] == "train"], a.seed, exclude=ev_utts)]
    ac_tr = [e for e, _ in from_android_control(tr_eps, a.seed, exclude=ev_utts)]
    rng.shuffle(ody_tr)
    ody_tr = ody_tr[:260]
    dropped = Counter()
    rows = []
    for e in tr_syn[: a.n_syn_train] + ody_tr + ac_tr:
        if forbidden(e.utterance):
            dropped["sealed_utterance"] += 1
            continue
        rows.append(to_planner_row(e, "train", "nightfoll-android"))
    val_rows = [to_planner_row(e, "val", "nightfoll-android") for e in ev_syn[: a.n_syn_val]]
    eval_rows = [to_planner_row(e, "test", "nightfoll-android") for e in ev_syn[a.n_syn_val :] + ody_val + ac_te if not forbidden(e.utterance)]
    ids = {r["id"] for r in rows}
    assert not ({r["id"] for r in eval_rows} & ids) and not ({r["id"] for r in val_rows} & ids), "eval rows leaked into train"
    tr_u = {r["messages"][0]["content"].casefold() for r in rows}
    assert not (tr_u & {r["messages"][0]["content"].casefold() for r in eval_rows + val_rows}), "eval utterance in train"
    # android_train.jsonl also carries the val rows (split "val"): the trainer reads the val split of every source file for the supervisor's dev rows
    for name, rs in (("android_train.jsonl", rows + val_rows), ("android_val.jsonl", val_rows), ("android_eval.jsonl", eval_rows)):
        with open(os.path.join(out, "planner_android", name), "w") as f:
            f.write(dumps(rs))
    man["planner"] = {"train": len(rows), "val": len(val_rows), "eval": len(eval_rows), "dropped": dict(dropped),
                      "train_by_tag": dict(Counter(r["tag"] for r in rows)), "train_by_category": dict(Counter(r["category"] for r in rows)),
                      "eval_by_tag": dict(Counter(r["tag"] for r in eval_rows)), "eval_by_category": dict(Counter(r["category"] for r in eval_rows)),
                      "train_by_tool": dict(Counter(c["name"] for r in rows for c in r["target"].get("calls", [])))}

    # ---------------------------------------------------------------- pass 2: grounder rows (click steps with images)
    import imagehash

    eh = eval_hashes(a.eval_hashes)
    eb = make_buckets(eh)
    man["eval_hashes"] = len(eh)
    gdrop = Counter()

    def ground_rows(shards, split, cap):
        got = []
        per_ep_rng = random.Random(f"{a.seed}:{split}")
        for ep, clicks in read_episodes(shards, True, a.max_clicks_per_episode, per_ep_rng):
            for i, jpg, w, h, im in clicks:
                act, ins = ep["actions"][i], (ep["step_instructions"][i] or "").strip()
                if not ins or len(ins) > 140 or not (0 <= act["x"] < w and 0 <= act["y"] < h):
                    gdrop["bad_row"] += 1
                    continue
                ph = int(str(imagehash.phash(im, hash_size=8)), 16)
                if near_any(ph, eb, 6):
                    gdrop["eval_leak_6bits"] += 1
                    continue
                name = f"ac_{ep['episode_id']}_{i}"
                x0, y0, x1, y1 = max(0, act["x"] - HALF_BOX), max(0, act["y"] - HALF_BOX), min(w, act["x"] + HALF_BOX), min(h, act["y"] + HALF_BOX)
                got.append({"id": f"androidcontrol:{ep['episode_id']}:{i}", "image": f"android/{name}.jpg", "image_job": "android", "instruction": ins, "bbox": [x0, y0, x1, y1],
                            "bbox_norm": [round(x0 / w, 5), round(y0 / h, 5), round(x1 / w, 5), round(y1 / h, 5)], "point": [act["x"], act["y"]], "width": w, "height": h,
                            "platform": "android", "app": "", "source": "androidcontrol", "mix_source": "androidcontrol", "mix_part": "android", "action": "click", "role": "",
                            "split": split, "task_id": f"ac:{ep['episode_id']}", "license": "Apache-2.0", "restricted": False, "phash": f"{ph:016x}", "_jpg": jpg})
        rng.shuffle(got)
        return got[:cap] if cap else got

    g_test = ground_rows(test_shards, "test", 0)
    g_train = ground_rows(train_shards, "train", a.max_ground_train)
    tb = make_buckets({int(r["phash"], 16) for r in g_test})
    keep = []
    for r in g_train:
        if near_any(int(r["phash"], 16), tb, 2):
            gdrop["train_near_test_2bits"] += 1
        else:
            keep.append(r)
    g_train = keep
    assert not ({r["task_id"] for r in g_train} & {r["task_id"] for r in g_test}), "episode in both train and test"
    tar_path = os.path.join(out, "android.tar")
    with tarfile.open(tar_path, "w") as tar:
        for r in g_train + g_test:
            jpg = r.pop("_jpg")
            p = os.path.join(img_dir, os.path.basename(r["image"]))
            with open(p, "wb") as f:
                f.write(jpg)
            ti = tarfile.TarInfo(r["image"])
            ti.size = len(jpg)
            ti.mtime = 0
            tar.addfile(ti, io.BytesIO(jpg))
    for name, rs in (("ground_android_train.jsonl", g_train), ("ground_android_test.jsonl", g_test)):
        with open(os.path.join(out, name), "w") as f:
            f.write("".join(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n" for r in rs))
    h = hashlib.sha256()
    with open(tar_path, "rb") as f:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
    man["ground"] = {"train": len(g_train), "test": len(g_test), "dropped": dict(gdrop), "images": len(g_train) + len(g_test), "tar_bytes": os.path.getsize(tar_path), "tar_sha256": h.hexdigest(),
                     "train_episodes": len({r["task_id"] for r in g_train}), "test_episodes": len({r["task_id"] for r in g_test}), "tolerance_half_box_px": HALF_BOX,
                     "note": "Odyssey gives no grounder rows (instruction is the whole task); long presses and typing are planner-only"}
    with open(os.path.join(out, "manifest.json"), "w") as f:
        json.dump(man, f, indent=1)
        f.write("\n")
    print(json.dumps(man, indent=1))
    return man


if __name__ == "__main__":
    main()

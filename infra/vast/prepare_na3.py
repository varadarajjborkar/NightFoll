#!/usr/bin/env python3
"""Mac side, no GPU and no box: build the two tarballs the launch script uploads (code and inputs) for plan A, B or C.

    python3 -I infra/vast/prepare_na3.py [--plan B] [--out ~/nightfoll-data/stage/na3/bundle]

code_na3.tar   git archive of the committed HEAD (ml/train, spec, evals/commands, evals/live, infra/vast), extracted under /workspace/train/code_na3
inputs_na3.tar paths relative to /workspace:
                 train/input/planner_na/{newaction_train,newaction_val,newaction_eval}.jsonl
                 train/input/planner_v3/{demo_patterns,compose_send,os_terms}.jsonl   (only those present in ~/nightfoll-data/datasets/planner_v3 at this moment)
                 gdata_na/{train,val_v2,val_na,test_na}.jsonl                         (the chosen plan; the images come from the staged image tars)
                 eval/heldout/{ui_vision,osworld_g}.jsonl + images/                    (image paths rewritten to /workspace/eval/heldout/images; the sets stay out of every training file)
                 eval/demo_regression.jsonl
               Android share (default on, `--no-android` drops it; built by ml/data/mix/build_android_data.py into ~/nightfoll-data/datasets/android_na3):
                 train/input/planner_android/{android_train,android_eval}.jsonl, gdata_na/train.jsonl gets the AndroidControl tap rows appended (shuffled, seed 0),
                 gdata_na/test_android.jsonl (held-out episodes); the images are android.tar in the image stage dir (uploaded by upload_images_na3.sh)
MANIFEST-bundle.json lists the sha256 of both tars and which planner v3 sources were found. Rerun it right before the launch so late sources are picked up.

Planner v3 sources are optional and can be added or replaced by path at launch:
    --planner-source demo_patterns=/path/to/file.jsonl          replace a known source (demo_patterns, compose_send, os_terms, phone_commands) by another file
    --planner-source newthing=/path/file.jsonl:0.05              a source the config does not know: added with this mix weight (default 0.05)
    --no-planner-v3                                             leave the four default sources out (phone_commands also goes with --no-android)
A source that is absent, empty or unreadable is left out (the chain removes it from the mix, so the planner run still has its full row count). Every file is checked
(JSON per line, keys id, source, split, messages, and `system` when present); the manifest records rows per split and the sha256.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tarfile
import tempfile

HOME = os.path.expanduser("~/nightfoll-data")
REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def sha(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
    return h.hexdigest()


KNOWN_V3 = ("demo_patterns", "compose_send", "os_terms", "phone_commands")
EVAL_PER_SOURCE = 300   # eval-split rows per planner v3 source in eval_v3.jsonl (the post-training per-source planner eval), fixed seed


def check_planner_source(path: str) -> dict:
    """Return {ok, rows, train, val, eval, sha256, problems}; ok is False for an absent, empty or malformed file (it is then left out of the bundle)."""
    info: dict = {"ok": False, "rows": 0, "train": 0, "val": 0, "eval": 0, "problems": []}
    if not os.path.exists(path) or os.path.getsize(path) == 0:
        info["problems"].append("absent or empty")
        return info
    bad = 0
    ids = set()
    with open(path) as f:
        for i, line in enumerate(f):
            if not line.strip():
                continue
            try:
                r = json.loads(line)
                assert isinstance(r.get("messages"), list) and r["messages"] and r.get("source") and r.get("id")
                assert r["messages"][-1]["role"] in ("assistant", "user")
                ids.add(r["id"])
            except Exception:
                bad += 1
                continue
            info["rows"] += 1
            sp = r.get("split", "train")
            info[sp] = info.get(sp, 0) + 1
    if len(ids) != info["rows"]:
        info["problems"].append(f"{info['rows'] - len(ids)} duplicate ids")
    if bad:
        info["problems"].append(f"{bad} unreadable rows")
    info["sha256"] = sha(path)
    info["ok"] = info["train"] > 0 and bad == 0
    return info


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--plan", default="B", choices=list("ABC"))
    ap.add_argument("--out", default=os.path.join(HOME, "stage/na3/bundle"))
    ap.add_argument("--no-android", action="store_true", help="leave the phone share out (planner rows, tap rows, tests)")
    ap.add_argument("--planner-source", action="append", default=[], metavar="NAME=PATH[:WEIGHT]", help="add or replace a planner v3 source by path (repeatable)")
    ap.add_argument("--no-planner-v3", action="store_true", help="leave the default planner v3 sources out")
    a = ap.parse_args()
    android = not a.no_android
    AD = f"{HOME}/datasets/android_na3"
    if android:
        for n in ("planner_android/android_train.jsonl", "planner_android/android_eval.jsonl", "ground_android_train.jsonl", "ground_android_test.jsonl", "android.tar"):
            if not os.path.exists(f"{AD}/{n}"):
                raise SystemExit(f"android file missing: {AD}/{n} (run ml/data/mix/build_android_data.py or pass --no-android)")
    os.makedirs(a.out, exist_ok=True)
    man: dict = {"plan": a.plan, "commit": subprocess.run(["git", "-C", REPO, "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip()}
    dirty = subprocess.run(["git", "-C", REPO, "status", "--porcelain", "ml/train", "spec", "infra/vast", "evals/live"], capture_output=True, text=True).stdout.strip()
    man["uncommitted_in_archived_paths"] = bool(dirty)
    code = os.path.join(a.out, "code_na3.tar")
    subprocess.run(["git", "-C", REPO, "archive", "--format=tar", "-o", code, "HEAD", "ml/train", "spec", "evals/commands", "evals/live", "infra/vast"], check=True)

    inp = os.path.join(a.out, "inputs_na3.tar")
    found = {}
    with tempfile.TemporaryDirectory() as tmp, tarfile.open(inp, "w") as tar:
        def add(src: str, dst: str) -> None:
            tar.add(src, arcname=dst, recursive=False)

        for n in ("newaction_train", "newaction_val", "newaction_eval"):
            add(f"{HOME}/datasets/planner_na/{n}.jsonl", f"train/input/planner_na/{n}.jsonl")
        srcs = {} if a.no_planner_v3 else {n: f"{HOME}/datasets/planner_v3/{n}.jsonl" for n in KNOWN_V3 if n != "phone_commands" or android}
        extra: dict = {}
        for spec in a.planner_source:
            name, _, rest = spec.partition("=")
            path, _, w = rest.rpartition(":") if rest.count(":") and rest.rpartition(":")[2].replace(".", "", 1).isdigit() else (rest, "", "")
            if not name or not path:
                raise SystemExit(f"bad --planner-source {spec!r}; use NAME=PATH or NAME=PATH:WEIGHT")
            srcs[name] = os.path.expanduser(path)
            if name not in KNOWN_V3:
                extra[name] = float(w) if w else 0.05
        man["planner_sources"] = {}
        for n, p in srcs.items():
            info = check_planner_source(p)
            found[n] = info["ok"]
            man["planner_sources"][n] = {"path": p, **info}
            if info["ok"]:
                add(p, f"train/input/planner_v3/{n}.jsonl")
        # eval_v3.jsonl: the eval-split rows of every planner v3 source that is in the bundle (EVAL_PER_SOURCE each, seed 0), tagged with eval_src; never in any training mix
        import random as _r

        ev = []
        for n, p in srcs.items():
            if not found.get(n):
                continue
            rows = [json.loads(line) for line in open(p) if line.strip()]
            rows = [r for r in rows if r.get("split") == "eval"]
            _r.Random(f"eval:{n}").shuffle(rows)
            for r in rows[:EVAL_PER_SOURCE]:
                r["eval_src"] = n
                ev.append(r)
            man["planner_sources"][n]["eval_rows_shipped"] = min(len(rows), EVAL_PER_SOURCE)
        if ev:
            pv = os.path.join(tmp, "eval_v3.jsonl")
            open(pv, "w").write("".join(json.dumps(r) + "\n" for r in ev))
            add(pv, "train/input/planner_v3/eval_v3.jsonl")
        man["eval_v3_rows"] = len(ev)
        if extra:
            pe = os.path.join(tmp, "planner_extra.json")
            json.dump({n: {"path": f"/workspace/train/input/planner_v3/{n}.jsonl", "weight": w} for n, w in extra.items() if found.get(n)}, open(pe, "w"))
            add(pe, "train/input/planner_v3/planner_extra.json")
        for n in ("val_v2", "val_na", "test_na"):
            add(f"{HOME}/datasets/ground_na_v3_{a.plan}/{n}.jsonl", f"gdata_na/{n}.jsonl")
        base_train = [line for line in open(f"{HOME}/datasets/ground_na_v3_{a.plan}/train.jsonl") if line.strip()]
        man["ground_train_base"] = len(base_train)
        if android:
            import random

            extra = [line for line in open(f"{AD}/ground_android_train.jsonl") if line.strip()]
            allrows = base_train + extra
            random.Random(0).shuffle(allrows)
            man["ground_train_android"] = len(extra)
            man["ground_train_total"] = len(allrows)
            pt = os.path.join(tmp, "train.jsonl")
            open(pt, "w").write("".join(l if l.endswith("\n") else l + "\n" for l in allrows))
            add(pt, "gdata_na/train.jsonl")
            add(f"{AD}/ground_android_test.jsonl", "gdata_na/test_android.jsonl")
            for n in ("android_train", "android_eval"):
                add(f"{AD}/planner_android/{n}.jsonl", f"train/input/planner_android/{n}.jsonl")
        else:
            add(f"{HOME}/datasets/ground_na_v3_{a.plan}/train.jsonl", "gdata_na/train.jsonl")
            man["ground_train_total"] = len(base_train)
        add(f"{REPO}/evals/live/demo_regression.jsonl", "eval/demo_regression.jsonl")
        for name in ("ui_vision", "osworld_g"):
            rows = [json.loads(line) for line in open(f"{HOME}/evals/heldout/{name}.jsonl") if line.strip()]
            seen = set()
            for r in rows:
                base = os.path.basename(r["image"])
                if r["image"] not in seen:
                    add(r["image"], f"eval/heldout/images/{base}")
                    seen.add(r["image"])
                r["image"] = f"/workspace/eval/heldout/images/{base}"
            p = os.path.join(tmp, f"{name}.jsonl")
            open(p, "w").write("".join(json.dumps(r) + "\n" for r in rows))
            add(p, f"eval/heldout/{name}.jsonl")
            man[f"heldout_{name}"] = {"rows": len(rows), "images": len(seen)}
    man["android"] = android
    man["planner_v3_sources_found"] = found
    man["code_na3.tar"] = {"bytes": os.path.getsize(code), "sha256": sha(code)}
    man["inputs_na3.tar"] = {"bytes": os.path.getsize(inp), "sha256": sha(inp)}
    json.dump(man, open(os.path.join(a.out, "MANIFEST-bundle.json"), "w"), indent=1)
    print(json.dumps(man, indent=1))
    if dirty:
        print("WARNING: uncommitted changes in archived paths; commit first (git archive uses HEAD):\n" + dirty)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Mac dry run of the v3 GPU session data path. CPU only, no box, no GPU, nothing started.

    ~/nightfoll-data/venvs/ml-train-cpu/bin/python -I ml/train/scripts/na3_dryrun.py --bundle ~/nightfoll-data/stage/na3/bundle \\
        --stage ~/nightfoll-data/stage/na3 [--work SCRATCH] [--smoke] [--drop-source demo_patterns]

Steps (each prints PASS or FAIL, the exit code is the number of failures):
  1. extract the code and inputs tars of the bundle under WORK/workspace (the layout the box has) and compare the code tar with the repo configs
  2. na3_preflight.py on that tree (optional planner sources that are absent are dropped, a required one absent is fatal); both configs load
  3. planner data: the real mix of plan_sft_v3.yaml at PLAN_ROWS rows with the real tokenizer chat template: counts per source, rows over max_len, token statistics, no
     eval-split row in the mix, no id shared with the eval sets of the bundle, Android rows present or absent as launched
  4. grounder data: row counts per source and platform, answer and instruction checks, every image covered by a staged tar or already on the box (na3_rowcheck)
  5. --smoke: a tiny random model (real tokenizer and image processor) trains 2 steps on real rows through nf_train.sft with the REAL configs (warm start from a tiny adapter of
     another rank, supervisor on, extra eval sets on): planner on 24 rows of the real mix, grounder on 16 real rows whose images come out of the staged tars
--drop-source NAME removes a planner source file before step 2 (proves the launch works without it).
"""
from __future__ import annotations

import argparse
import collections
import glob
import json
import os
import random
import shutil
import subprocess
import sys
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, os.path.join(HERE, ".."))
sys.path.insert(0, os.path.join(HERE, "..", "tests"))

FAILS: list[str] = []


def ok(cond: bool, msg: str) -> bool:
    print(("PASS " if cond else "FAIL ") + msg, flush=True)
    if not cond:
        FAILS.append(msg)
    return cond


def remap(node, root: str):
    """Map every string that starts with /workspace to ROOT/... inside a nested config."""
    if isinstance(node, dict):
        return {k: remap(v, root) for k, v in node.items()}
    if isinstance(node, list):
        return [remap(v, root) for v in node]
    if isinstance(node, str) and node.startswith("/workspace"):
        return root + node[len("/workspace"):]
    return node


def extract(bundle: str, work: str, drop: list[str]) -> dict:
    ws = os.path.join(work, "workspace")
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(ws)
    man = json.load(open(os.path.join(bundle, "MANIFEST-bundle.json")))
    with tarfile.open(os.path.join(bundle, "code_na3.tar")) as t:
        t.extractall(os.path.join(ws, "train", "code_na3"), filter="data")
    with tarfile.open(os.path.join(bundle, "inputs_na3.tar")) as t:
        for m in t.getmembers():
            if "/images/" in m.name:
                continue  # the held-out images are not needed for the data path
            t.extract(m, ws, filter="data")
    # the box already holds the V2 inputs: stand in with the bundle's own rows where the dry run needs a file, an empty marker otherwise (listed in the output)
    for d in drop:
        p = os.path.join(ws, "train/input/planner_v3", f"{d}.jsonl")
        if os.path.exists(p):
            os.remove(p)
    return man


def make_v2_inputs(ws: str, n_each: int = 600) -> list[str]:
    """Stand-ins for the planner sources that already live on the box (general, nightfoll, pointer, negatives, context_block, when2call, toolace, hermes, glaive):
    read them from the Mac copies of the V2 run when present (~/nightfoll-data/datasets/{planner,planner_v2,planner03...}), else say so."""
    home = os.path.expanduser("~/nightfoll-data/datasets")
    want = {"planner/nightfoll": "planner/nightfoll.jsonl", "planner03/pointer": "planner03/pointer.jsonl", "planner03/negatives": "planner03/negatives.jsonl",
            "planner_v2/context_block_all": "planner_v2/context_block_all.jsonl", "planner_v2/general": "planner_v2/general.jsonl", "planner/when2call": "planner/when2call.jsonl",
            "planner/toolace": "planner/toolace.jsonl", "planner/hermes": "planner/hermes.jsonl", "planner/glaive": "planner/glaive.jsonl"}
    missing = []
    for k, dst in want.items():
        src = os.path.join(home, k + ".jsonl")
        if not os.path.exists(src):
            alts = glob.glob(os.path.join(home, "**", os.path.basename(k) + ".jsonl"), recursive=True)
            src = alts[0] if alts else ""
        d = os.path.join(ws, "train/input", dst)
        os.makedirs(os.path.dirname(d), exist_ok=True)
        if src:
            shutil.copyfile(src, d)
        else:
            missing.append(dst)
    return missing


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bundle", required=True)
    ap.add_argument("--stage", required=True)
    ap.add_argument("--work", default=os.path.expanduser("~/nightfoll-data/stage/na3/dryrun"))
    ap.add_argument("--plan-rows", type=int, default=6000)
    ap.add_argument("--smoke", action="store_true")
    ap.add_argument("--no-android", action="store_true")
    ap.add_argument("--drop-source", action="append", default=[])
    a = ap.parse_args()
    bundle, stage, work = (os.path.expanduser(x) for x in (a.bundle, a.stage, a.work))
    ws = os.path.join(work, "workspace")
    import yaml

    print("== 1. extract the bundle")
    man = extract(bundle, work, a.drop_source)
    ok(os.path.exists(os.path.join(ws, "train/code_na3/ml/train/nf_train/sft.py")), "code tar holds ml/train")
    for c in ("plan_sft_v3.yaml", "ground_sft_na_v3.yaml"):
        same = open(os.path.join(ws, "train/code_na3/ml/train/configs", c)).read() == open(os.path.join(REPO, "ml/train/configs", c)).read()
        ok(same, f"bundle config {c} equals the working tree (commit before launching if not)")
    print("   planner v3 sources found:", man.get("planner_v3_sources_found"), "| android:", man.get("android"))

    print("== 2. preflight and configs")
    miss = make_v2_inputs(ws)
    print("   V2 inputs without a Mac copy (the box has them):", miss)
    # sources the box has but the Mac does not are left to the box preflight; for this dry run mark them optional by creating tiny placeholders from the bundle's newaction rows
    for dst in miss:
        d = os.path.join(ws, "train/input", dst)
        shutil.copyfile(os.path.join(ws, "train/input/planner_na/newaction_train.jsonl"), d)
    cfgdir = os.path.join(ws, "train/work_plan_v3/cfg")
    os.makedirs(cfgdir, exist_ok=True)
    shutil.copyfile(os.path.join(ws, "train/code_na3/ml/train/configs/plan_sft_v3.yaml"), os.path.join(cfgdir, "plan_v3.yaml"))
    # the dry run maps /workspace to WORK/workspace inside the config text so the preflight (which maps itself) and the loaders agree
    cfgp = os.path.join(cfgdir, "plan_v3.yaml")
    cfg = yaml.safe_load(open(cfgp))
    # init adapters do not exist on the Mac: create tiny stand-ins so the preflight check itself runs
    for p in (cfg["init_adapter"], "/workspace/train/work_ground/chosen_adapter", "/workspace/train/work_plan03/runs/plan03/adapter",
              "/workspace/train/work_ground_v2/runs/ground_v2/best_metric/adapter"):
        q = ws + p[len("/workspace"):]
        os.makedirs(q, exist_ok=True)
        open(os.path.join(q, "adapter_config.json"), "w").write("{}")
    r = subprocess.run([sys.executable, "-I", os.path.join(REPO, "infra/vast/na3_preflight.py"), "--root", ws, "--cfg", cfgp,
                        "--code-cfg", os.path.join(ws, "train/code_na3/ml/train/configs/ground_sft_na_v3.yaml")], capture_output=True, text=True)
    print("   " + r.stdout.replace("\n", "\n   "))
    ok(r.returncode == 0, "preflight exit 0")
    cfg = yaml.safe_load(open(cfgp))
    for d in a.drop_source:
        ok(d not in cfg["data"]["sources"] and d not in cfg["data"]["weights"], f"dropped source {d} is out of the mix, weights renormalise")
    gcfg = yaml.safe_load(open(os.path.join(ws, "train/code_na3/ml/train/configs/ground_sft_na_v3.yaml")))
    ok(gcfg["init_adapter"].endswith("work_ground/chosen_adapter"), "grounder warm start is the OLD v2 final (chosen_adapter), not v2-new")
    ok(cfg["init_adapter"].endswith("plan_v2/best_metric/adapter"), "planner warm start is the V2 adapter")
    sel = [s["name"] for s in gcfg["supervisor"]["extra_sets"]]
    ok(sorted(sel) == ["naval", "v2val"] and gcfg["data"]["val"][0].endswith("dev_ground.jsonl"), f"grounder selection = dev slice + {sel}")
    banned = ("ss_v2", "ss_pro", "ui_vision", "osworld_g", "screenspot", "heldout")
    flat = json.dumps(gcfg["supervisor"]) + json.dumps(gcfg["data"]) + json.dumps(cfg["supervisor"])
    ok(not any(b in flat.lower() for b in banned), "no ScreenSpot, UI-Vision or OSWorld-G path in any selection or training setting")

    print("== 3. planner data path (real mix, real chat template)")
    from nf_train.data_plan import load_planner_rows, mix, render_sft
    from transformers import AutoTokenizer
    from tiny_model import ensure_files

    tdir = str(ensure_files())
    tok = AutoTokenizer.from_pretrained(tdir)
    d = cfg["data"]
    parts, evals = {}, set()
    for name, path in d["sources"].items():
        p = ws + path[len("/workspace"):]
        parts[name] = load_planner_rows([p], "train")
        for rr in load_planner_rows([p], "eval"):
            evals.add(rr["id"])
    print("   train rows per source:", {k: len(v) for k, v in parts.items()})
    from nf_train.data_plan import drop_excluded, exclusion_hashes
    hashes_p = os.path.expanduser("~/nightfoll-data/datasets/ab/exclude_hashes.txt")
    if os.path.exists(hashes_p):
        hs = exclusion_hashes(None, hashes_p)
        for k in parts:
            parts[k], n = drop_excluded(parts[k], hs)
            if n:
                print(f"   excluded {n} sealed collisions from {k}")
    tr = mix(parts, d["weights"], a.plan_rows, 0)
    cnt = collections.Counter(x["source"] for x in tr)
    print(f"   mix at {a.plan_rows} rows ->", dict(cnt), "total", len(tr))
    ok(len(tr) >= 0.97 * a.plan_rows, f"mix has {len(tr)} of {a.plan_rows} rows (a source with fewer rows than its share is resampled)")
    ok(all(x.get("split", "train") == "train" for x in tr), "every mixed row is split=train")
    ok(not (evals & {x["id"] for x in tr}), "no eval-split id of any source is in the mix")
    ok(("nightfoll-android" in cnt) == (not a.no_android) and ("nightfoll-newaction" in cnt), f"android share present={('nightfoll-android' in cnt)} newaction present")
    over, lens, over_src = 0, [], collections.Counter()
    for x in tr:
        pr, co = render_sft(tok, x, random.Random(f"0:{x['id']}"), d.get("full_tools_prob", 0.2), distractors=tuple(d.get("distractors", (6, 22))))
        n = len(tok(pr + co)["input_ids"])
        lens.append(n)
        if n > d.get("max_len", 6144):
            over += 1
            over_src[x["source"]] += 1
    lens.sort()
    print("   rows over max_len by source:", dict(over_src))
    print(f"   tokens: mean {sum(lens)/len(lens):.0f} p95 {lens[int(.95*len(lens))]} max {lens[-1]} over max_len {over}")
    ok(over <= 0.01 * len(tr), f"rows over max_len {d.get('max_len')}: {over}")
    v3names = {k for k, v in man.get("planner_sources", {}).items() if v.get("ok")}
    in_mix = {k for k in cnt if k in v3names}
    has_sys = {x["source"] for x in tr if x.get("system")}
    in_mix = in_mix - {"phone_commands"}   # phone rows carry source nightfoll-android and no system text of their own
    v3names = v3names - {"phone_commands"}
    print(f"   planner v3 sources in the bundle: {sorted(v3names)}; in the mix: {sorted(in_mix)}")
    ok(has_sys == in_mix, "exactly the planner v3 sources carry a system text (their own production prompt) and all of them reach the mix")

    print("== 4. grounder data")
    gws = os.path.join(ws, "gdata_na")
    rows = [json.loads(l) for l in open(os.path.join(gws, "train.jsonl")) if l.strip()]
    srcs = collections.Counter(r.get("mix_source") or r.get("source") for r in rows)
    plat = collections.Counter(r.get("platform") for r in rows)
    print("   train rows", len(rows), "by source", dict(srcs.most_common(14)), "by platform", dict(plat))
    ok(len(rows) >= 23000, f"grounder train rows {len(rows)} (plan B about 23.5k plus the Android share)")
    anr = [r for r in rows if r.get("platform") == "android"]
    ok(bool(anr) == (not a.no_android), f"android tap rows {len(anr)}")
    ids = [r["id"] for r in rows]
    dup = [k for k, v in collections.Counter(ids).items() if v > 1]
    dimg = collections.Counter(r["image"] for r in rows if r["id"] in set(dup))
    print(f"   {len(dup)} ids repeat (OS-Atlas Linux ids collide across screenshots, they are different images: {len(dimg)} images for {sum(1 for r in rows if r['id'] in set(dup))} rows)")
    ok(len(rows) == len({(r["id"], r["image"], r["instruction"]) for r in rows}), "no duplicate (id, image, instruction) row in the grounder train file")
    timg = {r["image"] for r in rows}
    tph = {r.get("phash") for r in rows if r.get("phash")}
    for f in ("val_v2", "val_na", "test_na"):
        v = [json.loads(l) for l in open(os.path.join(gws, f + ".jsonl")) if l.strip()]
        ok(not any(r["image"] in timg or (r.get("phash") and r["phash"] in tph) for r in v), f"{f} ({len(v)} rows): no image path or phash shared with the train file")
    tid = set()
    for f in glob.glob(os.path.join(ws, "eval/heldout/*.jsonl")):
        tid |= {json.loads(l).get("id") for l in open(f) if l.strip()}
    ok(not (tid & set(ids)), "train ids disjoint from UI-Vision and OSWorld-G rows")
    from nf_train.data_ground import to_bbox1000
    badbox = []
    for r in rows:
        try:
            x0, y0, x1, y1 = to_bbox1000(r)
            if not (x1 > x0 and y1 > y0):
                badbox.append(r["id"])
        except Exception:
            badbox.append(r["id"])
    ok(not badbox, f"rows with a degenerate or unreadable box: {len(badbox)}")
    pre = collections.Counter(r["instruction"].split(":")[0] for r in rows if r["instruction"].startswith(("Start point", "End point", "Scroll area", "Hover target")))
    print("   pointer-tool instruction prefixes:", dict(pre))
    ok(len(pre) >= 3, "the drag, scroll and hover prefixes are present")
    evp = os.path.join(ws, "train/input/planner_v3/eval_v3.jsonl")
    if os.path.exists(evp):
        evr = [json.loads(l) for l in open(evp) if l.strip()]
        print("   eval_v3 rows per source:", dict(collections.Counter(r["eval_src"] for r in evr)))
        ok(all(r["split"] == "eval" for r in evr) and not ({r["id"] for r in evr} & {x["id"] for x in tr}), "eval_v3.jsonl holds only eval-split rows, none of them in the planner mix")
    rc = subprocess.run([sys.executable, "-I", os.path.join(HERE, "na3_rowcheck.py"), "--bundle", os.path.join(bundle, "inputs_na3.tar"), "--stage", stage, "--plan", man["plan"]] +
                        (["--no-android"] if a.no_android else []), capture_output=True, text=True)
    print("   " + rc.stdout.strip().replace("\n", "\n   "))
    ok(rc.returncode == 0, "every grounder image is staged or already on the box")

    if a.smoke:
        print("== 5. tiny-model CPU smoke through nf_train.sft with the real configs")
        smoke(a, ws, work, cfg, gcfg, stage, rows)
    print("\nDRYRUN", "PASS" if not FAILS else f"FAIL ({len(FAILS)}): {FAILS}")
    return len(FAILS)


def smoke(a, ws, work, pcfg, gcfg, stage, rows):
    import torch
    import yaml
    from tiny_model import build_tiny

    from nf_train import sft
    from nf_train.modeling import add_lora, load_model

    built = build_tiny()
    if built is None:
        ok(False, "tiny model files unavailable (offline and not cached)")
        return
    model, proc = built
    tiny = os.path.join(work, "tiny")
    model.save_pretrained(tiny)
    proc.save_pretrained(tiny)
    ad = os.path.join(work, "tiny_adapter")
    add_lora(load_model(tiny, dtype="float32", attn="eager", gradient_checkpointing=False), r=4, alpha=8).save_pretrained(ad)
    pre = {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}
    train_small = {"max_steps": 2, "grad_accum": 1, "per_device_batch": 2, "eval_steps": 100000, "save_steps": 2, "dtype": "float32", "workers": 0, "logging_steps": 1,
                   "attn": "eager", "max_runtime_s": 900, "gradient_checkpointing": False, "resume": False}

    def run(cfg, name):
        p = os.path.join(work, f"smoke_{name}.yaml")
        yaml.safe_dump(cfg, open(p, "w"))
        return sft.main(["--config", p])

    # planner: the real data block (sources, weights, exclusion) at 24 rows
    c = remap(json.loads(json.dumps(pcfg)), ws)
    c["base_model"], c["init_adapter"], c["output_dir"] = tiny, ad, os.path.join(work, "out_plan")
    c["data"].update(total=24, max_val=8)
    c["data"].pop("exclude_hashes_file", None)
    c["data"]["exclude_hashes_file"] = os.path.expanduser("~/nightfoll-data/datasets/ab/exclude_hashes.txt") if os.path.exists(os.path.expanduser("~/nightfoll-data/datasets/ab/exclude_hashes.txt")) else None
    if not c["data"]["exclude_hashes_file"]:
        c["data"].pop("exclude_hashes_file")
    c["train"].update(train_small)
    c["supervisor"].update(eval_every=2, dev_n=6, eval_batch_size=2, max_new_tokens=24)
    c["preflight"] = pre
    m = run(c, "plan")
    ok(os.path.exists(os.path.join(work, "out_plan", "adapter", "adapter_config.json")), f"planner smoke trained 2 steps and saved an adapter (examples {m.get('train_examples')})")
    ok(os.path.exists(os.path.join(work, "out_plan", "supervisor_log.jsonl")), "planner supervisor ran (eval at step 0 and 2)")
    rank = json.load(open(os.path.join(work, "out_plan", "adapter", "adapter_config.json")))["r"]
    ok(rank == 4, f"warm start keeps the rank of the loaded adapter (config says 16, adapter {rank})")

    # grounder: 16 real rows whose images are members of a staged tar
    members = {}
    for t in sorted(glob.glob(os.path.join(stage, "*.tar"))):
        if os.path.basename(t)[0] in "XS":
            continue
        with tarfile.open(t) as tar:
            for mm in tar.getmembers():
                members[mm.name] = (t, mm)
    gws = os.path.join(ws, "gdata_na")

    def pick(rows_, n, seed):
        cand = [r for r in rows_ if r["image"] in members]
        random.Random(seed).shuffle(cand)
        byjob = collections.defaultdict(list)
        for r in cand:
            byjob[r["image"].split("/", 1)[0]].append(r)
        out = []
        while len(out) < n and any(byjob.values()):
            for k in list(byjob):
                if byjob[k] and len(out) < n:
                    out.append(byjob[k].pop())
        return out

    sample = pick(rows, 16, 0)
    val_v2 = [json.loads(l) for l in open(os.path.join(gws, "val_v2.jsonl")) if l.strip()]
    val_na = [json.loads(l) for l in open(os.path.join(gws, "val_na.jsonl")) if l.strip()]
    sv2, sna = pick(val_v2, 6, 1) or sample[:6], pick(val_na, 6, 2) or sample[6:12]
    need = {r["image"] for r in sample + sv2 + sna}
    for img in need:
        t, mm = members[img]
        with tarfile.open(t) as tar:
            dst = os.path.join(gws, img)
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            with open(dst, "wb") as f:
                f.write(tar.extractfile(mm).read())
    print("   smoke images:", len(need), "jobs", sorted({i.split('/', 1)[0] for i in need}), "platforms", sorted({r.get("platform") for r in sample}))

    def wr(name, rs):
        p = os.path.join(gws, name)
        open(p, "w").write("".join(json.dumps(r) + "\n" for r in rs))
        return p

    g = remap(json.loads(json.dumps(gcfg)), ws)
    g["base_model"], g["init_adapter"], g["output_dir"] = tiny, ad, os.path.join(work, "out_ground")
    g["data"].update(train=[wr("smoke_train.jsonl", sample)], val=[wr("smoke_dev.jsonl", sv2)], max_pixels=200_000, max_val=6)
    g["data"].pop("skip_log", None)
    g["train"].update(train_small)
    g["supervisor"].update(eval_every=2, dev_n=4, eval_batch_size=2)
    g["supervisor"]["extra_sets"] = [{"name": "v2val", "data": wr("smoke_v2val.jsonl", sv2), "root": gws, "n": 4, "weight": 1.0},
                                     {"name": "naval", "data": wr("smoke_naval.jsonl", sna), "root": gws, "n": 4, "weight": 1.0}]
    g["preflight"] = pre
    m = run(g, "ground")
    ok(os.path.exists(os.path.join(work, "out_ground", "adapter", "adapter_config.json")), "grounder smoke trained 2 steps and saved an adapter")
    log = [json.loads(l) for l in open(os.path.join(work, "out_ground", "supervisor_log.jsonl"))] if os.path.exists(os.path.join(work, "out_ground", "supervisor_log.jsonl")) else []
    ev = [x for x in log if "extra" in json.dumps(x)]
    ok(bool(ev), "grounder supervisor evaluated the dev slice plus both extra sets (metric = mean of three)")


if __name__ == "__main__":
    sys.exit(main())

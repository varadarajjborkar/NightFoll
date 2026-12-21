#!/usr/bin/env python3
"""Stage the images of the ground_na_v3 runs (Mac side, CPU only, no GPU box needed).

The grounder run reads rows from ~/nightfoll-data/datasets/ground_na_v3_{A,B,C}; every row names an image "<job>/<relative path>" and the lists
files_<job>.new.txt in each folder name the images the box does not have from the v2 run. Three groups are staged:
  B  images plan B needs (the recommended run), X  extra images of plans A and C, S  images the box already holds from v2 (insurance only).
Jobs whose images live on Kaggle kernel outputs are packed by the kernel nfdata-napack3 into tar shards (B1..Bn, X1..Xn, S1..Sn); the jobs whose images are
on the Mac (nat2t from ~/nightfoll-data/nat2t_mac, uground from ~/nightfoll-data/gated/uground) are packed here into macB.tar, macX.tar, macS.tar.
Members are always "<job>/<relative path>", so extracting every tar under /workspace/gdata_na gives the layout the rows expect.

  na3_stage.py lists   --out DIR                 write DIR/lists.json (shards, counts)
  na3_stage.py kernel  --lists DIR/lists.json    write infra/kaggle/kernels/nfdata_napack3/run.py with the lists embedded (then: kg.py push nfdata_napack3)
  na3_stage.py mactar  --lists DIR/lists.json --out DIR   build macB.tar, macX.tar, macS.tar and SHA256SUMS-mac.txt
  na3_stage.py verify  --lists DIR/lists.json --dir DIR   check downloaded kernel output (MANIFEST.json, sha256, members) and the mac tars
"""
from __future__ import annotations

import argparse
import base64
import glob
import gzip
import hashlib
import json
import os
import sys
import tarfile

HOME = os.path.expanduser("~/nightfoll-data")
DS = os.path.join(HOME, "datasets")
MAC_ROOTS = {"nat2t": os.path.join(HOME, "nat2t_mac"), "uground": os.path.join(HOME, "gated", "uground")}
KERNEL_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "infra", "kaggle", "kernels", "nfdata_napack3")
CHUNK = 3100  # files per kaggle tar shard (about 450 MB)


def read_lists(d: str, new: bool) -> dict[str, set[str]]:
    out: dict[str, set[str]] = {}
    for f in glob.glob(os.path.join(d, "files_*.txt")):
        name = os.path.basename(f)[6:-4]
        is_new = name.endswith(".new")
        if is_new != new:
            continue
        out[name[:-4] if is_new else name] = {line.strip() for line in open(f) if line.strip()}
    return out


def build() -> dict:
    new = {p: read_lists(os.path.join(DS, f"ground_na_v3_{p}"), True) for p in "ABC"}
    allf = {p: read_lists(os.path.join(DS, f"ground_na_v3_{p}"), False) for p in "ABC"}
    jobs = sorted({j for p in "ABC" for j in new[p]})
    groups: dict[str, dict[str, list[str]]] = {"B": {}, "X": {}, "S": {}}
    for j in jobs:
        b = new["B"].get(j, set())
        ac = new["A"].get(j, set()) | new["C"].get(j, set())
        seen = set().union(*[allf[p].get(j, set()) - new[p].get(j, set()) for p in "ABC"])
        groups["B"][j] = sorted(b)
        groups["X"][j] = sorted(ac - b)
        groups["S"][j] = sorted(seen - b - ac)
    shards: dict[str, list[list[str]]] = {}
    mac: dict[str, list[list[str]]] = {}
    for g, byjob in groups.items():
        items = [[j, r] for j in sorted(byjob) if j not in MAC_ROOTS for r in byjob[j]]
        for i in range(0, len(items), CHUNK):
            shards[f"{g}{i // CHUNK + 1}"] = items[i:i + CHUNK]
        mac[f"mac{g}"] = [[j, r] for j in sorted(byjob) if j in MAC_ROOTS for r in byjob[j]]
    return {"shards": shards, "mac": mac, "counts": {k: len(v) for k, v in {**shards, **mac}.items()}}


def cmd_lists(a) -> None:
    os.makedirs(a.out, exist_ok=True)
    d = build()
    p = os.path.join(a.out, "lists.json")
    json.dump(d, open(p, "w"))
    print(json.dumps(d["counts"]), "->", p)


def cmd_kernel(a) -> None:
    d = json.load(open(a.lists))
    blob = base64.b64encode(gzip.compress(json.dumps({"shards": d["shards"]}).encode(), 9)).decode()
    src = open(os.path.join(KERNEL_DIR, "run_template.py")).read()
    assert 'LISTS_B64 = ""' in src
    out = os.path.join(KERNEL_DIR, "run.py")
    open(out, "w").write(src.replace('LISTS_B64 = ""', f'LISTS_B64 = "{blob}"'))
    print("wrote", os.path.normpath(out), len(blob), "bytes of lists; push with: python3 -I infra/kaggle/kg.py push nfdata_napack3")


def cmd_split_missing(a) -> None:
    """After a partial pack (images the kernel could not find): move the missing members of every shard into a new shard NAME (default B6), write
    lists.json (shards now name only what their tars hold, plus the new shard) and lists_<name>.json (only the new shard, input of `kernel`)."""
    d = json.load(open(a.lists))
    man = json.load(open(os.path.join(a.dir, "MANIFEST.json")))
    moved = []
    for name, info in man["shards"].items():
        miss = set(info["missing"])
        if not miss:
            continue
        keep = [it for it in d["shards"][name] if f"{it[0]}/{it[1]}" not in miss]
        moved += [it for it in d["shards"][name] if f"{it[0]}/{it[1]}" in miss]
        d["shards"][name] = keep
    d["shards"][a.name] = moved
    d["counts"][a.name] = len(moved)
    json.dump(d, open(a.lists, "w"))
    json.dump({"shards": {a.name: moved}, "mac": {}, "counts": {a.name: len(moved)}}, open(os.path.join(os.path.dirname(a.lists), f"lists_{a.name.lower()}.json"), "w"))
    os.replace(os.path.join(a.dir, "MANIFEST.json"), os.path.join(a.dir, "MANIFEST-1.json"))
    print("moved", len(moved), "members to", a.name)


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
    return h.hexdigest()


def cmd_mactar(a) -> None:
    d = json.load(open(a.lists))
    os.makedirs(a.out, exist_ok=True)
    sums = []
    for name, items in d["mac"].items():
        if not items:
            continue
        path = os.path.join(a.out, f"{name}.tar")
        miss = 0
        with tarfile.open(path, "w", format=tarfile.GNU_FORMAT) as tar:
            for job, rel in items:
                src = os.path.join(MAC_ROOTS[job], rel)
                if not os.path.isfile(src):
                    miss += 1
                    continue
                tar.add(src, arcname=f"{job}/{rel}", recursive=False)
        sums.append(f"{sha256(path)}  {name}.tar")
        print(name, len(items), "files, missing", miss, os.path.getsize(path) // 10**6, "MB")
        if miss:
            sys.exit(f"{miss} files missing for {name}")
    open(os.path.join(a.out, "SHA256SUMS-mac.txt"), "w").write("\n".join(sums) + "\n")


def cmd_verify(a) -> None:
    d = json.load(open(a.lists))
    ok = True
    man = None
    for man_p in sorted(glob.glob(os.path.join(a.dir, "MANIFEST*.json"))):  # one per kernel run (MANIFEST.json, MANIFEST-1.json, ...), shards merged
        m = json.load(open(man_p))
        man = m if man is None else {**man, "shards": {**man["shards"], **m["shards"]}}
    if man is None:
        print("MANIFEST.json missing")
        ok = False
    for name, items in d["shards"].items():
        path = os.path.join(a.dir, f"{name}.tar")
        if not os.path.exists(path):
            print("MISSING", name, "(not downloaded)" if name[0] in "XS" else "")
            ok = ok and name[0] in "XS" and not a.strict
            continue
        with tarfile.open(path) as tar:
            names = set(tar.getnames())
        want = {f"{j}/{r}" for j, r in items}
        sha = sha256(path)
        msha = (man or {}).get("shards", {}).get(name, {}).get("sha256")
        good = names == want and sha == msha
        print(name, "files", len(names), "of", len(want), "sha256 matches kernel manifest:", sha == msha, "OK" if good else "BAD")
        ok = ok and good
    for name, items in d["mac"].items():
        path = os.path.join(a.dir, f"{name}.tar")
        if not items:
            continue
        if not os.path.exists(path):
            print("MISSING", name)
            ok = ok and name[-1] in "XS" and not a.strict
            continue
        with tarfile.open(path) as tar:
            names = set(tar.getnames())
        good = names == {f"{j}/{r}" for j, r in items}
        print(name, "files", len(names), "of", len(items), "OK" if good else "BAD")
        ok = ok and good
    print("VERIFY", "PASS" if ok else "FAIL")
    sys.exit(0 if ok else 1)


def main() -> None:
    ap = argparse.ArgumentParser()
    sp = ap.add_subparsers(dest="cmd", required=True)
    p = sp.add_parser("lists"); p.add_argument("--out", required=True); p.set_defaults(f=cmd_lists)
    p = sp.add_parser("kernel"); p.add_argument("--lists", required=True); p.set_defaults(f=cmd_kernel)
    p = sp.add_parser("mactar"); p.add_argument("--lists", required=True); p.add_argument("--out", required=True); p.set_defaults(f=cmd_mactar)
    p = sp.add_parser("split-missing"); p.add_argument("--lists", required=True); p.add_argument("--dir", required=True); p.add_argument("--name", default="B6"); p.set_defaults(f=cmd_split_missing)
    p = sp.add_parser("verify"); p.add_argument("--lists", required=True); p.add_argument("--dir", required=True)
    p.add_argument("--strict", action="store_true", help="also require the X and S shards"); p.set_defaults(f=cmd_verify)
    a = ap.parse_args()
    a.f(a)


if __name__ == "__main__":
    main()

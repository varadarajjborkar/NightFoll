"""Kaggle CPU kernel nfdata-napack3: pack the image files of the ground_na_v3 runs from the attached nfdata-* kernel outputs into tar shards.

Written by ml/train/scripts/na3_stage.py kernel (it fills LISTS_B64 and saves the result as run.py next to this file).
LISTS_B64 is base64(gzip(json)) of {"shards": {"B1": [[job, rel], ...], ..., "X1": ..., "S1": ...}}: B = images the plan B run needs and the box
does not have, X = extra images of plans A and C, S = images the box already has from the v2 run (insurance, normally not downloaded).
Output (/kaggle/working/napack3): <shard>.tar with members "<job>/<rel>", MANIFEST.json (per shard count, bytes, sha256, missing files), job.log.
No credentials, no network.
"""
import base64
import glob
import gzip
import hashlib
import json
import os
import sys
import tarfile
import time

LISTS_B64 = ""
INP = os.environ.get("NF_INPUT", "/kaggle/input")  # NF_INPUT and NF_OUT only for a local dry run
OUT = os.environ.get("NF_OUT", "/kaggle/working/napack3")
t0 = time.time()
os.makedirs(OUT, exist_ok=True)
lists = json.loads(gzip.decompress(base64.b64decode(LISTS_B64)))["shards"]
jobs = sorted({j for v in lists.values() for j, _ in v})


def log(*a):
    print(f"[{time.time() - t0:6.0f}s]", *a, flush=True)


ALT = {"nadrag": ["naguidrag"]}  # the GUI-Drag rows carry image_job nadrag but their images are in the nfdata-naguidrag output


def find_root(job, probe):
    pats = [f"{INP}/{job}", f"{INP}/*/{job}", f"{INP}/*/*/{job}", f"{INP}/*/*/*/{job}"]
    cands = sorted({p for pat in pats for p in glob.glob(pat) if os.path.isdir(p)})
    hits = [p for p in cands if os.path.exists(os.path.join(p, probe))]
    return hits[0] if hits else None, cands


roots = {}   # job -> list of roots, a file is taken from the first root that has it
for job in jobs:
    probes = [r for v in lists.values() for j, r in v if j == job][:50]
    roots[job] = []
    for name in [job] + ALT.get(job, []):
        for probe in probes[:50]:
            root, cands = find_root(name, probe)
            if root:
                roots[job].append(root)
                break
        else:
            find_root(name, "x")
    log("root", job, roots[job])
if any(not v for v in roots.values()):
    log("NO ROOT for", [j for j, v in roots.items() if not v], "continuing, files of these jobs will be reported missing")


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 22), b""):
            h.update(b)
    return h.hexdigest()


manifest = {"shards": {}, "roots": roots, "ok": True}
for name, items in sorted(lists.items()):
    path = os.path.join(OUT, f"{name}.tar")
    miss, n, nbytes = [], 0, 0
    with tarfile.open(path, "w", format=tarfile.GNU_FORMAT) as tar:
        for job, rel in items:
            src = next((os.path.join(r, rel) for r in roots.get(job, []) if os.path.isfile(os.path.join(r, rel))), None)
            if not src:
                miss.append(f"{job}/{rel}")
                continue
            tar.add(src, arcname=f"{job}/{rel}", recursive=False)
            n += 1
            nbytes += os.path.getsize(src)
    # verify: the tar lists exactly the members expected minus the missing ones
    with tarfile.open(path) as tar:
        names = tar.getnames()
    want = {f"{j}/{r}" for j, r in items} - set(miss)
    ok = len(names) == len(set(names)) == len(want) and set(names) == want
    manifest["shards"][name] = {"expected": len(items), "files": n, "bytes": nbytes, "tar_bytes": os.path.getsize(path), "sha256": sha256(path),
                                "missing": miss, "members_match": ok}
    manifest["ok"] = manifest["ok"] and ok and not miss
    log("shard", name, "files", n, "of", len(items), "missing", len(miss), "tar MB", round(os.path.getsize(path) / 1e6), "members_match", ok)
manifest["seconds"] = round(time.time() - t0)
json.dump(manifest, open(os.path.join(OUT, "MANIFEST.json"), "w"), indent=1)
log("done ok =", manifest["ok"])
sys.exit(0)

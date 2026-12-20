"""Append sha256 entries for exported GGUF files to server/laptop/models.manifest.json (merge it from ws/model-host first).

    python export/add_to_manifest.py --manifest server/laptop/models.manifest.json out/nf-ground-Q4_K_M.gguf out/nf-ground-mmproj-f16.gguf

Entries for our own models carry "local": true and no repo/remote (the files are copied to C:\\nightfoll\\models by hand or scp,
not downloaded). Re-running replaces the entry of the same name.
"""

import argparse
import hashlib
import json
import os


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--manifest", required=True)
    ap.add_argument("files", nargs="+")
    a = ap.parse_args()
    with open(a.manifest) as f:
        m = json.load(f)
    names = {os.path.basename(p) for p in a.files}
    m["files"] = [e for e in m["files"] if e["name"] not in names]
    for p in a.files:
        m["files"].append({"name": os.path.basename(p), "size": os.path.getsize(p), "sha256": sha256(p), "local": True})
    with open(a.manifest, "w") as f:
        json.dump(m, f, indent=2)
        f.write("\n")
    print(f"updated {a.manifest}: {len(m['files'])} entries")


if __name__ == "__main__":
    main()

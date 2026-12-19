#!/usr/bin/env python3
"""Disk usage and download state per dataset on this host, as markdown (for ml/data/STATUS.md).

  python3 ml/data/status.py [--root ~/nightfoll-data] > host_status.md
Counts raw/<name>, x/<name> and processed/ separately. Never reads dataset contents.
"""
from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
from pathlib import Path

import yaml

GB = 1e9


def du(p: Path) -> int:
    t = 0
    for dp, _d, fs in os.walk(p):
        for f in fs:
            try:
                t += os.lstat(os.path.join(dp, f)).st_size
            except OSError:
                pass
    return t


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=Path("~/nightfoll-data").expanduser())
    a = ap.parse_args()
    root = a.root.expanduser()
    man = yaml.safe_load((Path(__file__).with_name("manifest.yaml")).read_text())
    host = "mac" if platform.system() == "Darwin" else "laptop"
    print(f"### {host} ({root})\n")
    print("| dataset | role | state | raw GB | extracted GB | expected download GB |")
    print("|---|---|---|---|---|---|")
    tot = 0
    for n, d in man["datasets"].items():
        if host not in d.get("hosts", []):
            continue
        st = root / "state" / f"{n}.json"
        state = json.loads(st.read_text()).get("status", "?") if st.exists() else "not started"
        r, x = du(root / "raw" / n), du(root / "x" / n)
        tot += r + x
        print(f"| {n} | {d['role']} | {state} | {r / GB:.2f} | {x / GB:.2f} | {d.get('expected_bytes', 0) / GB:.2f} |")
    extra = {"x/videocua_frames": root / "x/videocua_frames", "processed": root / "processed"}
    for k, p in extra.items():
        if p.exists():
            s = du(p)
            tot += s
            print(f"| ({k}) | derived | | | {s / GB:.2f} | |")
    free = shutil.disk_usage(root).free
    print(f"\nTotal under data root: {tot / GB:.1f} GB. Filesystem free: {free / GB:.0f} GB.")
    if host == "laptop" and os.path.exists("/mnt/c"):
        print(f"Windows C: free: {shutil.disk_usage('/mnt/c').free / GB:.0f} GB (reserve to keep: {man['budgets']['laptop']['min_c_free_gb']} GB).")


if __name__ == "__main__":
    main()

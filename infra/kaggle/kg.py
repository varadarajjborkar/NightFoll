#!/usr/bin/env python3
"""Kaggle helper for NightFoll training: code dataset, kernel push, status, collect, GPU-hour ledger.

    python3 infra/kaggle/kg.py code                       # (re)upload the private code dataset <user>/nightfoll-code
    python3 infra/kaggle/kg.py push probe [--tag NOTE]    # push infra/kaggle/kernels/probe as <user>/nightfoll-probe and run it
    python3 infra/kaggle/kg.py status probe               # one line
    python3 infra/kaggle/kg.py wait probe                 # poll until a terminal state (writes the ledger line)
    python3 infra/kaggle/kg.py collect probe              # download output to ~/nightfoll-data/kaggle/probe
    python3 infra/kaggle/kg.py ledger                     # GPU hours per account for the current week

Account: the default is ~/.kaggle (personal). The overflow account is used by exporting KAGGLE_CONFIG_DIR=~/.kaggle-college before the call; the
ledger records which config dir was used. Credentials are never read, copied or printed here: only the `kaggle` CLI touches them.
Kernels are private scripts; nothing secret goes into a kernel. Long jobs keep running on Kaggle's side with no Claude session alive:
`status` and `collect` can be run later by any session (the exact commands are logged in the project notes).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
DATA = Path(os.path.expanduser("~/nightfoll-data/kaggle"))
LEDGER = DATA / "ledger.jsonl"
CODE_SLUG = "nightfoll-code"
TERMINAL = ("COMPLETE", "ERROR", "CANCEL")  # KernelWorkerStatus.* values
CODE_PATHS = ["ml/train", "ml/autoresearch", "spec", "infra/kaggle", "evals/commands"]  # copied into the code dataset (no data, no secrets)
IGNORE = shutil.ignore_patterns("__pycache__", ".pytest_cache", "*.pyc", ".venv", "node_modules", "*.egg-info")


def kaggle(*args: str, check: bool = True) -> subprocess.CompletedProcess:
    r = subprocess.run(["kaggle", *args], capture_output=True, text=True)
    if check and r.returncode != 0:
        sys.exit(f"kaggle {' '.join(args)} failed ({r.returncode}):\n{r.stdout}\n{r.stderr}")
    return r


def username() -> str:
    cfg = Path(os.environ.get("KAGGLE_CONFIG_DIR", os.path.expanduser("~/.kaggle")))
    out = kaggle("config", "view").stdout  # prints "- username: NAME" and no secret
    m = re.search(r"username:\s*(\S+)", out)
    if not m:
        sys.exit(f"cannot read the Kaggle username from the CLI config in {cfg}")
    return m.group(1)


def account_label() -> str:
    d = os.environ.get("KAGGLE_CONFIG_DIR", "")
    return "college" if "college" in d else "personal"


def cmd_code(a) -> None:
    u = username()
    stage = DATA / "code-dataset"
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True)
    for p in CODE_PATHS:
        src = REPO / p
        if src.exists():
            shutil.copytree(src, stage / p, ignore=IGNORE)
    (stage / "dataset-metadata.json").write_text(json.dumps({"title": "nightfoll code", "id": f"{u}/{CODE_SLUG}", "licenses": [{"name": "CC0-1.0"}]}))
    exists = kaggle("datasets", "status", f"{u}/{CODE_SLUG}", check=False).returncode == 0
    if exists:
        r = kaggle("datasets", "version", "-p", str(stage), "-m", a.message or time.strftime("code %Y-%m-%d %H:%M"), "-r", "zip", "-q")
    else:
        r = kaggle("datasets", "create", "-p", str(stage), "-r", "zip", "-q")
    print(r.stdout.strip() or "ok", f"-> {u}/{CODE_SLUG} (private)")


def kernel_dir(name: str) -> Path:
    d = HERE / "kernels" / name
    if not d.is_dir():
        sys.exit(f"no kernel folder {d}")
    return d


def cmd_push(a) -> None:
    u = username()
    d = kernel_dir(a.kernel)
    meta = json.loads((d / "kernel-metadata.json").read_text())
    meta["id"] = f"{u}/{meta['id'].split('/')[-1]}"
    sub = lambda xs: [x.replace("USER/", f"{u}/", 1) if x.startswith("USER/") else x for x in xs]  # noqa: E731
    meta["dataset_sources"] = [f"{u}/{CODE_SLUG}"] + [s for s in sub(meta.get("dataset_sources", [])) if not s.endswith(f"/{CODE_SLUG}")]
    meta["kernel_sources"] = sub(meta.get("kernel_sources", []))
    work = DATA / "push" / a.kernel
    shutil.rmtree(work, ignore_errors=True)
    shutil.copytree(d, work)
    (work / "kernel-metadata.json").write_text(json.dumps(meta, indent=1))
    args = ["kernels", "push", "-p", str(work)]
    if a.timeout:
        args += ["-t", str(a.timeout)]
    r = kaggle(*args)
    print(r.stdout.strip())
    slug = meta["id"]
    DATA.mkdir(parents=True, exist_ok=True)
    with open(LEDGER, "a") as f:
        f.write(json.dumps({"event": "push", "kernel": slug, "account": account_label(), "machine": meta.get("machine_shape", ""), "ts": time.time(),
                            "tag": a.tag or ""}) + "\n")
    print(f"collect later:  kaggle kernels status {slug}\n                kaggle kernels output {slug} -p {DATA / a.kernel}")


def status_of(slug: str) -> str:
    out = kaggle("kernels", "status", slug, check=False)
    m = re.search(r"(?:KernelWorkerStatus\.)?(QUEUED|RUNNING|COMPLETE|ERROR|CANCEL\w*|NEW\w*)", out.stdout + out.stderr)
    return m.group(1) if m else (out.stdout + out.stderr).strip()[:200]


def cmd_status(a) -> None:
    print(status_of(f"{username()}/{meta_slug(a.kernel)}"))


def meta_slug(name: str) -> str:
    return json.loads((kernel_dir(name) / "kernel-metadata.json").read_text())["id"].split("/")[-1]


def cmd_wait(a) -> None:
    slug = f"{username()}/{meta_slug(a.kernel)}"
    t0 = time.time()
    while True:
        s = status_of(slug)
        print(time.strftime("%H:%M:%S"), s, flush=True)
        if any(s.startswith(t) for t in TERMINAL):
            break
        if a.max_min and time.time() - t0 > a.max_min * 60:
            print("wait limit reached; the kernel keeps running on Kaggle")
            return
        time.sleep(a.every)
    with open(LEDGER, "a") as f:
        f.write(json.dumps({"event": "end", "kernel": slug, "account": account_label(), "status": s, "ts": time.time()}) + "\n")


def cmd_collect(a) -> None:
    slug = f"{username()}/{meta_slug(a.kernel)}"
    out = DATA / a.kernel
    out.mkdir(parents=True, exist_ok=True)
    r = kaggle("kernels", "output", slug, "-p", str(out), "-o")
    print(r.stdout.strip(), f"\n-> {out}")


def cmd_ledger(a) -> None:
    if not LEDGER.exists():
        print("no ledger yet")
        return
    now = datetime.now(timezone.utc)
    week0 = (now - timedelta(days=now.weekday())).replace(hour=0, minute=0, second=0, microsecond=0).timestamp()
    pushes: dict[tuple[str, str], float] = {}
    hours: dict[str, float] = {}
    for line in LEDGER.read_text().splitlines():
        e = json.loads(line)
        k = (e["account"], e["kernel"])
        if e["event"] == "push":
            pushes[k] = e["ts"]
        elif e["event"] == "end" and k in pushes and e["ts"] >= week0:
            hours[e["account"]] = hours.get(e["account"], 0.0) + (e["ts"] - pushes.pop(k)) / 3600
    print("wall hours since push (upper bound; the kernel's own report has the exact figure):", json.dumps({k: round(v, 2) for k, v in hours.items()}))


def main() -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("code"); c.add_argument("-m", "--message", default=""); c.set_defaults(f=cmd_code)
    p = sub.add_parser("push"); p.add_argument("kernel"); p.add_argument("--timeout", type=int, default=0); p.add_argument("--tag", default=""); p.set_defaults(f=cmd_push)
    s = sub.add_parser("status"); s.add_argument("kernel"); s.set_defaults(f=cmd_status)
    w = sub.add_parser("wait"); w.add_argument("kernel"); w.add_argument("--every", type=int, default=60); w.add_argument("--max-min", type=int, default=0); w.set_defaults(f=cmd_wait)
    g = sub.add_parser("collect"); g.add_argument("kernel"); g.set_defaults(f=cmd_collect)
    l = sub.add_parser("ledger"); l.set_defaults(f=cmd_ledger)
    a = ap.parse_args()
    a.f(a)


if __name__ == "__main__":
    main()

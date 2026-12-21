#!/usr/bin/env python3
"""Box side (also run by the Mac dry run): fix the planner v3 config for the sources that exist, check the init adapters.

    python3 na3_preflight.py [--root /workspace] [--cfg PATH] [--code-cfg PATH]

--cfg is the working copy of plan_sft_v3.yaml (default ROOT/train/work_plan_v3/cfg/plan_v3.yaml); it is rewritten in place:
  - sources named in ROOT/train/input/planner_v3/planner_extra.json (added by `prepare_na3.py --planner-source`) are added with their weights;
  - an OPTIONAL source (demo_patterns, compose_send, os_terms, android and the extras) that is absent or empty is removed from `sources` and `weights`, so the mix keeps
    its full row count and the other sources rescale; a REQUIRED source (everything the V2 run already used, plus newaction) that is absent is fatal;
  - the init adapters of both configs must exist.
Paths in the config start with /workspace; with --root they are mapped under ROOT. Exit 0 = ok, 1 = fatal. Prints one `preflight:` line per fact.
"""
import argparse
import json
import os
import sys

import yaml

OPTIONAL = {"demo_patterns", "compose_send", "os_terms", "phone_commands", "android"}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default="/workspace")
    ap.add_argument("--cfg")
    ap.add_argument("--code-cfg")
    a = ap.parse_args(argv)
    R = a.root

    def m(p: str) -> str:
        return R + p[len("/workspace"):] if p.startswith("/workspace") and R != "/workspace" else p

    cfgp = a.cfg or f"{R}/train/work_plan_v3/cfg/plan_v3.yaml"
    c = yaml.safe_load(open(cfgp))
    d = c["data"]
    optional = set(OPTIONAL)
    extra_p = f"{R}/train/input/planner_v3/planner_extra.json"
    if os.path.exists(extra_p):
        for k, v in json.load(open(extra_p)).items():
            d["sources"][k] = v["path"]
            d["weights"][k] = v["weight"]
            optional.add(k)
            print("preflight: extra planner source", k, "weight", v["weight"])
    fatal, dropped = [], []
    for k, p in list(d["sources"].items()):
        q = m(p)
        if os.path.exists(q) and os.path.getsize(q) > 0:
            print(f"preflight: planner source {k}: {sum(1 for _ in open(q))} rows")
            continue
        if k in optional:
            del d["sources"][k]
            d["weights"].pop(k, None)
            dropped.append(k)
        else:
            fatal.append(k)
    print("preflight: optional planner sources dropped from the mix:", dropped)
    wsum = sum(d["weights"].values())
    print("preflight: planner weights", {k: round(v / wsum, 3) for k, v in d["weights"].items()})
    yaml.safe_dump(c, open(cfgp, "w"), sort_keys=False, width=200)
    gp = a.code_cfg or f"{R}/train/code_na3/ml/train/configs/ground_sft_na_v3.yaml"
    g = yaml.safe_load(open(gp))
    for name, p in (("planner init", c["init_adapter"]), ("grounder init", g["init_adapter"]), ("W", "/workspace/train/work_plan03/runs/plan03/adapter"),
                    ("v2-new", "/workspace/train/work_ground_v2/runs/ground_v2/best_metric/adapter")):
        ok = os.path.exists(m(p)) and os.path.exists(m(p) + "/adapter_config.json") if "init" in name else os.path.exists(m(p))
        print(f"preflight: {name} adapter {p}", "ok" if ok else "MISSING")
        if not ok and "init" in name:
            fatal.append(p)
    if fatal:
        print("preflight FATAL, missing required inputs:", fatal)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

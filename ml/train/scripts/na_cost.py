#!/usr/bin/env python3
"""GPU hours and dollars of the serial new-action session (planner v3, then grounder na_v3) on the A100 SXM4 40 GB.

    python3 na_cost.py [--rate 0.737] [--credit 13.5]

Inputs are the measured speeds of the project notes: grounder 6.5 s a step of 8 samples (0.8125 s a sample, 1 MP; session 13 measured 0.60 s a sample at 2 MP with
five evals included, used as the optimistic column), planner 1,767 tok/s with 2,208 tokens a row (V2: 9.7 M tokens over 4,392 rows), evaluations about 0.8 s a row at 2 MP
(6 minutes for 450 rows, 12 minutes for 900 planner rows), ScreenSpot-v2 11 min, ScreenSpot-Pro 17 min, model load 1.5 minutes per stage. Plans are (planner rows,
grounder samples, evaluation set). The table is what the project notes quotes; change the plans below, not the arithmetic.
"""
from __future__ import annotations

import argparse

PLANS = {
    # name: planner rows, grounder samples, final grounder evals (set names), optional baselines on (True/False)
    "A full": dict(plan_rows=7500, ground_samples=37400, finals=("dev", "natest", "uiv", "osg", "ssv2", "sspro"), baselines=True),
    "B recommended": dict(plan_rows=6000, ground_samples=23500, finals=("dev", "natest", "uiv", "osg", "ssv2"), baselines=True),
    "C fallback": dict(plan_rows=3500, ground_samples=9600, finals=("natest", "uiv", "osg"), baselines=False),
}
EVAL_MIN = {"dev": 4.0, "natest": 10.0, "uiv": 10.0, "osg": 6.5, "ssv2": 11.0, "sspro": 17.0}
BASE_MIN = {"natest": 10.0, "uiv": 10.0, "osg": 6.5}


def hours(p: dict, s_per_sample: float, tok_per_s: float = 1767.0, tok_per_row: float = 2208.0) -> dict[str, float]:
    plan_train = p["plan_rows"] * tok_per_row / tok_per_s / 3600
    plan_evals = (7 * (240 * 0.8 + 60) / 3600) + (903 * 0.8 + 545 * 0.8 + 120) / 3600 + (2 * 545 * 0.8 / 3600 if p["baselines"] else 0)
    gtrain = p["ground_samples"] * s_per_sample / 3600
    n_sup = p["ground_samples"] / 16 / 375 + 1
    gsup = n_sup * (390 * 0.8 + 60) / 3600
    gfinal = sum(EVAL_MIN[k] for k in p["finals"]) / 60
    gbase = sum(BASE_MIN[k] for k in BASE_MIN) / 60 if p["baselines"] else 0.0
    stages = 3 + len(p["finals"]) + (3 if p["baselines"] else 0) + 6
    load = stages * 1.5 / 60
    other = 0.3  # start up, adapter and data checks, copy of results (images are staged while the planner trains)
    return {"planner train": plan_train, "planner evals": plan_evals, "grounder train": gtrain, "grounder supervisor evals": gsup, "grounder final evals": gfinal,
            "baseline evals": gbase, "model loads": load, "other": other}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rate", type=float, default=0.737)
    ap.add_argument("--credit", type=float, default=13.5)
    ap.add_argument("--contingency", type=float, default=0.10)
    a = ap.parse_args()
    print("| plan | planner rows | grounder samples | hours (0.60 s a sample) | hours (0.81 s a sample) | dollars (0.60) | dollars (0.81, +10%) | credit left at 0.81 | vs floor $1 |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for name, p in PLANS.items():
        lo = sum(hours(p, 0.60).values())
        hi = sum(hours(p, 0.8125).values())
        d_lo, d_hi = lo * a.rate, hi * a.rate * (1 + a.contingency)
        left = a.credit - d_hi
        print(f"| {name} | {p['plan_rows']} | {p['ground_samples']} | {lo:.1f} | {hi:.1f} | {d_lo:.2f} | {d_hi:.2f} | {left:.2f} | {'ok' if left >= 1.0 else 'needs the one $5 top-up'} |")
    print()
    for name, p in PLANS.items():
        h = hours(p, 0.8125)
        print(name, {k: round(v, 2) for k, v in h.items()})


if __name__ == "__main__":
    main()

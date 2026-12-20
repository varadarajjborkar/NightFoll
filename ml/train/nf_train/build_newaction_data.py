"""Planner rows for the new-action tool choices (ui_drag, ui_move, ui_scroll with a target, modifier and hold clicks, key holds).

    python -m nf_train.build_newaction_data --tasks ~/nightfoll-data/mixes/newaction_v1 --out ~/nightfoll-data/datasets/planner_na \
        --exclude ~/nightfoll-data/datasets/ab/exclude_hashes.txt

Writes newaction_train.jsonl (rows carry `tier`: 1 is the fallback run, 2 is added for the main run; `tag` real or synthetic), newaction_val.jsonl (for the
planner supervisor, held-out wording and targets), newaction_eval.jsonl (final tool-choice test: held-out vocabulary and wording from the generators plus real
instructions from the held-out test tasks) and manifest.json. Eval utterances never occur in train, and nothing is built from a sealed-suite utterance.
"""

from __future__ import annotations

import argparse
import json
import os
from collections import Counter

from .data_plan import utterance_hash
from .nf_commands import split_for
from .nf_newaction import dumps, from_tasks, synthetic, to_planner_row


def read(p):
    return [json.loads(l) for l in open(os.path.expanduser(p)) if l.strip()]


def main(argv=None) -> dict:
    ap = argparse.ArgumentParser()
    ap.add_argument("--tasks", required=True, help="folder written by build_newaction_mix.py")
    ap.add_argument("--out", required=True)
    ap.add_argument("--exclude", default="", help="sealed utterance hashes, one per line")
    ap.add_argument("--n-syn-tier1", type=int, default=1800)
    ap.add_argument("--n-syn-tier2", type=int, default=900)
    ap.add_argument("--real-tier1", default="ui_drag=300,ui_scroll=300,ui_move=200", help="real rows per tool in tier 1")
    ap.add_argument("--real-tier2", default="ui_drag=150,ui_scroll=150,ui_move=100", help="real rows per tool added in tier 2")
    ap.add_argument("--n-eval-syn", type=int, default=300)
    ap.add_argument("--n-val-syn", type=int, default=120)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    tdir, out = os.path.expanduser(a.tasks), os.path.expanduser(a.out)
    os.makedirs(out, exist_ok=True)
    excl = set()
    if a.exclude:
        excl = {l.strip() for l in open(os.path.expanduser(a.exclude)) if l.strip()}
    forbidden = lambda utt: utterance_hash(utt) in excl  # noqa: E731

    ev_syn = [e for e in synthetic(a.n_eval_syn + a.n_val_syn, a.seed, "eval")]
    ev_utts = {e.utterance.casefold() for e in ev_syn}
    tasks_test = read(os.path.join(tdir, "tasks_test.jsonl"))
    tasks_val = read(os.path.join(tdir, "tasks_val.jsonl"))
    tasks_train = read(os.path.join(tdir, "tasks_train.jsonl"))
    real_test = [e for e, _ in from_tasks(tasks_test, a.seed)]
    real_val = [e for e, _ in from_tasks(tasks_val, a.seed)]
    ev_utts |= {e.utterance.casefold() for e in real_test + real_val}

    tr_syn = synthetic(a.n_syn_tier1 + a.n_syn_tier2 + 200, a.seed, "train", exclude=ev_utts)
    real_tr = [(e, t) for e, t in from_tasks(tasks_train, a.seed, exclude=ev_utts)]
    rows, dropped = [], Counter()

    def add(e, tier, split="train", source="nightfoll-newaction"):
        if forbidden(e.utterance):
            dropped["sealed_utterance"] += 1
            return
        r = to_planner_row(e, split, source)
        r["tier"] = tier
        rows.append(r)

    for i, e in enumerate(tr_syn[: a.n_syn_tier1 + a.n_syn_tier2]):
        add(e, 1 if i < a.n_syn_tier1 else 2)
    cap = {1: dict(kv.split("=") for kv in a.real_tier1.split(",")), 2: dict(kv.split("=") for kv in a.real_tier2.split(","))}
    n_real: Counter = Counter()
    for e, t in real_tr:
        tier = t["tier"]
        if n_real[(tier, t["tool"])] >= int(cap[tier].get(t["tool"], 0)):
            continue
        n_real[(tier, t["tool"])] += 1
        add(e, tier)
    val_rows = [to_planner_row(e, "val", "nightfoll-newaction") for e in ev_syn[: a.n_val_syn]] + [to_planner_row(e, "val", "nightfoll-newaction") for e in real_val]
    eval_rows = [to_planner_row(e, "test", "nightfoll-newaction") for e in ev_syn[a.n_val_syn :]] + [to_planner_row(e, "test", "nightfoll-newaction") for e in real_test]
    eval_rows = [r for r in eval_rows if not forbidden(r["messages"][0]["content"])]
    ids = {r["id"] for r in rows}
    assert not ({r["id"] for r in eval_rows} & ids) and not ({r["id"] for r in val_rows} & ids), "eval rows leaked into train"
    for name, rs in (("newaction_train.jsonl", rows), ("newaction_val.jsonl", val_rows), ("newaction_eval.jsonl", eval_rows)):
        with open(os.path.join(out, name), "w") as f:
            f.write(dumps(rs))
    man = {"train": len(rows), "tier1": sum(r["tier"] == 1 for r in rows), "val": len(val_rows), "eval": len(eval_rows), "dropped": dict(dropped),
           "train_by_category": dict(Counter(r["category"] for r in rows)), "train_by_tag": dict(Counter(r["tag"] for r in rows)),
           "train_by_tool": dict(Counter(c["name"] for r in rows for c in r["target"].get("calls", []))),
           "eval_by_category": dict(Counter(r["category"] for r in eval_rows)), "eval_by_tag": dict(Counter(r["tag"] for r in eval_rows)),
           "train_by_platform": dict(Counter(r["platform"] for r in rows)),
           "train_eval_utterance_overlap": len({r["messages"][0]["content"].casefold() for r in rows} & {r["messages"][0]["content"].casefold() for r in eval_rows + val_rows})}
    with open(os.path.join(out, "manifest.json"), "w") as f:
        json.dump(man, f, indent=1)
        f.write("\n")
    print(json.dumps(man, indent=1))
    return man


if __name__ == "__main__":
    main()

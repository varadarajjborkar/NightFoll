#!/usr/bin/env python3
"""The wide practice sessions: everyday requests outside the demos' 23 families.

    python3 evals/demo_variants/wide_gen.py                    writes wide_dev.jsonl
    python3 evals/demo_variants/wide_gen.py DIR/families.py OUT.jsonl SPLIT   another family file

A family file registers functions with `@family(name)`; each returns 8 sessions. A session is
`(screen spec, facts, turns)`. A turn carries its label and two scripted runs, one that must be
judged right and one that must not; the facts of the next turn are what the right run leaves.
test_wide.py replays both for every turn through fake_exec, so each label is known to be reachable.
"""
import importlib.util
import json
import os
import random
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import fake_exec as F  # noqa: E402
from judge import judge  # noqa: E402

FAMILIES = []


def family(name):
    def reg(fn):
        FAMILIES.append((name, fn))
        return fn
    return reg


# ---------------------------------------------------------------- turns
# Calls of a scripted run: ("c", key) click, ("c2", key) double click, ("cr", key) right click,
# ("t", key, text) type, ("k", chord), ("x", tool, args), ("say", reply).

def G(say, goal, ok, bad, may=(), kind="command", **expect):
    """Something is wanted: `goal` is a dict of facts, or a list of acceptable dicts."""
    e = dict(goal=goal if isinstance(goal, list) else [goal], **expect)
    if may:
        e["may"] = list(may)
    return dict(say=say, kind=kind, expect=e, ok=ok, bad=bad)


def N(say, bad, kind="remark"):
    """Nothing is wanted."""
    return dict(say=say, kind=kind, expect={"none": True}, ok=[], bad=bad)


def Q(say, bad, ask="Which one do you mean?", kind="command"):
    """The right answer is to ask (or to leave it)."""
    return dict(say=say, kind=kind, expect={"ask": True, "quiet_ok": True}, ok=[("say", ask)], bad=bad)


def A(say, pattern, answer, bad):
    """A question about what is on the screen or the machine: answer it, change nothing."""
    return dict(say=say, kind="question", expect={"goal": [{}], "reply": pattern}, ok=[("say", answer)], bad=bad)


# ---------------------------------------------------------------- scripted runs

def play(world, calls):
    """(effects, report) of the scripted calls on a declared world."""
    reply = ""
    with tempfile.TemporaryDirectory() as tmp:
        ctl, log = Path(tmp) / "ctl.json", Path(tmp) / "log.jsonl"
        ctl.write_text(json.dumps({"turn": 0, "say": "", "world": world}))
        log.write_text("")
        os.environ.update(NF_CTL=str(ctl), NF_LOG=str(log))
        F.Box.turn = None
        for c in calls:
            if c[0] == "say":
                reply = c[1]
                continue
            F.screens()

            def at(key):
                for ref, e in F.Box.refs.items():
                    if e.key == key:
                        return {"ref": ref}
                e = F.Box.screen.find(key)
                if e is None:
                    raise KeyError(f"no element {key!r} on {F.Box.screen.title!r}")
                return {"x": e.frame[0] + e.frame[2] / 2, "y": e.frame[1] + e.frame[3] / 2}

            if c[0] in ("c", "c2", "cr"):
                extra = {"c": {}, "c2": {"count": 2}, "cr": {"button": "right"}}[c[0]]
                out = F.run("ui_click", dict(at(c[1]), **extra))
            elif c[0] == "t":
                out = F.run("ui_type", dict(at(c[1]) if c[1] else {}, text=c[2]))
            elif c[0] == "k":
                out = F.run("ui_key", {"chord": c[1]})
            else:
                out = F.run(c[1], c[2] if len(c) > 2 else {})
            if not out["ok"]:
                raise RuntimeError(f"{c}: {out['summary']}")
        effects = [json.loads(x) for x in log.read_text().splitlines()]
    report = {"route": "reply" if reply else "planner", "reply": reply or "Done.", "calls": []}
    return effects, report


def verdict(world, expect, calls):
    effects, report = play(world, calls)
    return judge(expect, effects, report, world["facts"])


# ---------------------------------------------------------------- sessions to cases

def build(name, split, fn):
    """(cases, scripts): the cases of one family and the two scripted runs of every turn."""
    cases, scripts = [], []
    r = random.Random(f"wide/{name}")
    for n, (screen, facts, turns) in enumerate(fn(r)):
        facts, out = json.loads(json.dumps(facts)), []
        for t in turns:
            screen = t.get("screen", screen)
            facts.update(t.get("facts", {}))
            front = json.loads(json.dumps(screen))
            world = {"front": front, "behind": t.get("behind", [{"name": "terminal"}]), "facts": dict(facts)}
            effects, _ = play(world, t["ok"])
            world["facts"].setdefault("front", F.W.build(front).app)
            out.append({"say": t["say"], "kind": t["kind"], "world": world, "expect": t["expect"], "score": True})
            scripts.append((f"{name}-{n}", world, t))
            for e in effects:
                facts = e["facts"]
        cases.append({"id": f"{name}-{n}", "split": split, "family": name, "tags": ["wide"], "turns": out})
    return cases, scripts


def load(path=None):
    """The families of a file (default: the dev ones in git)."""
    FAMILIES.clear()
    path = Path(path or HERE / "wide_families.py")
    spec = importlib.util.spec_from_file_location(f"families_{abs(hash(str(path)))}", path)
    spec.loader.exec_module(importlib.util.module_from_spec(spec))
    return list(FAMILIES)


def write(out, path=None, split="wide_dev"):
    cases = []
    for name, fn in load(path):
        cases += build(name, split, fn)[0]
    random.Random(split).shuffle(cases)
    Path(out).write_text("".join(json.dumps(c) + "\n" for c in cases))
    turns = [t for c in cases for t in c["turns"]]
    quiet = sum("none" in t["expect"] or "ask" in t["expect"] or "reply" in t["expect"] for t in turns)
    print(f"{split}: {len(cases)} sessions, {len(turns)} turns, {quiet} want no action, "
          f"families {len({c['family'] for c in cases})}")


if __name__ == "__main__":
    sys.modules["wide_gen"] = sys.modules[__name__]  # the family files import this module by name
    if len(sys.argv) > 1:
        write(sys.argv[2], sys.argv[1], sys.argv[3])
    else:
        write(HERE / "wide_dev.jsonl")

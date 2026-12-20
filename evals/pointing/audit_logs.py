#!/usr/bin/env python3 -I
"""Classify every pointer action in the demo logs by where its coordinates came from.

Usage: python3 -I evals/pointing/audit_logs.py [--logs DIR] [--md] [--json]

Sources:
  ax_ref            ui_click/ui_move/ui_scroll with an element ref `e<n>` (accessibility tree)
  grounder_screen   a `pointer ... via grounder "screen:..."` line: a `screen:` ref the planner wrote
  grounder_vision   route `screen target` with x,y: the screen route sent the utterance to the grounder
  grounder_skill    `{"point":"grounded"}` of an app skill
  planner_guarded   a planner point the agent vetted (snapped, turned into a description, dropped)
  planner_raw       route planner (or replan) with x,y and no pointer line: coordinates the model made up
  default_target    ui_scroll or ui_move with neither ref nor point (window centre)
  other             anything else

Outcome (heuristic, a log has no ground truth):
  failed       the executor said failed
  blocked      the floor waited or replanned the action
  likely_miss  the next real utterance repeats this one (word overlap) or complains
  unknown      nothing in the log shows a problem (not a proof of success)

Standard library only. Reads logs, never writes into them.
"""
import argparse
import collections
import glob
import json
import os
import re
import sys

POINTER_TOOLS = ("ui_click", "ui_scroll", "ui_drag", "ui_move")
ACTION = re.compile(r"^  (ui_[a-z_]+) (\{.*\})  (ok|failed|\w+)  (.*?)(?:  \([0-9.]+ (?:ms|us)\))?$")
POINTER = re.compile(r'^  pointer (ui_[a-z_]+) (\w+) (Some\(\((-?\d+), (-?\d+)\)\)|None) via (\w+) "(.*)"')
HEARD = re.compile(r'^heard: "(.*)" \(speech end')
ROUTE = re.compile(r"^route: (.*?)(?: \(.*\))?$")
GROUNDER_STAGE = re.compile(r"^  grounder\s+[0-9.]+ ms")
FLOOR = re.compile(r"^  floor (Waited|Replanned|Paced|Refused) (ui_[a-z_]+)")
FILLERS = {
    "uh", "um", "uhh", "umm", "okay", "ok", "yeah", "yep", "oh", "so", "well", "like",
    "the", "a", "an", "to", "on", "of", "please", "could", "you", "can", "would", "it",
    "is", "i", "and", "that", "this", "my", "me", "now", "just", "anyways", "anyway",
}
COMPLAINT = re.compile(
    r"\b(not|wrong|didn'?t|did not|doesn'?t|no|again|instead|i asked|i said|that'?s not|"
    r"other one|nothing happened|you missed|undo)\b",
    re.I,
)


def words(text):
    return [w for w in re.findall(r"[a-z0-9']+", text.lower()) if w not in FILLERS]


def is_filler_only(text):
    return not words(text)


def parse_log(path):
    blocks = []
    cur = None
    with open(path, encoding="utf-8", errors="replace") as fh:
        for raw in fh:
            line = raw.rstrip("\n")
            m = HEARD.match(line)
            if m:
                cur = {"heard": m.group(1), "route": "", "actions": [], "pointers": [],
                       "grounder_stage": False, "floors": []}
                blocks.append(cur)
                continue
            if cur is None:
                continue
            m = ROUTE.match(line)
            if m and not cur["route"]:
                cur["route"] = m.group(1).strip()
                continue
            if GROUNDER_STAGE.match(line):
                cur["grounder_stage"] = True
                continue
            m = POINTER.match(line)
            if m:
                pt = (int(m.group(4)), int(m.group(5))) if m.group(4) else None
                cur["pointers"].append({"tool": m.group(1), "role": m.group(2), "point": pt,
                                        "source": m.group(6), "desc": m.group(7)})
                continue
            m = FLOOR.match(line)
            if m:
                cur["floors"].append((m.group(1), m.group(2)))
                continue
            m = ACTION.match(line)
            if m and m.group(1) in POINTER_TOOLS:
                try:
                    args = json.loads(m.group(2))
                except ValueError:
                    args = {}
                cur["actions"].append({"tool": m.group(1), "args": args, "status": m.group(3),
                                       "msg": m.group(4)})
    return blocks


def point_of(args):
    for kx, ky in (("x", "y"), ("from_x", "from_y")):
        if kx in args and ky in args:
            return (round(float(args[kx])), round(float(args[ky])))
    return None


def route_is_screen(block):
    return block["route"].startswith("screen target")


def classify(block, act):
    args = act["args"]
    ref = args.get("ref") or args.get("from_ref")
    pt = point_of(args)
    if isinstance(ref, str) and re.fullmatch(r"e\d+", ref):
        return "ax_ref", ""
    if args.get("point") == "grounded":
        return "grounder_skill", ""
    for p in block["pointers"]:
        if p["source"] == "planner_guard":
            return "planner_guarded", p["desc"]
        if route_is_screen(block) and p["tool"] == act["tool"]:
            return "grounder_vision", p["desc"]
        if p["tool"] == act["tool"] and (p["point"] is None or pt is None or p["point"] == pt):
            return "grounder_screen", p["desc"]
    route = block["route"]
    if pt is not None:
        if route.startswith("screen target") and block["grounder_stage"]:
            return "grounder_vision", ""
        if route.startswith("planner"):
            return "planner_raw", ""
        return "other", route
    if isinstance(ref, str):
        return "other", "unknown ref " + ref
    return "default_target", ""


def outcome(blocks, i, act):
    block = blocks[i]
    if act["status"] != "ok":
        return "failed"
    if any(t == act["tool"] and k in ("Waited", "Replanned") for k, t in block["floors"]):
        return "blocked"
    this = set(words(block["heard"]))
    for nxt in blocks[i + 1:i + 3]:
        if is_filler_only(nxt["heard"]):
            continue
        theirs = set(words(nxt["heard"]))
        if COMPLAINT.search(nxt["heard"]) and len(nxt["heard"].split()) <= 25:
            return "likely_miss"
        if this and theirs and len(this & theirs) / max(1, min(len(this), len(theirs))) >= 0.6:
            return "likely_miss"
        break
    return "unknown"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--logs", default=os.path.expanduser("~/nightfoll-data/demo"))
    ap.add_argument("--md", action="store_true", help="print markdown tables")
    ap.add_argument("--json", action="store_true", help="print one JSON record per action")
    a = ap.parse_args()
    files = sorted(glob.glob(os.path.join(a.logs, "demo-*.log")))
    if not files:
        print("no logs in " + a.logs, file=sys.stderr)
        return 1
    rows = []
    for f in files:
        blocks = parse_log(f)
        for i, b in enumerate(blocks):
            for act in b["actions"]:
                src, why = classify(b, act)
                rows.append({"log": os.path.basename(f), "heard": b["heard"], "route": b["route"],
                             "tool": act["tool"], "args": act["args"], "source": src,
                             "detail": why, "outcome": outcome(blocks, i, act)})
    if a.json:
        for r in rows:
            print(json.dumps(r))
        return 0
    order = ["ax_ref", "grounder_screen", "grounder_vision", "grounder_skill", "planner_guarded", "planner_raw",
             "default_target", "other"]
    outs = ["unknown", "likely_miss", "blocked", "failed"]
    tab = collections.defaultdict(collections.Counter)
    for r in rows:
        tab[r["source"]][r["outcome"]] += 1
    lines = [f"Logs: {len(files)}, pointer actions: {len(rows)}", "",
             "| source | actions | " + " | ".join(outs) + " | problem share |",
             "|---|---|" + "---|" * (len(outs) + 1)]
    for s in order:
        c = tab.get(s, collections.Counter())
        n = sum(c.values())
        bad = c["likely_miss"] + c["failed"] + c["blocked"]
        share = f"{100 * bad / n:.0f}%" if n else "-"
        lines.append(f"| {s} | {n} | " + " | ".join(str(c[o]) for o in outs) + f" | {share} |")
    n = len(rows)
    lines.append(f"| total | {n} | " + " | ".join(str(sum(tab[s][o] for s in tab)) for o in outs)
                 + " | |")
    print("\n".join(lines))
    if a.md:
        print("\nPer action (log, utterance, tool, source, outcome):\n")
        print("| log | heard | tool | source | outcome |\n|---|---|---|---|---|")
        for r in rows:
            h = r["heard"].replace("|", "/")[:70]
            print(f"| {r['log'][5:-4]} | {h} | {r['tool']} | {r['source']} | {r['outcome']} |")
    return 0


if __name__ == "__main__":
    sys.exit(main())

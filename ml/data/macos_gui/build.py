#!/usr/bin/env python3
"""macos_gui.jsonl: planner rows for Control Center, menu bar status items, front app menus and System Settings panes (macOS only).

Ground truth is the knowledge file `spec/os_terms/macos_gui.json` (names, recorded mishearings, pane ids) and the tool schemas of `spec/tools.json` 0.3.2, never a model.
Rows carry the production system text and user message (`common.render`, prompt v3 plus the `[os]` block). Data only: nothing here trains or runs a model.

Splits: 20 percent of the names of every entry (by hash) and every recorded mishearing of that share occur only in eval ("new name"); the verbs and frames are
`Vocab`s with a held-out part; `evals/commands/suite.v1.jsonl`, `evals/live/demo_regression.jsonl` and the other sealed texts are blocked by `common.finalize`.

  python3 -I ml/data/macos_gui/build.py [--per-kind 400] [--seed 0] [--out ~/nightfoll-data/datasets/planner_v3/macos_gui.jsonl]
"""

from __future__ import annotations

import argparse
import json
import random
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "data" / "planner_v3"))

import common as C  # noqa: E402
import states as S  # noqa: E402
from build_demo_patterns import R  # noqa: E402
from common import Vocab, ask, call, calls_target, h32, pick, reply  # noqa: E402

KNOW = json.load(open(C.REPO / "spec" / "os_terms" / "macos_gui.json"))
OPEN = Vocab("gui_open", ["open", "show me", "bring up", "pull up", "go to", "launch", "open up", "kindly open", "just open", "can you open", "click on", "click", "please open",
                          "i want to see", "take me to", "fire up", "display"], 0.25)
CLOSE = Vocab("gui_close", ["close", "dismiss", "hide", "put away", "get rid of", "shut", "close down", "exit from"], 0.25)
ON = Vocab("gui_on", ["turn on", "switch on", "enable", "put on", "start", "turn on the", "activate"], 0.25)
OFF = Vocab("gui_off", ["turn off", "switch off", "disable", "put off", "stop", "turn off the", "deactivate"], 0.25)
CUE = Vocab("gui_cue", ["icon", "menu bar icon", "in the menu bar", "button at the top", "item in the menu bar", "icon at the top", "menu bar item", "on the top bar"], 0.25)
SETTINGS = Vocab("gui_settings", ["{x} settings", "the {x} settings", "settings for {x}", "the {x} pane in settings", "{x} preferences", "system settings {x}", "the {x} section of settings",
                                  "{x} in system settings", "my {x} settings"], 0.25)
FROM_MENU = Vocab("gui_from_menu", ["{v} {i} from the {m} menu", "in the {m} menu {v} {i}", "{v} {i} under {m}", "{m} menu then {i}", "go to {m} and {v} {i}", "{v} {i} in the {m} menu",
                                    "{v} {m} then {i}", "from {m} {v} {i}"], 0.25)
VERB = Vocab("gui_menu_verb", ["choose", "select", "click", "pick", "press", "hit"], 0.25)
TILE_FR = Vocab("gui_tile_fr", ["{v} {x}", "{v} {x} from control center", "{v} {x} in the control center", "{v} {x} using control centre", "{v} {x} via command center",
                                "{v} {x} from the command center"], 0.25)

# common menu items per app menu, as the user says them and as the menu shows them
MENU_ITEMS = [("File", "export as pdf", "Export as PDF"), ("File", "new window", "New Window"), ("File", "print", "Print"), ("File", "save as", "Save As"), ("File", "open recent", "Open Recent"),
              ("Edit", "find", "Find"), ("Edit", "select all", "Select All"), ("Edit", "paste", "Paste"), ("Edit", "undo", "Undo"), ("Edit", "emoji and symbols", "Emoji & Symbols"),
              ("View", "show sidebar", "Show Sidebar"), ("View", "enter full screen", "Enter Full Screen"), ("View", "zoom in", "Zoom In"), ("View", "show toolbar", "Show Toolbar"),
              ("Window", "minimize", "Minimize"), ("Window", "zoom", "Zoom"), ("Window", "bring all to front", "Bring All to Front"), ("Help", "search", "Search")]
TILES = {"airdrop": "airdrop", "stage_manager": "stage manager", "screen_mirroring": "screen mirroring", "true_tone": "true tone", "keyboard_brightness": "keyboard brightness"}
STATUS_CUED = ["battery", "clock", "wifi", "bluetooth", "sound", "focus", "screen_mirroring"]
FRONT = ["Safari", "Finder", "Notes", "Preview", "Pages", "Mail", "Terminal", "Visual Studio Code", "Slack", "Calendar", "Messages", "Google Chrome"]


def held(entry_id: str, name: str) -> bool:
    return h32(f"gui|{entry_id}|{name}") % 100 < 20


def names_of(e: dict, mode: str) -> list[str]:
    """Spoken names for a mode: a name is eval-only when it is held out (and kept in train otherwise); the first name is always trained."""
    allnames = e["names"] + e.get("heard", [])
    ev = [n for n in allnames if held(e["id"], n) and n != e["names"][0]]
    tr = [n for n in allnames if n not in ev]
    return ev if mode == "eval" else tr


def say_state(rng: random.Random, platform: str, mode: str, app: str | None = None) -> S.State:
    return S.make_state(rng, platform, mode, front=app or pick(rng, FRONT), show_apps=rng.random() < 0.5)


def gen(rng: random.Random, mode: str, n: int) -> list[dict]:
    r = R(rng, mode, "macos")
    out: list[dict] = []
    cc = next(e for e in KNOW["extras"] if e["id"] == "control_center")
    extras = {e["id"]: e for e in KNOW["extras"]}
    panes = [p for p in KNOW["panes"]]
    tiles = {t["id"]: t for t in KNOW["tiles"]}

    def add(cat, core, tgt, **kw):
        out.append(dict(cat=cat, request=r.say(core, plain=0.45), target=tgt, state=say_state(rng, "macos", mode), mode=mode, **kw))

    for _ in range(n):
        k = rng.random()
        if k < 0.24:  # Control Center, under every name
            nm = pick(rng, names_of(cc, mode) or cc["names"])
            if rng.random() < 0.2:
                add("control_center_close", f"{r.v(CLOSE)} the {nm}", calls_target(call("ui_key", chord="esc")), term="control_center")
            elif rng.random() < 0.1:
                add("control_center_list", pick(rng, [f"what is in the {nm}", f"what do i have in the {nm}", f"list the things in the {nm}"]),
                    calls_target(call("control_center", action="list")), term="control_center")
            else:
                add("control_center_open", f"{r.v(OPEN)} the {nm}" if rng.random() < 0.7 else f"{r.v(OPEN)} {nm}", calls_target(call("control_center", action="open")), term="control_center")
        elif k < 0.40:  # tiles
            tid = pick(rng, list(TILES))
            t = tiles.get(tid)
            nm = pick(rng, names_of(t, mode)) if t and names_of(t, mode) else TILES[tid]
            on = rng.random() < 0.5
            verb = r.v(ON if on else OFF)
            frame = pick(rng, TILE_FR(mode))
            add("control_center_toggle", frame.format(v=verb, x=nm), calls_target(call("control_center", action="toggle", item=tid, enabled=on)), term=tid)
        elif k < 0.52:  # status items by cue
            eid = pick(rng, STATUS_CUED)
            e = extras.get(eid)
            if not e:
                continue
            nm = pick(rng, names_of(e, mode) or e["names"])
            add("menubar_click", f"{r.v(OPEN)} the {nm} {r.v(CUE)}", calls_target(call("menubar_click", item=eid)), term=eid)
        elif k < 0.58:  # notification center
            nm = pick(rng, ["notification center", "notification centre", "notifications panel", "notification panel", "the notifications"])
            add("notification_center", f"{r.v(OPEN)} the {nm}".replace("the the", "the"), calls_target(call("menubar_click", item="clock")), term="notification_center")
        elif k < 0.80:  # app menus
            menu, said, shown = pick(rng, MENU_ITEMS)
            if rng.random() < 0.2:
                add("menu_open", f"{r.v(OPEN)} the {menu.lower()} menu", calls_target(call("menu_select", path=[menu])), term=menu.lower())
            else:
                frame = pick(rng, FROM_MENU(mode))
                add("menu_select", frame.format(v=r.v(VERB), i=said, m=menu.lower()), calls_target(call("menu_select", path=[menu, shown])), term=f"{menu}>{shown}")
        else:  # settings panes
            p = pick(rng, panes)
            nm = pick(rng, names_of(p, mode) or p["names"])
            frame = pick(rng, SETTINGS(mode))
            core = f"{r.v(OPEN)} {frame.format(x=nm)}"
            if p.get("strong") and rng.random() < 0.25:
                core = f"{r.v(OPEN)} {nm}"
            add("settings_pane", core, calls_target(call("settings_open", pane=p["id"])), term=p["id"])
    return out


def negatives(rng: random.Random, mode: str, n: int) -> list[dict]:
    r = R(rng, mode, "macos")
    pool = [("open the secret menu", ask("Which menu do you mean?")), ("click that icon at the top", ask("Which icon in the menu bar do you mean?")),
            ("open the settings for the flux capacitor", ask("There is no such settings pane. Which one do you mean?")),
            ("turn off the thing in control center", ask("Which control center tile should I turn off?")),
            ("open the menu", ask("Which menu do you mean?")), ("choose it from the menu", ask("Which menu item do you mean?"))]
    out = []
    for _ in range(n):
        core, tgt = pick(rng, pool)
        out.append(dict(cat="negative_ask", request=r.say(core, plain=0.5), target=tgt, state=say_state(rng, "macos", mode), mode=mode, term="neg"))
    return out


def build(seed: int, per_kind: int):
    rng = random.Random(seed)
    items: list[dict] = []
    for mode, n in (("train", per_kind), ("eval", max(60, per_kind // 6))):
        seen = set()
        for it in gen(rng, mode, n * 3) + negatives(rng, mode, max(20, n // 10)):
            key = (it["request"], json.dumps(it["target"], sort_keys=True))
            if key in seen:
                continue
            seen.add(key)
            items.append(it)
    reqs = [S.render_req(it["state"], it["request"]) for it in items]
    rd = C.render(reqs)
    rows = [C.make_row("macos_gui", it["cat"], "macos", "eval" if it["mode"] == "eval" else "train", d, it["request"], it["target"], term=it["term"]) for it, d in zip(items, rd)]
    kept = C.finalize(rows, seed)
    return kept, dict(C.finalize.dropped)  # type: ignore[attr-defined]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--per-kind", type=int, default=400)
    ap.add_argument("--out", default=str(C.OUT / "macos_gui.jsonl"))
    a = ap.parse_args()
    rows, dropped = build(a.seed, a.per_kind)
    C.write_jsonl(Path(a.out), rows)
    info = C.split_counts(rows)
    info["dropped"] = dropped
    Path(a.out).with_suffix(".counts.json").write_text(json.dumps(info, indent=1, sort_keys=True))
    print(json.dumps({k: info[k] for k in ("rows", "by_split", "by_platform", "by_target", "dropped")}, indent=1))
    print(Counter(r["category"] for r in rows).most_common())


if __name__ == "__main__":
    main()

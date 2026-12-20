#!/usr/bin/env python3
"""demo_patterns.jsonl: the failure patterns of the live demos (docs/data/planner_v3_demo_patterns.md).

Template and lexicon generation only: no model, no API. Every target is validated against spec/tools.json and every row carries the production
system text and user message (planner_prompt renderer). The eval split is made from held-out vocabulary and held-out wrapper and frame
wordings (`common.Vocab`), so no eval phrase can occur in train.

  python3 -I ml/data/planner_v3/build_demo_patterns.py [--scale 1.0] [--seed 0]
"""

from __future__ import annotations

import argparse
import json
import random
import re
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common as C  # noqa: E402
import pools as P  # noqa: E402
import states as S  # noqa: E402
from common import Vocab, ask, call, calls_target, disfluent, pick, reply  # noqa: E402

NUMS = {5: "five", 6: "six", 10: "ten", 15: "fifteen", 20: "twenty", 25: "twenty five", 30: "thirty", 40: "forty", 45: "forty five", 50: "fifty", 60: "sixty",
        70: "seventy", 75: "seventy five", 80: "eighty", 90: "ninety", 100: "a hundred"}
LEVELS = [5, 10, 15, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90]
DELTAS = [5, 6, 10, 15, 20, 25, 30]


def num(rng, n: int) -> str:
    return NUMS[n] if (n in NUMS and rng.random() < 0.5) else str(n)


class R:
    """One generation context: the random source, the vocabulary part (train or eval) and the platform."""

    def __init__(self, rng: random.Random, mode: str, platform: str):
        self.rng, self.mode, self.platform = rng, mode, platform

    def v(self, vocab: Vocab) -> str:
        return vocab.pick(self.rng, self.mode)

    @property
    def apps(self) -> Vocab:
        return P.MAC_APPS if self.platform == "macos" else P.WIN_APPS

    @property
    def browsers(self) -> Vocab:
        return P.MAC_BROWSERS if self.platform == "macos" else P.WIN_BROWSERS

    def app(self) -> str:
        return self.v(self.apps)

    def say(self, core: str, indian: bool | None = None, plain: float = 0.15, lead: bool = True) -> str:
        """Wrap the command core in how a person leads into it and give it speech-to-text surface: fillers, stutters, a trailing backchannel."""
        rng = self.rng
        ind = rng.random() < 0.18 if indian is None else indian
        s = P.wrap(rng, core, self.mode, ind) if lead else core
        if rng.random() >= plain:
            s = disfluent(rng, s, self.mode)
        return fix_i(s)

    def state(self, **kw) -> S.State:
        return S.make_state(self.rng, self.platform, self.mode, **kw)


def fix_i(s: str) -> str:
    """Speech-to-text writes the pronoun as a capital I."""
    return re.sub(r"\bi\b", "I", s)


def vocab_of(name: str, items: list[str], frac: float = 0.25) -> Vocab:
    return Vocab(name, items, frac)


# ---------------------------------------------------------------- app verbs

VERBS = {
    "open": ("app_open", vocab_of("verb_open", ["open {a}", "launch {a}", "start {a}", "bring up {a}", "pull up {a}", "fire up {a}", "open up {a}", "open the {a} app",
                                                "get {a} open", "load {a}", "open {a} for me", "open the {a} application", "run {a}", "i want {a} open", "switch on {a}",
                                                "open my {a}", "open {a} app", "open {a} once", "start up {a}", "go ahead and open {a}"])),
    "quit": ("app_quit", vocab_of("verb_quit", ["close {a}", "quit {a}", "exit {a}", "close the {a} app", "shut {a}", "close down {a}", "quit out of {a}", "close this {a}",
                                                "close my {a}", "shut down {a}", "quit the {a} app", "close {a} completely", "close the {a} application", "close {a} app"])),
    "hide": ("app_hide", vocab_of("verb_hide", ["hide {a}", "hide the {a} app", "tuck {a} away", "hide away {a}", "hide {a} for now", "put {a} out of sight",
                                                "hide my {a}", "hide the {a} window"])),
    "focus": ("app_focus", vocab_of("verb_focus", ["bring {a} to the front", "switch to {a}", "go to {a}", "bring {a} in front", "focus {a}", "show me {a}", "get back to {a}",
                                                   "bring the {a} window up", "bring up the {a} window", "go back to {a}", "take me to {a}", "bring {a} forward",
                                                   "put {a} in front", "switch over to {a}"])),
    "minimize": ("window_minimize", vocab_of("verb_min", ["minimize {a}", "minimise {a}", "minimize the {a} window", "minimize the {a}", "shrink {a} down", "minimize my {a}",
                                                          "send {a} to the dock", "minimize {a} for now"])),
    "maximize": ("window_maximize", vocab_of("verb_max", ["maximize {a}", "maximise {a}", "make {a} full size", "maximize the {a} window", "enlarge {a}",
                                                          "maximize the {a} that we minimized earlier", "blow up {a} to full size", "expand the {a} window"])),
    "closewin": ("window_close", vocab_of("verb_closewin", ["close the {a} window", "close {a}'s window", "close the window of {a}", "close the {a} window for me",
                                                            "get rid of the {a} window"])),
}
VERB_W = {"open": 34, "quit": 24, "hide": 6, "focus": 14, "minimize": 10, "maximize": 6, "closewin": 6}
BROWSER_SUFFIX = ["browser", "browser", "app"]


def pick_app(r: R, allow_stt=True, allow_made=True) -> tuple[str, str, str]:
    """(said, arg, canonical) for an app: a real name, a made-up name or a speech-to-text slip of a known one."""
    x = r.rng.random()
    if allow_stt and x < 0.16:
        canon = pick(r.rng, [k for k in P.STT if r.platform == "windows" or k not in ("Terminal",) or True])
        if r.platform == "windows" and canon in ("Safari", "Calendar", "App Store"):
            canon = "WhatsApp"
        if r.platform == "macos" and canon == "Excel":
            canon = "Spotify"
        said = P.STT[canon].pick(r.rng, r.mode)
        return said, canon, canon
    if allow_made and x < 0.28:
        a = r.v(P.MADE_UP)
        return a, a, a
    a = r.app()
    return a, a, a


def app_state(r: R, verb: str, arg: str, said_listed: bool = True) -> S.State:
    """A state in which the app is running (block shown) or not (open-apps lines hidden, as the host does for an unlisted app)."""
    running = r.rng.random() < (0.5 if verb == "open" else 0.78)
    if running:
        front = arg if r.rng.random() < 0.3 else None
        return r.state(running=[arg] + ([front] if front and front != arg else []), front=front or None)
    return r.state(absent=[arg], show_apps=False)


def f_app_verb(r: R, force_indian=None):
    rng = r.rng
    verb = rng.choices(list(VERB_W), list(VERB_W.values()))[0]
    tool, voc = VERBS[verb]
    said, arg, canon = pick_app(r)
    if said == arg and arg in S.BROWSER_NAMES and rng.random() < 0.3:
        said_full = f"{said} {pick(rng, BROWSER_SUFFIX)}"
    else:
        said_full = said
    core = r.v(voc).format(a=said_full)
    st = app_state(r, verb, arg)
    name = S.listed(r.platform, arg) if (canon != said and st.is_running(arg)) else arg
    if canon == "Visual Studio Code" and not st.is_running(arg):
        name = "VS Code" if canon != said else arg
    args = {"app": name}
    return dict(cat="app_verb" if canon == said and arg not in P.MADE_UP.train + P.MADE_UP.eval else ("stt_app" if canon != said else "made_up_app"),
                request=r.say(core, force_indian), target=calls_target(call(tool, **args)), state=st)


# ---------------------------------------------------------------- atoms and chains

TEXTS = ["hello world", "meeting at five", "buy milk and eggs", "call mom tonight", "project notes", "todo for tomorrow", "ideas for the demo", "grocery list",
         "remember to pay the bill", "chapter one", "agenda for monday", "dear sir", "thanks for your time", "see you tomorrow", "quarterly report", "check the build"]
TEXT_V = Vocab("type_texts", TEXTS, 0.25)


def atom(r: R, avoid: set[str]):
    """One small action: (phrase, [calls], key). `avoid` keeps two atoms of a chain from touching the same thing."""
    rng = r.rng
    for _ in range(20):
        k = rng.choices(["open", "quit", "hide", "min", "focus", "vol", "mute", "bright", "dark", "toggle", "shot", "lock", "site", "tab", "media"],
                        [14, 8, 4, 5, 6, 8, 3, 4, 3, 4, 3, 2, 8, 3, 4])[0]
        if k in avoid:
            continue
        if k in ("open", "quit", "hide", "min", "focus"):
            a = r.app()
            if a in avoid:
                continue
            avoid.add(a)
            verb = {"open": "open", "quit": "quit", "hide": "hide", "min": "minimize", "focus": "focus"}[k]
            tool, voc = VERBS[verb]
            return r.v(voc).format(a=a), [call(tool, app=S.listed(r.platform, a) if False else a)], k
        avoid.add(k)
        if k == "vol":
            n, up = pick(rng, DELTAS), rng.random() < 0.5
            ph = pick(rng, ["turn the volume {d} by {n} percent", "{d2} the volume by {n}", "make the volume {n} percent {w}"]).format(
                d="up" if up else "down", n=num(rng, n), d2="increase" if up else "reduce", w="louder" if up else "quieter")
            return ph, [call("audio_change_volume", delta=n if up else -n)], k
        if k == "mute":
            on = rng.random() < 0.7
            return ("mute the sound" if on else "unmute the sound"), [call("audio_mute", muted=on)], k
        if k == "bright":
            n, up = pick(rng, DELTAS), rng.random() < 0.5
            ph = pick(rng, ["{d2} the brightness by {n} percent", "turn the brightness {d} by {n}"]).format(d="up" if up else "down", n=num(rng, n), d2="increase" if up else "reduce")
            return ph, [call("display_change_brightness", delta=n if up else -n)], k
        if k == "dark":
            on = rng.random() < 0.5
            return ("turn on dark mode" if on else "switch to light mode"), [call("display_set_dark_mode", enabled=on)], k
        if k == "toggle":
            feat, nm = pick(rng, [("wifi", "the wifi"), ("bluetooth", "the bluetooth"), ("do_not_disturb", "do not disturb"), ("airplane_mode", "airplane mode")])
            on = rng.random() < 0.5
            return f"turn {'on' if on else 'off'} {nm}", [call("system_toggle", feature=feat, enabled=on)], k
        if k == "shot":
            return "take a screenshot", [call("system_screenshot", target="screen")], k
        if k == "lock":
            return "lock the screen", [call("system_lock")], k
        if k == "site":
            sp, dom = r.v(P.SITES).split("|")
            return pick(rng, [f"open {sp}", f"go to {sp}", f"open {sp} website"]), [call("browser_open_url", url=dom)], k
        if k == "tab":
            return pick(rng, ["open a new tab", "make a new tab"]), [call("browser_tab_new")], k
        if k == "media":
            ph, t = pick(rng, [("pause the music", "media_play_pause"), ("skip this song", "media_next"), ("play the previous song", "media_previous"), ("play the music", "media_play_pause")])
            return ph, [call(t)], k
    raise RuntimeError("no atom")


def f_chain(r: R):
    rng = r.rng
    k = rng.choices([2, 3, 4], [60, 30, 10])[0]
    avoid: set[str] = set()
    ats = [atom(r, avoid) for _ in range(k)]
    phr = [a[0] for a in ats]
    calls = [c for a in ats for c in a[1]]
    if k == 2:
        join = r.v(CONN2).format(x=phr[0], y=phr[1])
    else:
        join = r.v(CONN_N)
        parts = phr[:-1]
        join = join.replace("{head}", ", ".join(parts) if "first" not in join else "").replace("{last}", phr[-1])
        if "first" in join:
            join = "first " + phr[0] + ", then " + (", then ".join(phr[1:-1]) + ", and finally " if len(phr) > 2 else "") + phr[-1]
        if "{x}" in join:
            join = join.replace("{x}", phr[0])
    names = [a for a in (c["arguments"].get("app") for c in calls) if a]
    st = r.state(running=[names[0]] if names and rng.random() < 0.5 else [])
    return dict(cat="chain%d" % k, request=r.say(join), target=calls_target(*calls), state=st)


CONN2 = Vocab("conn2", ["{x} then {y}", "{x} and then {y}", "{x} and also {y}", "{x} and {y}", "first {x}, then {y}", "{x}, after that {y}", "{x} and after that {y}",
                        "{x}, also {y}", "{x} and then also {y}", "{x} followed by {y}", "{x}, and then just {y}", "{x} and next {y}", "{x} and {y} as well",
                        "{x}. And {y}", "{x} and could you also {y}", "{x} and then could you {y}"], 0.25)
CONN_N = Vocab("conn_n", ["{head} and {last}", "{head}, and then {last}", "{head}, and also {last}", "first ...", "{head}, after that {last}", "{head} and finally {last}",
                          "{head}, also {last}", "{head} and then {last}"], 0.25)


LIST_HEADS = {"open": ["open", "launch", "start", "open up"], "quit": ["close", "quit", "exit", "shut down"], "hide": ["hide", "tuck away", "hide away", "put away"],
              "minimize": ["minimize", "minimise", "shrink", "minimize all of"], "focus": ["bring up", "switch to", "go to", "pull up"]}
HEADS = {k: Vocab("listhead_" + k, v, 0.34) for k, v in LIST_HEADS.items()}
CORR_HEADS = {"open": ["open", "launch", "start", "open up"], "quit": ["close", "quit", "exit", "shut down"], "hide": ["hide", "tuck away", "hide away", "put away"],
              "focus": ["switch to", "go to", "bring up", "pull up"], "minimize": ["minimize", "minimise", "shrink", "minimize all of"]}
CHEADS = {k: Vocab("corrhead_" + k, v, 0.34) for k, v in CORR_HEADS.items()}


def f_list_same(r: R):
    """Unordered list of apps with one verb: the calls come out in the order said."""
    rng = r.rng
    verb = pick(rng, ["open", "open", "quit", "hide", "minimize", "focus"])
    tool = VERBS[verb][0]
    n = rng.choice([2, 2, 3, 3, 4])
    apps = []
    for _ in range(60):
        a = r.app()
        if a not in apps:
            apps.append(a)
        if len(apps) >= n:
            break
    if len(apps) < 2:
        raise RuntimeError("pool too small")
    head = {"open": ["open", "launch", "start", "open up"], "quit": ["close", "quit", "exit"], "hide": ["hide"], "minimize": ["minimize", "minimise"],
            "focus": ["bring up", "switch to"]}[verb]
    lst = ", ".join(apps[:-1]) + pick(rng, [" and ", ", and ", " and also "]) + apps[-1]
    core = f"{r.v(HEADS[verb])} {lst}"
    if rng.random() < 0.25:
        core = f"{core} for me"
    run = apps[:1] if verb != "open" and rng.random() < 0.7 else []
    st = r.state(running=apps if verb != "open" else run)
    return dict(cat="list_same", request=r.say(core), target=calls_target(*[call(tool, app=a) for a in apps]), state=st)


PRE_TEXT = Vocab("pre_text", ["type {t} in {a}", "write {t} in {a}", "put {t} in {a}", "in {a} type {t}", "open {a} and type {t}", "go to {a} and write {t}", "type {t} into {a}",
                              "in {a} write down {t}", "write {t} down in {a}", "enter {t} in {a}", "switch to {a} and type {t}", "take {a} and type {t}"], 0.25)
PRE_SCROLL = Vocab("pre_scroll", ["scroll down in {a}", "in {a} scroll down", "scroll {a} down", "scroll up in {a}", "go to {a} and scroll down", "scroll through {a}", "scroll the {a} window",
                                  "open {a} and scroll down", "switch to {a} and scroll up", "scroll down a bit in {a}"], 0.25)
PRE_KEY = Vocab("pre_key", ["save the file in {a}", "undo that in {a}", "make a new document in {a}", "select all in {a}", "in {a} save this", "in {a} start a new one",
                            "go to {a} and undo", "open {a} and make a new file"], 0.25)
TYPEABLE = ["Notes", "TextEdit", "Pages", "Word", "Notepad", "Obsidian", "Notion", "Slack", "Terminal", "Visual Studio Code", "Bear", "Sublime Text", "Cursor", "OneNote", "Sticky Notes"]


def prereq(st: S.State, platform: str, arg: str, rng) -> list[dict]:
    """The implicit first step: nothing when the app is in front, app_focus when it runs, app_open when it is not there."""
    name = S.listed(platform, arg)
    if st.front == name:
        return []
    if name in st.running:
        return [call("app_focus", app=arg)]
    return [call("app_open", app=arg)]


def f_prereq(r: R):
    rng = r.rng
    kind = rng.choices(["text", "scroll", "key"], [50, 30, 20])[0]
    a = pick(rng, [x for x in TYPEABLE if (x in (P.MAC_APPS if r.platform == "macos" else P.WIN_APPS).train + (P.MAC_APPS if r.platform == "macos" else P.WIN_APPS).eval)] or ["Notes"])
    arg = a
    where = rng.random()
    if where < 0.35:
        st = r.state(running=[a], front=a)
    elif where < 0.7:
        st = r.state(running=[a], front=pick(rng, [x for x in ["Finder", "Safari", "Mail", "Terminal"] if x != a]) if r.platform == "macos" else None)
        if st.front == S.listed(r.platform, a):
            st = r.state(running=[a, "Slack"], front="Slack")
    else:
        st = r.state(absent=[a], show_apps=False)
    pre = prereq(st, r.platform, arg, rng)
    mod = "cmd" if r.platform == "macos" else "ctrl"
    if kind == "text":
        t = r.v(TEXT_V)
        core = r.v(PRE_TEXT).format(a=a, t=t)
        act = [call("ui_type", text=t)]
        explicit_open = "open " in core
        if explicit_open and not pre:
            pass
    elif kind == "scroll":
        core = r.v(PRE_SCROLL).format(a=a)
        down = "up" not in core
        mag = 3 if "a bit" in core else 5
        act = [call("ui_scroll", dy=mag if down else -mag)]
    else:
        core = r.v(PRE_KEY).format(a=a)
        ch = "s" if "save" in core else ("z" if "undo" in core else ("a" if "select" in core else "n"))
        act = [call("ui_key", chord=f"{mod}+{ch}")]
    if "open " in core.split(" and ")[0] and pre and pre[0]["name"] == "app_focus" and core.startswith("open"):
        pre = [call("app_open", app=arg)]  # said "open": open it even when it runs (idempotent, as the user asked)
    return dict(cat="prereq", request=r.say(core), target=calls_target(*(pre + act)), state=st)


# ---------------------------------------------------------------- browsers, sites, searches, tabs

SITE_OPEN = Vocab("site_open", ["open {s}", "go to {s}", "pull up {s}", "take me to {s}", "search {s}", "find {s}", "open the {s} website", "navigate to {s}", "show me {s}",
                                "bring up {s}", "visit {s}", "i want to go to {s}", "load {s}", "get me to {s}"], 0.25)
SITE_ON = Vocab("site_on", ["{core} on {b}", "{core} in {b}", "{core} using {b}", "in {b}, {core}", "on {b} {core}", "{core} with {b}", "{core} on the {b} browser"], 0.25)


def spoken_site(r: R, sp: str, dom: str) -> str:
    rng = r.rng
    if dom.endswith(".com") and dom.count(".") == 1 and rng.random() < 0.5 and " " not in sp:
        return sp + " dot com"
    if rng.random() < 0.2:
        return sp + " website"
    return sp


def f_site(r: R):
    rng = r.rng
    sp, dom = r.v(P.SITES).split("|")
    core = r.v(SITE_OPEN).format(s=spoken_site(r, sp, dom))
    args = {"url": dom}
    if rng.random() < 0.55:
        b = r.v(r.browsers)
        core = r.v(SITE_ON).format(core=core, b=b)
        args["browser"] = b
        st = r.state(running=[b] if rng.random() < 0.4 else [], browser=b if rng.random() < 0.3 else None)
    else:
        st = r.state(browser=pick(rng, ["Safari", "Chrome"]) if rng.random() < 0.3 else None)
    return dict(cat="site_browser" if "browser" in args else "site", request=r.say(core), target=calls_target(call("browser_open_url", **args)), state=st)


SEARCH = Vocab("search_frames", ["search for {q}", "search {q}", "google {q}", "look up {q}", "find {q} online", "search the web for {q}", "can you search for {q}", "do a search for {q}",
                                 "look for {q} on google", "search google for {q}", "i want to search {q}"], 0.25)
SEARCH_YT = Vocab("search_yt", ["search youtube for {q}", "find {q} on youtube", "play {q} on youtube", "look up {q} on youtube", "youtube search {q}", "open youtube and search {q}"], 0.25)


def f_search(r: R):
    rng = r.rng
    q = r.v(P.SEARCHES)
    plus = "+".join(q.split())
    b = r.v(r.browsers) if rng.random() < 0.35 else None
    if rng.random() < 0.3:
        core, url = r.v(SEARCH_YT).format(q=q), f"https://www.youtube.com/results?search_query={plus}"
    else:
        core, url = r.v(SEARCH).format(q=q), f"https://www.google.com/search?q={plus}"
    args = {"url": url}
    if b:
        core = r.v(SITE_ON).format(core=core, b=b)
        args["browser"] = b
    return dict(cat="search", request=r.say(core), target=calls_target(call("browser_open_url", **args)), state=r.state())


PAGE_OPEN = Vocab("page_open", ["open {p}", "take me to {p}", "i want to see {p}", "pull up {p}", "show me {p}", "go to {p}", "find {p}", "bring up {p}"], 0.25)


def f_page(r: R):
    p = r.v(P.PAGES)
    words = "+".join(w for w in p.split() if w not in ("the",))
    core = r.v(PAGE_OPEN).format(p=p)
    return dict(cat="page", request=r.say(core), target=calls_target(call("browser_open_url", url=f"https://duckduckgo.com/?q=%5C{words}")), state=r.state())


TAB_CLOSE_NAMED = Vocab("tab_close_named", ["close the {t} tab", "close {t} tab", "close the tab with {t}", "close my {t} tab", "get rid of the {t} tab", "close the {t} dot com tab",
                                            "close all {t} tabs", "shut the {t} tab", "kill the {t} tab", "close {t} page"], 0.25)
TAB_CLOSE_CUR = Vocab("tab_close_cur", ["close this tab", "close the current tab", "close the tab", "close this tab for me", "close the open tab", "shut this tab", "close that tab",
                                        "i request you to close the current tab", "close the tab i am on", "close this page"], 0.25)
TAB_NEW = Vocab("tab_new", ["open a new tab", "new tab", "make a new tab", "open another tab", "start a new tab", "give me a new tab"], 0.25)
TAB_NEXT = Vocab("tab_next", ["go to the next tab", "next tab", "switch to the next tab", "move to the next tab", "go to the tab on the right"], 0.25)
TAB_PREV = Vocab("tab_prev", ["go to the previous tab", "previous tab", "switch to the previous tab", "go back one tab", "go to the tab on the left"], 0.25)
TAB_IDX = Vocab("tab_idx", ["close the {o} tab", "go to the {o} tab", "switch to the {o} tab", "open the {o} tab"], 0.25)
ORD = {1: "first", 2: "second", 3: "third", 4: "fourth", 5: "fifth"}
IN_B = Vocab("in_b", ["{core} on {b}", "{core} in {b}", "{core} on the {b} browser", "on {b} {core}", "in {b}, {core}", "{core} in the {b} window"], 0.25)


def f_tabs(r: R):
    rng = r.rng
    b = r.v(r.browsers)
    use_b = rng.random() < 0.6
    kind = rng.choices(["named", "cur", "new", "next", "prev", "idx"], [38, 22, 10, 7, 6, 17])[0]
    cat = "tab_" + kind
    t = r.v(P.TAB_WORDS)
    tabs = [x for x in S.cb.TABS if t[:4].lower() in (x[0] + x[1]).lower()][:1]
    st_tabs = None
    if kind == "named":
        core, args, tool = r.v(TAB_CLOSE_NAMED).format(t=t), {"match": t}, "browser_tab_close"
    elif kind == "cur":
        core, args, tool = r.v(TAB_CLOSE_CUR), {}, "browser_tab_close"
    elif kind == "new":
        core, args, tool = r.v(TAB_NEW), {}, "browser_tab_new"
    elif kind == "next":
        core, args, tool = r.v(TAB_NEXT), {"relative": "next"}, "browser_tab_switch"
    elif kind == "prev":
        core, args, tool = r.v(TAB_PREV), {"relative": "previous"}, "browser_tab_switch"
    else:
        i = rng.randint(1, 4)
        core = r.v(TAB_IDX).format(o=ORD[i])
        tool = "browser_tab_close" if core.startswith("close") else "browser_tab_switch"
        args = {"index": i}
    if use_b:
        core = r.v(IN_B).format(core=core, b=b)
        args = dict(args, browser=b)
    show = rng.random() < 0.7
    front_is_b = use_b and rng.random() < 0.4 or (not use_b)
    st = r.state(browser=b, show_apps=show) if front_is_b else r.state(running=[b], front=None)
    return dict(cat=cat, request=r.say(core), target=calls_target(call(tool, **args)), state=st)


# ---------------------------------------------------------------- app versus website

APP_CUE = Vocab("app_cue", ["open the {n} app", "open the app of {n}", "launch the {n} application", "start the {n} app", "i want the {n} app", "open {n} the app, not the website"], 0.25)
SITE_CUE = Vocab("site_cue", ["open {n} dot com", "go to the {n} website", "open the {n} site in the browser", "open {n} on the web", "go to {n} dot com", "take me to the {n} web page",
                              "open the website of {n}", "open {n} in the browser, not the app"], 0.25)
BRAND_APP = ["Instagram", "Spotify", "Discord", "Netflix", "WhatsApp", "Slack", "Notion", "Figma", "Zoom", "Telegram", "Twitch", "Reddit", "LinkedIn", "Amazon", "Medium", "Canva"]
BRAND_V = Vocab("brand_app", BRAND_APP, 0.25)
BRAND_DOM = {"Instagram": "instagram.com", "Spotify": "open.spotify.com", "Discord": "discord.com", "Netflix": "netflix.com", "WhatsApp": "web.whatsapp.com", "Slack": "slack.com",
             "Notion": "notion.so", "Figma": "figma.com", "Zoom": "zoom.us", "Telegram": "web.telegram.org", "Twitch": "twitch.tv", "Reddit": "reddit.com",
             "LinkedIn": "linkedin.com", "Amazon": "amazon.in", "Medium": "medium.com", "Canva": "canva.com"}


def f_app_vs_site(r: R):
    n = r.v(BRAND_V)
    if r.rng.random() < 0.5:
        core, tgt, st = r.v(APP_CUE).format(n=n), call("app_open", app=n), r.state(absent=[n], show_apps=False)
        if "not the website" in core:
            pass
    else:
        core = r.v(SITE_CUE).format(n=n.lower())
        tgt = call("browser_open_url", url=BRAND_DOM[n])
        st = r.state()
    return dict(cat="app_vs_site", request=r.say(core), target=calls_target(tgt), state=st)


# ---------------------------------------------------------------- self-corrections

CORR = Vocab("corr", ["{a}, no wait, {b}", "{a}, I mean {b}", "{a}, sorry, {b}", "{a}, no, {b}", "{a}, actually {b}", "{a} uh no {b}", "{a}, oh wait, {b}", "{a}, no no {b}",
                      "{a} I meant {b}", "{a}, scratch that, {b}", "not {a}, {b}", "{a}, hmm, rather {b}", "{a}, wait, make that {b}", "{a} no sorry {b}"], 0.25)


def f_correct_app(r: R):
    rng = r.rng
    verb = rng.choices(["open", "quit", "hide", "focus", "minimize"], [45, 20, 8, 17, 10])[0]
    tool, _ = VERBS[verb]
    head = {"open": ["open", "launch", "start"], "quit": ["close", "quit"], "hide": ["hide"], "focus": ["switch to", "go to", "bring up"], "minimize": ["minimize"]}[verb]
    v = CHEADS[verb]
    a, b = r.app(), r.app()
    for _ in range(30):
        if b != a:
            break
        b = r.app()
    if b == a:
        raise RuntimeError("pool too small")
    h = r.v(v)
    core = r.v(CORR).format(a=f"{h} {a}", b=b) if not r.v(CORR).startswith("not") else f"{h} {b}"
    # "not {a}, {b}" has no head for b: build explicitly
    pat = r.v(CORR)
    if pat.startswith("not"):
        core = f"{h} not {a}, {b}"
    else:
        core = pat.format(a=f"{h} {a}", b=b)
    st = app_state(r, verb, b)
    return dict(cat="self_correct", request=r.say(core), target=calls_target(call(tool, app=b)), state=st)


def f_correct_num(r: R):
    rng = r.rng
    kind = rng.choice(["vol_set", "vol_change", "bright_set", "bright_change"])
    a, b = rng.sample(LEVELS if "set" in kind else DELTAS, 2)
    pat = r.v(CORR)
    if kind == "vol_set":
        base = f"set the volume to {num(rng, a)}"
        core, tgt = pat.format(a=base, b=num(rng, b)), call("audio_set_volume", percent=b)
    elif kind == "bright_set":
        base = f"set the brightness to {num(rng, a)}"
        core, tgt = pat.format(a=base, b=num(rng, b)), call("display_set_brightness", percent=b)
    else:
        up = rng.random() < 0.5
        w = ("volume", "audio_change_volume") if kind == "vol_change" else ("brightness", "display_change_brightness")
        base = f"turn the {w[0]} {'up' if up else 'down'} by {num(rng, a)}"
        core, tgt = pat.format(a=base, b=num(rng, b)), call(w[1], delta=b if up else -b)
    if pat.startswith("not"):
        core = core.replace("not ", "", 1)
        core = f"{base.split(' by ')[0].split(' to ')[0]} {'to' if 'set' in kind else 'by'} {num(rng, b)} not {num(rng, a)}"
    return dict(cat="self_correct", request=r.say(core), target=calls_target(tgt), state=r.state())


NOT_SITE = Vocab("not_site", ["not {p} {s}", "not the {s} app", "not the {s} application", "not {s} the app", "not the {p} {s} page", "not {s} dot app", "not the mobile {s}",
                              "not the old {s}", "not {s} the store", "not the {s} desktop app", "not google {s}"], 0.25)
SITE_PREFIX = ["subreddit", "sub", "the sub", "the official", "mobile", "the free", "the beta"]
WANT = Vocab("want_site", ["i just wanted {s}, {n}", "i wanted {s}, {n}", "i meant {s}, {n}", "open {s}, {n}", "go to {s}, {n}", "i want {s}, {n}", "no, {s}, {n}", "just {s}, {n}",
                           "i said {s}, {n}", "take me to {s}, {n}"], 0.25)


def f_correct_site(r: R):
    rng = r.rng
    sp, dom = r.v(P.SITES).split("|")
    s = sp.title() if rng.random() < 0.5 else sp
    n = r.v(NOT_SITE).format(p=pick(rng, SITE_PREFIX), s=s)
    core = r.v(WANT).format(s=s, n=n)
    st = r.state(browser=pick(rng, ["Safari", "Chrome"]) if rng.random() < 0.3 else None)
    return dict(cat="self_correct_site", request=r.say(core, plain=0.1, lead=False), target=calls_target(call("browser_open_url", url=dom)), state=st)


def f_correct_browser(r: R):
    rng = r.rng
    b1, b2 = r.v(r.browsers), r.v(r.browsers)
    for _ in range(30):
        if b1 != b2:
            break
        b2 = r.v(r.browsers)
    if b1 == b2:
        raise RuntimeError("pool too small")
    sp, dom = r.v(P.SITES).split("|")
    pat = r.v(CORR)
    core = pat.format(a=f"open {sp} on {b1}", b=f"on {b2}") if not pat.startswith("not") else f"open {sp} on {b2}, not {b1}"
    return dict(cat="self_correct_browser", request=r.say(core), target=calls_target(call("browser_open_url", url=dom, browser=b2)), state=r.state())


# ---------------------------------------------------------------- Trash, bin, recycle bin

BIN_WORDS_MAC = Vocab("bin_mac", ["trash", "the trash", "bin", "the bin", "bin app", "the bin app", "dustbin", "the dustbin", "trash can", "the recycle bin", "recycle bin", "recycling bin",
                                  "the garbage", "rubbish bin", "the waste bin", "the trash folder", "the bin folder"], 0.25)
BIN_FR = Vocab("bin_frames", ["open {b}", "show me {b}", "go to {b}", "let me see {b}", "check {b}", "bring up {b}", "can you open {b}", "look inside {b}", "open up {b}", "what is in {b}"], 0.25)


def f_trash(r: R):
    b = r.v(BIN_WORDS_MAC)
    core = r.v(BIN_FR).format(b=b)
    path = "~/.Trash" if r.platform == "macos" else "recycle bin"
    return dict(cat="trash", request=r.say(core), target=calls_target(call("file_open", path=path)), state=r.state())


# ---------------------------------------------------------------- complaints

COMPLAIN_CLOSE_TAB = Vocab("c_close_tab", ["you didn't close my {b} tab as i asked you to", "you did not close the {b} tab", "it didn't close the {b} tab", "the {b} tab is still open",
                                           "i asked you to close the {b} tab", "you didn't close the tab", "you never closed the {b} tab", "the tab is still there, close it",
                                           "you were supposed to close the tab on {b}"], 0.25)
COMPLAIN_OPEN = Vocab("c_open", ["you didn't open {a}", "i asked you to open {a}", "{a} is not open", "you did not open {a} as i asked", "it never opened {a}", "{a} did not open, please open it"], 0.25)
COMPLAIN_SEARCH = Vocab("c_search", ["you didn't search {s} on {b}", "i asked you to search {s} on {b}", "no, i asked if you could search {s} on {b}", "you did not open {s} on {b}",
                                     "it went to the wrong browser, open {s} on {b}", "sorry, this went to the default browser, i want {s} explicitly on {b}",
                                     "i said {b}, open {s} there"], 0.25)
COMPLAIN_SCROLL = Vocab("c_scroll", ["none of your actions were registered, could you please scroll", "you didn't scroll", "it did not scroll", "nothing scrolled, try again",
                                     "i asked you to scroll", "the page did not move, scroll it again"], 0.25)
COMPLAIN_QUIT = Vocab("c_quit", ["you didn't close {a}", "{a} is still open, i asked you to close it", "i asked you to close {a}", "you did not quit {a}", "why is {a} still open, close it"], 0.25)
COMPLAIN_MIN = Vocab("c_min", ["you didn't minimize {a}", "{a} is still on the screen, minimize it", "i asked you to minimize {a}", "it did not minimize {a}"], 0.25)
RETRY = Vocab("retry", ["try again", "could you please try again", "that did not work, try again", "do it again", "once more please", "again", "can you try that one more time",
                        "that failed, please retry", "it didn't work, do that again"], 0.25)
PERM_MSG = "Automation permission for {b} has not been granted yet; run nf-exec-mac --request-permissions"
SORRY_ASK = Vocab("sorry_ask", ["that is not what i asked", "no, i didn't ask for that", "you got it wrong", "that's not what i wanted", "wrong one", "no no not that one"], 0.25)
NEVER_ASKED = Vocab("never_asked", ["i never asked it to close", "i never asked you to close that", "i didn't ask you to close it", "who told you to close it", "i did not ask you to quit it",
                                    "i never said close"], 0.25)


def f_complaint(r: R):
    rng = r.rng
    kind = rng.choices(["tab", "open", "search", "scroll", "quit", "min", "retry_fail", "retry_perm", "retry_bare", "wrong", "never"],
                       [16, 10, 10, 8, 8, 5, 10, 8, 6, 6, 8])[0]
    plat = r.platform
    if kind == "tab":
        b = r.v(r.browsers)
        core = r.v(COMPLAIN_CLOSE_TAB).format(b=b)
        st = r.state(browser=b)
        recent = None
        if rng.random() < 0.5:
            recent = [S.recent_item("window_close", {}, True, "Closed the front window")] if rng.random() < 0.5 else [S.recent_item("app_focus", {"app": b}, True, f"Focused {b}")]
        args = {"browser": b} if "{b}" in r.v(COMPLAIN_CLOSE_TAB) or rng.random() < 0.5 else {}
        if "{b}" not in "".join(COMPLAIN_CLOSE_TAB.train + COMPLAIN_CLOSE_TAB.eval) or b in core:
            args = {"browser": b}
        else:
            args = {}
        return dict(cat="complaint_tab", request=r.say(core, lead=False), target=calls_target(call("browser_tab_close", **args)), state=st, recent=recent)
    if kind == "open":
        a = r.app()
        st = r.state(absent=[a], show_apps=False)
        return dict(cat="complaint_open", request=r.say(r.v(COMPLAIN_OPEN).format(a=a), lead=False), target=calls_target(call("app_open", app=a)), state=st,
                    recent=[S.recent_item("app_focus", {"app": a}, False, f"no running application matches '{a}'")] if rng.random() < 0.4 else None)
    if kind == "search":
        b = r.v(r.browsers)
        sp, dom = r.v(P.SITES).split("|")
        core = r.v(COMPLAIN_SEARCH).format(s=sp, b=b)
        other = pick(rng, [x for x in ["Safari", "Chrome", "Comet", "Firefox"] if x != b])
        rec = [S.recent_item("browser_open_url", {"url": dom}, True, f"Opened {dom} in the default browser")] if rng.random() < 0.6 else None
        return dict(cat="complaint_search", request=r.say(core, lead=False), target=calls_target(call("browser_open_url", url=dom, browser=b)), state=r.state(), recent=rec)
    if kind == "scroll":
        down = rng.random() < 0.7
        core = r.v(COMPLAIN_SCROLL)
        return dict(cat="complaint_scroll", request=r.say(core, lead=False), target=calls_target(call("ui_scroll", dy=5 if down else -5)), state=r.state(),
                    recent=[S.recent_item("ui_scroll", {"dy": 10, "ref": "#1"}, False, "unknown element ref '#1'")] if rng.random() < 0.4 else None)
    if kind in ("quit", "min"):
        a = r.app()
        voc, tool = (COMPLAIN_QUIT, "app_quit") if kind == "quit" else (COMPLAIN_MIN, "window_minimize")
        st = r.state(running=[a])
        return dict(cat="complaint_" + kind, request=r.say(r.v(voc).format(a=a), lead=False), target=calls_target(call(tool, app=a)), state=st)
    if kind in ("retry_fail", "retry_perm", "retry_bare"):
        if kind == "retry_bare":
            return dict(cat="complaint_retry", request=r.say(r.v(RETRY), lead=False), target=ask(pick(rng, ["What should I try again?", "Try what again?", "Which request should I repeat?"])), state=r.state())
        which = rng.choice(["tab", "open", "min", "vol"])
        if which == "tab":
            b = r.v(r.browsers)
            m = r.v(P.TAB_WORDS)
            c = ("browser_tab_close", {"browser": b, "match": m})
        elif which == "open":
            a = r.app()
            c = ("app_open", {"app": a})
        elif which == "min":
            a = r.app()
            c = ("window_minimize", {"app": a})
        else:
            n = pick(rng, DELTAS)
            c = ("audio_change_volume", {"delta": -n})
        if kind == "retry_perm":
            b = c[1].get("browser") or r.v(r.browsers)
            c = ("browser_tab_close", {"browser": b, "match": r.v(P.TAB_WORDS)})
            rec = [S.recent_item(c[0], c[1], False, PERM_MSG.format(b=b))]
            txt = pick(rng, [f"{b} has not given me permission to control its tabs yet. Please allow it in Privacy and Security, then ask again.",
                             f"I can't close tabs in {b} until it is allowed under Automation in System Settings." if plat == "macos" else f"I can't control {b} yet. Please allow it, then ask again."])
            return dict(cat="complaint_perm", request=r.say(r.v(RETRY), lead=False), target=reply(txt), state=r.state(browser=b), recent=rec)
        rec = [S.recent_item(c[0], c[1], False, pick(rng, ["the app did not respond", "timed out waiting for the window", "no window to act on"]))]
        return dict(cat="complaint_retry", request=r.say(r.v(RETRY), lead=False), target=calls_target(call(c[0], **c[1])), state=r.state(), recent=rec)
    if kind == "wrong":
        return dict(cat="complaint_wrong", request=r.say(r.v(SORRY_ASK), lead=False), target=ask(pick(rng, ["Sorry about that. What would you like me to do?", "Sorry. What should I do instead?", "What did you want instead?"])),
                    state=r.state())
    a = r.app()
    rec = [S.recent_item(pick(rng, ["app_quit", "window_close"]), {"app": a}, True, f"Closed {a}")]
    rec[0]["call"]["arguments"] = {"app": a}
    name = "the window" if rec[0]["call"]["name"] == "window_close" else a
    return dict(cat="complaint_never", request=r.say(r.v(NEVER_ASKED), lead=False), target=ask(f"Sorry about that. Should I reopen {a}?"), state=r.state(absent=[a]), recent=rec)


# ---------------------------------------------------------------- vague, off-task, farewells, friendly replies

FAREWELL = Vocab("farewell", ["i'm out", "i am out", "i'm done", "i am done", "bye", "bye bye", "see you", "see you later", "good night", "that's all", "that's it for today", "i'm going now",
                              "talk to you later", "okay i'm done for today", "i'm leaving", "i'm off now", "catch you later", "let's call it a day", "i'm heading out", "i'll be back",
                              "that will be all", "ok bye", "alright i'm out of here", "time for me to go", "thanks, i'm done", "okay we're done here", "good bye", "ta ta", "so i'm off"], 0.25)
FAREWELL_R = ["Okay, see you later.", "Alright, I'm here when you need me.", "Okay, take care.", "Sure, just say when you're back.", "See you later.", "Okay, good night.", "Bye for now."]
SING = Vocab("sing", ["oh helm nan na na na na na", "la la la la", "doo doo doo", "hmm hmm hmm hmm", "na na na na na na", "la la laaa", "tra la la la", "do re mi fa so", "oh oh oh oh oh",
                      "happy birthday to you", "mm mm mm", "dum dum dee dum", "yeah yeah yeah", "baby baby oh", "oh oh na na"], 0.25)
SING_R = ["Okay. Tell me when you want something done.", "Sounds good. I'm here when you need me.", "Okay, I'm listening.", "Nice. Let me know what to do next."]
MUSE = Vocab("muse", ["so yeah i think so", "okay moving forward", "anyways moving forward", "yeah all right um moving forward", "i mean obviously it's fine", "you know what i mean",
                      "that was reels anyways", "okay that is something we have to work upon", "i will do it myself", "okay i'll do it myself", "let me think", "hold on a second",
                      "wait a moment", "never mind", "forget it", "no it's fine", "hmm let me see", "that's interesting", "this is taking forever", "okay i see", "right so", "huh",
                      "yeah that makes sense", "okay cool", "so basically", "let's see what happens", "interesting"], 0.25)
MUSE_R = ["Okay.", "Okay, take your time.", "Alright.", "Sure, I'm here.", "Okay, let me know what's next.", "Okay, just say when."]
THANKS = Vocab("thanks", ["thanks", "thank you", "thank you so much", "thanks a lot", "great, thanks", "perfect, thank you", "nice, thanks", "that works, thanks", "awesome thank you"], 0.25)
THANKS_R = ["You're welcome.", "Anytime.", "Happy to help.", "Glad that worked."]
UNFINISHED = Vocab("unfinished", ["please", "i ask you to please o", "could you", "can you please", "uh could you please", "i want you to", "so could you just", "okay now please",
                                  "and also could you", "i think you should"], 0.25)
UNFINISHED_R = ["What would you like me to do?", "Sure, what should I do?", "What do you want me to do?", "Go ahead, what's the request?"]
DOUBT = Vocab("doubt", ["i think you don't know about scrolling right now if i'm not wrong", "do you even know how to scroll", "can you scroll at all", "you can't scroll right",
                        "i don't think you can close tabs", "i guess you don't know how to do that", "you don't know how to close tabs do you", "can you even minimize windows"], 0.25)
DOUBT_R = {"scroll": "I can scroll. Tell me which way, or say scroll down or scroll up.", "tab": "I can close tabs. Tell me which tab, or say close this tab.",
           "min": "I can minimize windows. Tell me which app, or say minimize this window.", "other": "I can try. Tell me what you want done."}
SENDQ = Vocab("sendq", ["can you send messages", "do you know how to send a message", "can you even send texts", "i think you can't send messages right", "are you able to send a message",
                        "can you send things on whatsapp", "you can send messages right", "do you send messages"], 0.25)
SENDQ_R = ["Yes. Tell me what to send and to whom.", "I can. Say send, then the message and the name.", "Yes, I can. Who should I send it to?"]
GREET = Vocab("greet", ["hello", "hi nightfoll", "hey there", "good morning", "good evening", "good afternoon", "are you there", "can you hear me", "hey nightfoll are you listening",
                        "hi there", "namaste", "hello nightfoll", "testing testing", "is this working"], 0.25)
GREET_R = ["Ready when you are.", "Hi. What can I do?", "I'm here.", "Yes, I can hear you.", "Hello. What should I do?"]
HOW = Vocab("how", ["how are you", "how's it going", "what's up", "how are you doing today", "what can you do", "what can you help me with", "who are you", "what are you"], 0.25)
HOW_R = {"how": ["Ready when you are.", "Doing well. What can I do for you?"], "what": ["I can open and close apps, tabs and windows, change volume and brightness, scroll, click and type for you.", "I control your computer by voice: apps, tabs, settings, typing and messages."]}


def f_offtask(r: R):
    rng = r.rng
    k = rng.choices(["farewell", "sing", "muse", "thanks", "unfinished", "doubt", "sendq", "greet", "how"], [22, 8, 14, 8, 9, 8, 6, 10, 6])[0]
    st = r.state(running=[r.app()] if rng.random() < 0.7 else [])
    if k == "farewell":
        core, t = r.v(FAREWELL), reply(pick(rng, FAREWELL_R))
    elif k == "sing":
        core, t = r.v(SING), reply(pick(rng, SING_R))
    elif k == "muse":
        core, t = r.v(MUSE), reply(pick(rng, MUSE_R))
    elif k == "thanks":
        core, t = r.v(THANKS), reply(pick(rng, THANKS_R))
    elif k == "unfinished":
        core, t = r.v(UNFINISHED), ask(pick(rng, UNFINISHED_R) if "?" in "".join(UNFINISHED_R) else "What should I do?")
        t = ask(pick(rng, UNFINISHED_R))
    elif k == "doubt":
        core = r.v(DOUBT)
        key = "scroll" if "scroll" in core else ("tab" if "tab" in core else ("min" if "minimize" in core else "other"))
        t = reply(DOUBT_R[key])
    elif k == "sendq":
        core, t = r.v(SENDQ), reply(pick(rng, SENDQ_R))
        t = reply(pick(rng, [x for x in SENDQ_R if "?" not in x]) if rng.random() < 0.7 else "Yes, I can send messages. Who should I send it to?")
    elif k == "greet":
        core, t = r.v(GREET), reply(pick(rng, GREET_R))
    else:
        core = r.v(HOW)
        t = reply(pick(rng, HOW_R["what" if core.startswith(("what can", "who", "what are")) else "how"]))
    if t["kind"] == "no_tool" and "?" in t["text"]:
        t = ask(t["text"])
    return dict(cat="offtask_" + k, request=r.say(core, indian=False, plain=0.3, lead=False), target=t, state=st)


# ---------------------------------------------------------------- scrolling

SCR_DIR = Vocab("scr_dir", ["scroll {d}", "scroll {d} please", "could you scroll {d}", "scroll the page {d}", "scroll it {d}", "go {d} a bit", "scroll {d} for me", "scroll {d} the page",
                            "move the page {d}", "scroll {d} the screen"], 0.25)
SCR_BARE = Vocab("scr_bare", ["scroll", "scroll for me", "could you scroll for me", "please scroll", "scroll the page", "scroll it", "i want you to scroll", "can you scroll the page"], 0.25)
SCR_REEL = Vocab("scr_reel", ["next reel", "go to the next reel", "show me the next reel", "scroll to the next reel", "next video", "play the next video", "scroll a reel for me",
                              "i want to view the next one", "scroll to the next video", "next short", "swipe to the next reel", "scroll the reels for me", "move to the next post",
                              "skip to the next reel", "scroll down to the next video"], 0.25)
SCR_PREV = Vocab("scr_prev", ["previous reel", "go back to the last reel", "go to the previous video", "scroll back to the last reel", "the reel before this", "previous short"], 0.25)
SCR_END = Vocab("scr_end", ["scroll to the top", "go to the top of the page", "take me to the top", "scroll all the way up", "jump to the top"], 0.25)
SCR_BOT = Vocab("scr_bot", ["scroll to the bottom", "go to the bottom of the page", "take me to the bottom", "scroll all the way down", "jump to the bottom"], 0.25)
SCR_AMT = Vocab("scr_amt", ["scroll {d} a bit", "scroll {d} a little", "scroll {d} slightly", "scroll {d} just a bit"], 0.25)
SCR_LOT = Vocab("scr_lot", ["scroll {d} a lot", "scroll {d} a long way", "scroll {d} far", "scroll {d} quickly by a lot"], 0.25)
SCR_SIDE = Vocab("scr_side", ["scroll {d}", "scroll to the {d}", "pan {d}", "scroll {d} a bit"], 0.25)
SCR_APP = Vocab("scr_app", ["scroll the {a} page", "scroll the {a} feed", "scroll down the {a} page", "scroll {a}", "scroll through {a}", "could you scroll the {a} page"], 0.25)


def f_scroll(r: R):
    rng = r.rng
    k = rng.choices(["dir", "bare", "reel", "prev", "top", "bot", "amt", "lot", "side", "app"], [20, 14, 18, 5, 5, 5, 7, 4, 5, 17])[0]
    mod = "cmd" if r.platform == "macos" else "ctrl"
    up = rng.random() < 0.4
    d = "up" if up else "down"
    sgn = -1 if up else 1
    if k == "dir":
        core, c = r.v(SCR_DIR).format(d=d), call("ui_scroll", dy=5 * sgn)
    elif k == "bare":
        core, c = r.v(SCR_BARE), call("ui_scroll", dy=5)
    elif k == "reel":
        core, c = r.v(SCR_REEL), call("ui_scroll", dy=10)
    elif k == "prev":
        core, c = r.v(SCR_PREV), call("ui_scroll", dy=-10)
    elif k == "top":
        core, c = r.v(SCR_END), call("ui_key", chord=f"{mod}+up" if r.platform == "macos" else "ctrl+home")
    elif k == "bot":
        core, c = r.v(SCR_BOT), call("ui_key", chord=f"{mod}+down" if r.platform == "macos" else "ctrl+end")
    elif k == "amt":
        core, c = r.v(SCR_AMT).format(d=d), call("ui_scroll", dy=3 * sgn)
    elif k == "lot":
        core, c = r.v(SCR_LOT).format(d=d), call("ui_scroll", dy=15 * sgn)
    elif k == "side":
        left = rng.random() < 0.5
        core, c = r.v(SCR_SIDE).format(d="left" if left else "right"), call("ui_scroll", dx=-5 if left else 5)
    else:
        a = pick(rng, ["Instagram", "Reddit", "YouTube", "Twitter", "Facebook", "LinkedIn", "Netflix", "Amazon", "Hacker News", "Medium"])
        core, c = r.v(SCR_APP).format(a=a), call("ui_scroll", dy=5)
    st = r.state(browser=pick(rng, ["Safari", "Chrome"]) if k in ("reel", "prev", "app", "top", "bot") else None)
    return dict(cat="scroll_" + k, request=r.say(core), target=calls_target(c), state=st)


# ---------------------------------------------------------------- the basics from the regression suite (settings, volume, windows, toggles)

BASIC_SET_APP = Vocab("set_app", ["open a settings app", "open the settings", "open settings", "open the settings app", "could you open settings app", "launch settings", "open the system settings",
                                  "i want the settings app", "open up the settings app"], 0.25)
BASIC_WIN = Vocab("basic_win", ["minimize this window", "minimize the window which is on right now", "minimize the window i am on", "close this window", "maximize this window",
                                "maximize the window", "close the current window", "minimise the window", "make this window bigger", "shrink this window", "close the front window"], 0.25)
VOLP = Vocab("volp", ["turn the volume {d} by {n} percent", "{d2} the volume by {n} percent", "make the volume {n} percent {w}", "{d} the volume by {n}", "volume {d} {n} percent",
                      "can you {d2} the sound by {n} percent", "bring the volume {d} by {n}", "{d2} the sound level by {n}"], 0.25)
BRP = Vocab("brp", ["{d2} the brightness by {n} percent", "turn the brightness {d} by {n} percent", "make the screen {n} percent {w}", "{d} the brightness by {n}", "{d2} the screen brightness by {n} percent"], 0.25)
TOG_F = Vocab("tog_f", ["turn {o} the {f}", "switch {o} the {f}", "{o2} the {f}", "can you turn {o} {f}", "put the {f} {o}", "set the {f} {o}"], 0.25)
FEATS = [("wifi", ["wifi", "wi-fi", "wireless"]), ("bluetooth", ["bluetooth", "bluetooth connection"]), ("do_not_disturb", ["do not disturb", "do not disturb mode"]),
         ("airplane_mode", ["airplane mode", "flight mode"])]
DARKP = Vocab("darkp", ["turn the dark mode into light mode", "switch to {m} mode", "turn on {m} mode", "make it {m} mode", "go {m}", "change to {m} mode", "enable {m} mode", "turn the screen to {m} mode"], 0.25)
MISCP = Vocab("miscp", ["lock the screen", "take a screenshot", "take a screenshot of this window", "pause the music", "skip this song", "play the previous song", "mute the sound", "unmute the sound",
                        "put the computer to sleep", "play the music", "take a screen shot", "lock my computer", "go to sleep", "stop the music"], 0.25)
MISC_T = {"lock the screen": ("system_lock", {}), "take a screenshot": ("system_screenshot", {"target": "screen"}), "take a screenshot of this window": ("system_screenshot", {"target": "window"}),
          "pause the music": ("media_play_pause", {}), "skip this song": ("media_next", {}), "play the previous song": ("media_previous", {}), "mute the sound": ("audio_mute", {"muted": True}),
          "unmute the sound": ("audio_mute", {"muted": False}), "put the computer to sleep": ("system_sleep", {}), "play the music": ("media_play_pause", {}),
          "take a screen shot": ("system_screenshot", {"target": "screen"}), "lock my computer": ("system_lock", {}), "go to sleep": ("system_sleep", {}), "stop the music": ("media_play_pause", {})}
PANES_B = [("bluetooth", ["bluetooth"]), ("wifi", ["wifi", "wi-fi"]), ("sound", ["sound", "audio"]), ("displays", ["display", "displays"]), ("notifications", ["notification"]),
           ("battery", ["battery"]), ("keyboard", ["keyboard"]), ("privacy", ["privacy"]), ("software_update", ["software update", "update"]), ("storage", ["storage"])]
PANE_FR = Vocab("pane_fr", ["open {p} settings", "take me to the {p} settings", "show the {p} settings", "open the settings for {p}", "go to {p} settings", "i want the {p} settings"], 0.25)


def f_basic(r: R):
    rng = r.rng
    k = rng.choices(["setapp", "win", "vol", "bright", "toggle", "dark", "misc", "pane", "volset", "briset"], [8, 14, 14, 8, 12, 8, 14, 8, 6, 4])[0]
    mac = r.platform == "macos"
    if k == "setapp":
        return dict(cat="basic_settings_app", request=r.say(r.v(BASIC_SET_APP)), target=calls_target(call("app_open", app="System Settings" if mac else "Settings")), state=r.state())
    if k == "win":
        core = r.v(BASIC_WIN)
        tool = "window_minimize" if ("minim" in core or "shrink" in core) else ("window_maximize" if ("maxim" in core or "bigger" in core) else "window_close")
        return dict(cat="basic_window", request=r.say(core), target=calls_target(call(tool)), state=r.state())
    if k in ("vol", "bright"):
        up, n = rng.random() < 0.5, pick(rng, DELTAS)
        pat = r.v(VOLP if k == "vol" else BRP)
        core = pat.format(d="up" if up else "down", d2="increase" if up else "reduce", n=num(rng, n), w="louder" if up else ("quieter" if k == "vol" else "dimmer"))
        if k == "bright" and up:
            core = core.replace("louder", "brighter")
        if "make the screen" in core and k == "bright":
            core = core.replace("quieter", "dimmer")
        return dict(cat="basic_" + k, request=r.say(core), target=calls_target(call("audio_change_volume" if k == "vol" else "display_change_brightness", delta=n if up else -n)), state=r.state())
    if k in ("volset", "briset"):
        n = pick(rng, LEVELS)
        core = rng.choice([f"set the {'volume' if k == 'volset' else 'brightness'} to {num(rng, n)} percent", f"{'volume' if k == 'volset' else 'brightness'} at {num(rng, n)}",
                           f"make the {'volume' if k == 'volset' else 'brightness'} {num(rng, n)} percent"])
        return dict(cat="basic_" + k, request=r.say(core), target=calls_target(call("audio_set_volume" if k == "volset" else "display_set_brightness", percent=n)), state=r.state())
    if k == "toggle":
        feat, names = pick(rng, FEATS)
        on = rng.random() < 0.5
        pat = r.v(TOG_F)
        nm = pick(rng, names)
        core = pat.format(o="on" if on else "off", o2="enable" if on else "disable", f=nm)
        if pat.startswith("put") or pat.startswith("set"):
            core = f"{'put' if pat.startswith('put') else 'set'} the {nm} {'on' if on else 'off'}"
        return dict(cat="basic_toggle", request=r.say(core), target=calls_target(call("system_toggle", feature=feat, enabled=on)), state=r.state())
    if k == "dark":
        light = rng.random() < 0.5
        core = r.v(DARKP).format(m="light" if light else "dark")
        if core.startswith("turn the dark mode into"):
            light = True
        return dict(cat="basic_dark", request=r.say(core), target=calls_target(call("display_set_dark_mode", enabled=not light)), state=r.state())
    if k == "pane":
        pane, names = pick(rng, PANES_B)
        return dict(cat="basic_pane", request=r.say(r.v(PANE_FR).format(p=pick(rng, names))), target=calls_target(call("settings_open", pane=pane)), state=r.state())
    core = r.v(MISCP)
    t, a = MISC_T[core]
    return dict(cat="basic_misc", request=r.say(core), target=calls_target(call(t, **a)), state=r.state())


# ---------------------------------------------------------------- clicks on what is on the screen

CLICK_V = Vocab("click_v", ["click on {x}", "hit on {x}", "press {x}", "tap on {x}", "click {x}", "hit {x}", "select {x}", "go ahead and click {x}", "could you click on {x}", "hit the {x} for me"], 0.25)
CLICK_X = Vocab("click_x", ["done", "not now", "the first recent update", "the like button on this video", "the reply button", "the search icon", "the three dots", "ok", "cancel", "continue",
                            "next", "the profile icon", "the settings gear", "the close button", "accept", "sign in", "the share button", "subscribe", "the play button", "skip ad",
                            "the heart icon", "updates", "the comment box", "the first result", "the second link", "the download button", "the menu icon", "save", "the blue button",
                            "allow", "later", "remind me tomorrow", "the back arrow", "the notification bell", "the plus button", "the camera icon", "follow", "the last message"], 0.25)


def f_click(r: R):
    x = r.v(CLICK_X)
    core = r.v(CLICK_V).format(x=x)
    return dict(cat="screen_click", request=r.say(core), target=calls_target(call("ui_click", ref=f"screen:{x}")), state=r.state())


def f_chat_open(r: R):
    rng = r.rng
    n = r.v(P.NAMES)
    app = r.v(P.MSG_APPS)
    core = pick(rng, [f"open the chat called {n} in {app}", f"open {n} chat", f"open the {n} chat in {app}", f"open my chat with {n}", f"go to the chat with {n}", f"open {n}'s chat"])
    st = r.state(running=[app], front=app)
    return dict(cat="chat_open", request=r.say(core), target=calls_target(call("ui_click", ref=f"screen:the {n} chat")), state=st)


# ---------------------------------------------------------------- driver

FAMILIES = [
    (f_app_verb, 1500), (f_chain, 900), (f_list_same, 250), (f_prereq, 400), (f_site, 400), (f_search, 230), (f_page, 110), (f_tabs, 520), (f_app_vs_site, 200),
    (f_correct_app, 320), (f_correct_num, 140), (f_correct_site, 160), (f_correct_browser, 100), (f_trash, 170), (f_complaint, 560), (f_offtask, 520), (f_scroll, 420),
    (f_basic, 480), (f_click, 220), (f_chat_open, 60),
]


def generate(rng: random.Random, mode: str, scale: float) -> list[dict]:
    items = []
    for fn, n in FAMILIES:
        k = max(1, round(n * scale * (1.0 if mode == "train" else 0.13)))
        got, tries = 0, 0
        seen = set()
        while got < k and tries < k * 12:
            tries += 1
            r = R(rng, mode, "macos" if rng.random() < 0.72 else "windows")
            try:
                it = fn(r)
            except RuntimeError:
                continue
            if it["request"] in seen:
                continue
            seen.add(it["request"])
            it["platform"] = r.platform
            it["family"] = fn.__name__[2:]
            items.append(dict(it, mode=mode))
            got += 1
    return items


def build(seed: int, scale: float) -> tuple[list[dict], dict]:
    rng = random.Random(seed)
    items = generate(rng, "train", scale) + generate(rng, "eval", scale)
    reqs = [S.render_req(it["state"], it["request"], it.get("recent")) for it in items]
    rendered = C.render(reqs)
    rows = []
    for it, rd in zip(items, rendered):
        rows.append(C.make_row("demo_patterns", it["cat"], it["platform"], "eval" if it["mode"] == "eval" else "train", rd, it["request"], it["target"], family=it["family"]))
    kept = C.finalize(rows, seed)
    return kept, dict(C.finalize.dropped)  # type: ignore[attr-defined]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--scale", type=float, default=1.0)
    ap.add_argument("--out", default=str(C.OUT / "demo_patterns.jsonl"))
    a = ap.parse_args()
    rows, dropped = build(a.seed, a.scale)
    C.write_jsonl(Path(a.out), rows)
    info = C.split_counts(rows)
    info["dropped"] = dropped
    Path(a.out).with_suffix(".counts.json").write_text(json.dumps(info, indent=1, sort_keys=True))
    print(json.dumps({k: info[k] for k in ("rows", "by_split", "by_target", "dropped")}, indent=1))
    print(Counter(r["category"] for r in rows).most_common())


if __name__ == "__main__":
    main()

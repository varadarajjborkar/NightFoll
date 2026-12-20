#!/usr/bin/env python3
"""phone_commands.jsonl: spoken phone commands for the planner (platform android), the part of docs/design/android.md section 6 that the Android share of
ml-train (nf_android: swipes, navigation, app opens, long presses, volume, media) does not cover: likes, saves, follows, shares and comments by voice,
"doomscroll" requests, several videos at once and short chains of open, scroll and react.

Rows follow the Android share's format (no `system` field: `data_plan.build_messages` renders `planner_system(android, context)` from the device context;
the user message is the spoken request), source `nightfoll-android`, tag `phone_commands`. Calls are checked against spec/proposals/tools.0.4.0-android.json.
Convention: `ui_swipe.direction` is the way the finger moves (next video = up), a button that is not on the ref list is `screen:<description>`.

  python3 -I ml/data/planner_v3/build_phone_commands.py [--n 1400] [--seed 0]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import re
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common as C  # noqa: E402
from common import Vocab, core, disfluent, h32, norm, pick  # noqa: E402
from nf_train.toolcalls import ToolCall, tool_index, validate_call  # noqa: E402

SPEC = json.load(open(C.REPO / "spec" / "proposals" / "tools.0.4.0-android.json"))
INDEX = tool_index(SPEC)

PHONES = [("Pixel 8 Pro", "1344x2992"), ("Pixel 7", "1080x2400"), ("Pixel 6a", "1080x2400"), ("Galaxy S23", "1080x2340"), ("Galaxy A54", "1080x2340"), ("OnePlus 11", "1440x3216"),
          ("Redmi Note 12", "1080x2400"), ("Moto G Power", "720x1600"), ("Nothing Phone (2)", "1080x2412"), ("Pixel 8", "1080x2400"), ("Galaxy M34", "1080x2340"), ("Realme 11", "1080x2400")]
FEED = Vocab("ph_feed_apps", ["Instagram", "YouTube", "YouTube Shorts", "TikTok", "Facebook", "Snapchat", "Reddit", "Moj", "ShareChat", "Threads", "Pinterest", "LinkedIn"], 0.25)
OTHER = Vocab("ph_other_apps", ["WhatsApp", "Gmail", "Google Maps", "Spotify", "Settings", "Camera", "Photos", "Play Store", "Telegram", "Netflix", "Calculator", "Clock", "Messages",
                                "Amazon", "Flipkart", "Paytm", "Swiggy", "Zomato", "Hotstar", "Notes", "Calendar", "Uber", "Duolingo", "Truecaller", "PhonePe", "Chrome"], 0.25)

THIS = ["this video", "this reel", "this", "this one", "this short", "this post", "it", "this clip", "the video"]
LIKE_F = Vocab("ph_like", ["like {t}", "hit like on {t}", "give {t} a like", "smash the like button", "double tap to like {t}", "tap the heart on {t}", "can you like {t}",
                           "i want to like {t}", "like {t} for me", "press like", "drop a like on {t}", "heart {t}", "like {t} please", "give a like"], 0.25)
SAVE_F = Vocab("ph_save", ["save {t}", "bookmark {t}", "save {t} for later", "add {t} to my saved", "tap the save button", "can you save {t}", "keep {t} in saved", "bookmark it"], 0.25)
FOLLOW_F = Vocab("ph_follow", ["follow this account", "follow the creator", "follow them", "hit follow", "follow this guy", "tap follow", "follow this page", "i want to follow this account"], 0.25)
SHARE_F = Vocab("ph_share", ["share {t}", "open the share sheet", "i want to share {t}", "tap share", "hit the share button", "share {t} with someone", "can you share {t}"], 0.25)
COMM_F = Vocab("ph_comments", ["open the comments", "show me the comments", "let me see the comments", "open comments", "what are people saying", "tap the comment button", "read the comments"], 0.25)
UNLIKE_F = Vocab("ph_unlike", ["unlike {t}", "remove my like", "take my like back", "undo the like", "unlike it"], 0.25)
NEXT_F = Vocab("ph_next", ["next reel", "next video", "next short", "skip this one", "skip this video", "move on to the next one", "swipe up", "go to the next reel", "show me the next video",
                           "next", "skip it", "another one", "scroll to the next video", "play the next reel", "that's boring, next", "skip to the next one"], 0.25)
PREV_F = Vocab("ph_prev", ["previous reel", "previous video", "go back one video", "the last video again", "swipe down", "go to the previous reel", "show me the one before", "back to the last one"], 0.25)
DOOM_F = Vocab("ph_doom", ["start scrolling", "keep scrolling", "doomscroll for me", "scroll through my feed", "scroll the reels for me", "scroll my feed", "start doomscrolling", "scroll for me",
                           "scroll the feed", "keep swiping", "just keep scrolling", "browse my feed for me", "go through the reels", "scroll through the reels"], 0.25)
MANY_F = Vocab("ph_many", ["skip {n} videos", "skip {n} reels", "scroll {n} reels", "go {n} videos down", "swipe up {n} times", "move ahead {n} reels", "skip the next {n} videos", "next {n} reels"], 0.25)
OPEN_F = Vocab("ph_open", ["open {a}", "launch {a}", "start {a}", "open up {a}", "go to {a}", "bring up {a}", "open the {a} app", "switch to {a}", "take me to {a}", "fire up {a}"], 0.25)
NAV_BACK = Vocab("ph_back", ["go back", "press back", "back", "go back one screen", "take me back", "step back", "back please"], 0.25)
NAV_HOME = Vocab("ph_home", ["go home", "take me home", "go to the home screen", "press home", "show the home screen", "leave this app"], 0.25)
PAUSE_F = Vocab("ph_pause", ["pause the video", "pause this", "pause", "stop the video", "play the video", "resume the video", "play this", "unpause"], 0.25)
STOP_F = Vocab("ph_stop", ["stop scrolling", "that is enough", "okay stop now", "that's enough scrolling", "stop the scrolling", "enough, stop", "pause the scrolling"], 0.25)
HOLD_F = Vocab("ph_hold", ["long press {t}", "press and hold {t}", "hold {t}", "touch and hold {t}"], 0.25)
CONN = Vocab("ph_conn", ["{a} and then {b}", "{a} then {b}", "{a} and {b}", "{a}, and after that {b}", "first {a}, then {b}", "{a}, then also {b}"], 0.25)
FAREWELL = Vocab("ph_farewell", ["i'm out", "okay bye", "that's all for now", "i am done here", "good night", "see you later", "i'm done scrolling, bye", "bye for now"], 0.25)
FAREWELL_R = ["Okay, see you later.", "Alright, I'm here when you need me.", "Okay, good night.", "Bye for now."]
STOP_R = ["Okay, I'll stop here.", "Sure, stopping.", "Alright, that's enough."]
NUMS = {2: "two", 3: "three", 4: "four", 5: "five"}


def call(name: str, **args) -> dict:
    p = validate_call(ToolCall(name, args), INDEX)
    if p:
        raise AssertionError(f"invalid {name} {args}: {p}")
    return {"name": name, "arguments": args}


def scr(desc: str) -> str:
    return "screen:" + desc


LIKE = lambda: call("ui_click", ref=scr("the like button"))  # noqa: E731
SAVE = lambda: call("ui_click", ref=scr("the save button"))  # noqa: E731
FOLLOW = lambda: call("ui_click", ref=scr("the follow button"))  # noqa: E731
SHARE = lambda: call("ui_click", ref=scr("the share button"))  # noqa: E731
COMMENTS = lambda: call("ui_click", ref=scr("the comments button"))  # noqa: E731
UNLIKE = lambda: call("ui_click", ref=scr("the like button"))  # noqa: E731
NEXT = lambda: call("ui_swipe", direction="up")  # noqa: E731
PREV = lambda: call("ui_swipe", direction="down")  # noqa: E731


class Ctx:
    def __init__(self, rng: random.Random, mode: str):
        self.rng, self.mode = rng, mode

    def v(self, vocab: Vocab) -> str:
        return vocab.pick(self.rng, self.mode)

    def feed_app(self) -> str:
        return self.v(FEED)

    def context(self, app: str) -> dict:
        model, screen = pick(self.rng, PHONES)
        return {"frontmost_app": app, "device": model, "screen": screen}


def part(c: Ctx, kind: str) -> tuple[str, list[dict]]:
    """A command phrase and its calls, for the single steps and the pieces of a chain."""
    t = pick(c.rng, THIS)
    if kind == "like":
        return c.v(LIKE_F).format(t=t), [LIKE()]
    if kind == "save":
        return c.v(SAVE_F).format(t=t), [SAVE()]
    if kind == "next":
        return c.v(NEXT_F), [NEXT()]
    if kind == "prev":
        return c.v(PREV_F), [PREV()]
    if kind == "follow":
        return c.v(FOLLOW_F), [FOLLOW()]
    if kind == "share":
        return c.v(SHARE_F).format(t=t), [SHARE()]
    if kind == "comments":
        return c.v(COMM_F), [COMMENTS()]
    if kind == "back":
        return c.v(NAV_BACK), [call("device_nav", target="back")]
    if kind == "home":
        return c.v(NAV_HOME), [call("device_nav", target="home")]
    if kind == "open_feed" or kind == "open_other":
        a = c.v(FEED if kind == "open_feed" else OTHER)
        return c.v(OPEN_F).format(a=a), [call("app_open", app=a)]
    raise KeyError(kind)


def f_single(c: Ctx):
    kind = c.rng.choices(["like", "save", "next", "prev", "follow", "share", "comments", "back", "home", "open_feed", "open_other"], [26, 8, 24, 8, 5, 5, 5, 4, 3, 6, 6])[0]
    core_, calls = part(c, kind)
    cat = {"like": "like", "save": "save", "next": "next", "prev": "prev", "follow": "follow", "share": "share", "comments": "comments", "back": "nav", "home": "nav",
           "open_feed": "open_app", "open_other": "open_app"}[kind]
    return cat, core_, {"kind": "calls", "calls": calls}, c.feed_app() if kind not in ("open_feed", "open_other", "home") else pick(c.rng, ["Instagram", "WhatsApp", "Chrome", "Photos"])


def f_unlike(c: Ctx):
    return "unlike", c.v(UNLIKE_F).format(t=pick(c.rng, THIS)), {"kind": "calls", "calls": [UNLIKE()]}, c.feed_app()


def f_doom(c: Ctx):
    return "doomscroll", c.v(DOOM_F), {"kind": "calls", "calls": [NEXT()]}, c.feed_app()


def f_many(c: Ctx):
    n = c.rng.choice(list(NUMS))
    word = NUMS[n] if c.rng.random() < 0.5 else str(n)
    return "many", c.v(MANY_F).format(n=word), {"kind": "calls", "calls": [NEXT() for _ in range(n)]}, c.feed_app()


def f_pause(c: Ctx):
    phrase = c.v(PAUSE_F)
    return "pause", phrase, {"kind": "calls", "calls": [call("media_play_pause")]}, c.feed_app()


def f_stop(c: Ctx):
    return "stop", c.v(STOP_F), {"kind": "no_tool", "text": pick(c.rng, STOP_R)}, c.feed_app()


def f_farewell(c: Ctx):
    return "farewell", c.v(FAREWELL), {"kind": "no_tool", "text": pick(c.rng, FAREWELL_R)}, c.feed_app()


def f_hold(c: Ctx):
    t = pick(c.rng, ["the video", "the like button", "this reel", "the message", "the photo", "the link", "the app icon"])
    ms = c.rng.choice([800, 1000, 1500, 2000])
    tail = {800: "", 1000: " for a second", 1500: " a bit longer", 2000: " for two seconds"}[ms]
    return "hold", c.v(HOLD_F).format(t=t) + tail, {"kind": "calls", "calls": [call("ui_click", ref=scr(t), hold_ms=ms)]}, c.feed_app()


def f_chain(c: Ctx):
    rng = c.rng
    k = rng.choices(["open_react", "react_next", "react_react_next", "nav_open", "next_react", "open_many"], [24, 24, 12, 12, 18, 10])[0]
    if k == "open_react":
        a = c.v(FEED)
        p1 = c.v(OPEN_F).format(a=a)
        k2 = pick(rng, ["next", "like", "doom"])
        p2, c2 = (c.v(DOOM_F), [NEXT()]) if k2 == "doom" else part(c, k2)
        return "chain_open", c.v(CONN).format(a=p1, b=p2), {"kind": "calls", "calls": [call("app_open", app=a)] + c2}, pick(rng, ["Chrome", "WhatsApp", "Settings", "Photos"])
    if k == "react_next":
        r = pick(rng, ["like", "save"])
        p1, c1 = part(c, r)
        p2, c2 = part(c, "next")
        return "chain_react", c.v(CONN).format(a=p1, b=p2), {"kind": "calls", "calls": c1 + c2}, c.feed_app()
    if k == "react_react_next":
        p1, c1 = part(c, "like")
        p2, c2 = part(c, "save")
        p3, c3 = part(c, "next")
        text = f"{p1}, {p2} and {p3}" if rng.random() < 0.6 else f"{p1} then {p2} then {p3}"
        return "chain_react3", text, {"kind": "calls", "calls": c1 + c2 + c3}, c.feed_app()
    if k == "nav_open":
        n = pick(rng, ["back", "home"])
        p1, c1 = part(c, n)
        p2, c2 = part(c, pick(rng, ["open_feed", "open_other"]))
        return "chain_nav", c.v(CONN).format(a=p1, b=p2), {"kind": "calls", "calls": c1 + c2}, pick(rng, ["Instagram", "WhatsApp", "Chrome"])
    if k == "next_react":
        p1, c1 = part(c, "next")
        p2, c2 = part(c, pick(rng, ["like", "save", "comments"]))
        return "chain_next", c.v(CONN).format(a=p1, b=p2), {"kind": "calls", "calls": c1 + c2}, c.feed_app()
    a = c.v(FEED)
    n = rng.choice(list(NUMS))
    p1 = c.v(OPEN_F).format(a=a)
    p2 = c.v(MANY_F).format(n=NUMS[n])
    return "chain_many", c.v(CONN).format(a=p1, b=p2), {"kind": "calls", "calls": [call("app_open", app=a)] + [NEXT() for _ in range(n)]}, pick(rng, ["Chrome", "WhatsApp", "Photos"])


FAMILIES = [(f_single, 46), (f_unlike, 4), (f_doom, 8), (f_many, 7), (f_pause, 4), (f_stop, 3), (f_farewell, 3), (f_hold, 3), (f_chain, 40)]


def gen(rng: random.Random, mode: str, n: int) -> list[dict]:
    rows = []
    fs, ws = [f for f, _ in FAMILIES], [w for _, w in FAMILIES]
    for _ in range(n):
        c = Ctx(rng, mode)
        cat, text, target, app = rng.choices(fs, ws)[0](c)
        text = text.replace("  ", " ")
        req = disfluent(rng, text, mode, p=0.55) if rng.random() < 0.7 else text[0].upper() + text[1:] if rng.random() < 0.5 else text
        req = re.sub(r"\bi\b", "I", req)
        ctx = c.context(app)
        rid = hashlib.sha256((mode + req + json.dumps(target, sort_keys=True) + json.dumps(ctx, sort_keys=True)).encode()).hexdigest()[:12]
        rows.append({"id": f"phone-{rid}", "source": "nightfoll-android", "tag": "phone_commands", "category": f"android.phone_{cat}", "platform": "android",
                     "context": ctx, "messages": [{"role": "user", "content": req}], "tools": "nightfoll", "target": target,
                     "split": "eval" if mode == "eval" else "train", "request": req})
    return rows


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=1500)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--out", default=str(C.OUT / "phone_commands.jsonl"))
    a = ap.parse_args()
    rows = gen(random.Random(a.seed), "train", a.n) + gen(random.Random(a.seed + 1), "eval", max(150, a.n // 7))
    block = C.blocked_texts()
    block_cores = {c for c in (core(b) for b in block) if len(c.split()) >= 2}
    ev = {norm(r["request"]) for r in rows if r["split"] == "eval"}
    evc = {core(r["request"]) for r in rows if r["split"] == "eval"}
    keep, seen, dropped = [], set(), Counter()
    for r in rows:
        n = norm(r["request"])
        if n in block or core(r["request"]) in block_cores:
            dropped["sealed_collision"] += 1
            continue
        if r["split"] == "train" and (n in ev or (len(core(r["request"]).split()) >= 3 and core(r["request"]) in evc)):
            dropped["train_text_in_eval"] += 1
            continue
        if r["split"] == "train" and any(rx.search(n) for _, _, rx in C.heldout_regexes()):
            dropped["heldout_phrase_in_train"] += 1
            continue
        key = (r["split"], n, json.dumps(r["target"], sort_keys=True), r["context"]["frontmost_app"])
        if key in seen:
            dropped["duplicate"] += 1
            continue
        seen.add(key)
        if r["split"] == "train" and h32(f"phoneval|{n}") % 100 < 4:
            r = dict(r, split="val")
        keep.append(r)
    C.write_jsonl(Path(a.out), keep)
    counts = C.split_counts(keep)
    counts["dropped"] = dict(dropped)
    json.dump(counts, open(Path(a.out).with_suffix(".counts.json"), "w"), indent=1, sort_keys=True)
    print(json.dumps(counts, indent=1, sort_keys=True))


if __name__ == "__main__":
    main()

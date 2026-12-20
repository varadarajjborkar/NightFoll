#!/usr/bin/env python3
"""os_terms.jsonl: requests that use the OS's own words, everyday or cross-platform words and speech-to-text slips (ml/data/os_knowledge_v3.md).

Ground truth is the term files of `spec/os_terms/{macos,windows}.json` (`tools` examples and `fast` entries), never a model. Rows carry the production system text
(prompt v3 plus the `[os]` block, os_knowledge on) and the user message with the per-request `os terms:` lookup, both rendered by the agent code.

Splits: 20 percent of the non-core terms (by hash) occur only in eval ("new term"); 25 percent of the other terms' synonyms and of the speech-error variants are
eval-only; the 92 phrasings of `evals/os_terms/cases.jsonl` are blocked in every split. 20 percent of train rows carry the `[os]` section with 30 percent of the
term lines dropped, and rows whose term is outside the section may carry no lookup (the model then acts on its own knowledge).

  python3 -I ml/data/planner_v3/build_os_terms.py [--per-platform 3000] [--seed 0]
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
from build_demo_patterns import R, fix_i  # noqa: E402
from common import Vocab, ask, call, calls_target, h32, pick, reply  # noqa: E402

TERMS_DIR = C.REPO / "spec" / "os_terms"
OPEN_VERBS = Vocab("os_open_verbs", ["open", "show", "show me", "bring up", "pull up", "go to", "launch", "open up", "take me to", "i want to see", "can you open", "get me", "display",
                                     "i need", "let me see", "start", "access", "fire up"], 0.25)
SETTINGS_FR = Vocab("os_settings_fr", ["open {x} settings", "show the {x} settings", "go to the {x} settings", "take me to {x} settings", "open the settings for {x}", "bring up {x} settings",
                                       "i want the {x} settings", "show me the {x} settings", "can you open {x} settings", "pull up the {x} settings"], 0.25)
NOUN_FR = Vocab("os_noun_fr", ["{v} the {x}", "{v} {x}", "{v} my {x}", "{v} the {x} for me", "{v} the {x} please", "{v} the {x} now"], 0.25)
VERBISH = ("show", "open", "go ", "make", "turn", "hide", "take", "switch", "add", "remove", "pin", "unpin", "snap", "lock", "tile", "move", "set", "put", "bring", "find", "start", "close", "click")
CONN = Vocab("os_conn", ["{a} and then {b}", "{a} then {b}", "{a} and {b}", "{a}, then {b}", "{a} and after that {b}", "first {a}, then {b}", "{a}, and also {b}", "{a} and next {b}"], 0.25)
PHON = {"dock": ["dok", "doc", "dog", "docks", "the dog"], "trash": ["thrash", "trach", "trashh"], "bin": ["been", "ben", "bean"], "recycle": ["recycling", "re cycle", "recyle"],
        "spotlight": ["spot light", "spotlite", "spot lite"], "control": ["contrl", "controll", "controle"], "centre": ["center", "centr"], "center": ["centre", "centar"],
        "launchpad": ["launch pad", "launchpat", "lunch pad"], "launch": ["lunch", "lawnch"], "mission": ["mishun", "mision"], "control center": ["contrl centre", "control centre", "controls center"],
        "stage": ["stages", "stag"], "manager": ["manger", "managr"], "notification": ["notifications", "notificaton", "notifiction"], "start": ["sart", "stat", "starts"],
        "task": ["tusk", "tasks", "tax"], "view": ["viw", "vue", "you"], "explorer": ["explorar", "explore her", "explorers"], "snap": ["snapp", "snaps"], "layouts": ["layout", "lay outs"],
        "airdrop": ["air drop", "aerodrop", "air drops"], "screenshot": ["screen shot", "screenshots", "screen shoot"], "settings": ["setings", "settins", "setting"],
        "wallpaper": ["wall paper", "wallpapper"], "bluetooth": ["blue tooth", "bluetoth", "blutooth"], "clipboard": ["clip board", "clipbord"], "history": ["histry", "histori"],
        "clipboard history": ["clip board history", "clipboard histry"], "quick": ["quik", "quic", "kwik"], "look": ["lock", "luke"], "emoji": ["emojis", "imoji", "emoji's"],
        "finder": ["finda", "finders", "binder"], "monitor": ["monitar", "monitors"], "activity": ["activities", "activty"], "menu": ["menus", "manu"], "bar": ["bars", "baar"],
        "firewall": ["fire wall"], "battery": ["batry", "battary"], "privacy": ["privicy", "privcy"], "accessibility": ["accessibilty", "access ability"], "display": ["displays", "dispay"],
        "keyboard": ["keybord", "key board"], "trackpad": ["track pad", "trackpat"], "mouse": ["mouth", "mows"], "storage": ["storege", "storrage"], "update": ["updates", "updte"],
        "sound": ["sounds", "sond"], "spaces": ["spaces", "space's", "spasis"], "desktop": ["desk top", "desktops"], "downloads": ["download", "down loads"],
        "documents": ["document", "docs"], "pictures": ["picture", "pictchers"], "applications": ["application", "apps"], "widgets": ["widget", "wijits"], "copilot": ["co pilot", "copilote"],
        "snipping": ["snipping", "sniping", "snippin"], "tool": ["tools", "tul"], "run": ["ron", "runn"], "box": ["boks", "bocks"], "tray": ["tre", "trey"], "lock": ["lok", "luck"],
        "windows": ["window", "wind owes"], "taskbar": ["task bar", "tusk bar", "taskbarr"], "search": ["serch", "surch"], "device": ["devise", "divice"], "power": ["pour", "powr"]}


def stt_variants(s: str) -> list[str]:
    """Plausible speech-to-text slips of a term name: sound-alike words, split or joined words, one dropped letter."""
    low = s.lower()
    out = set()
    for k, vs in PHON.items():
        if re.search(rf"\b{re.escape(k)}\b", low):
            for v in vs:
                out.add(re.sub(rf"\b{re.escape(k)}\b", v, low))
    words = low.split()
    if len(words) == 2 and len("".join(words)) <= 12:
        out.add("".join(words))
    for i, w in enumerate(words):
        if len(w) >= 5:
            for j in (2, 3):  # drop one inner letter
                out.add(" ".join(words[:i] + [w[:j] + w[j + 1:]] + words[i + 1:]))
            out.add(" ".join(words[:i] + [w[:-1]] + words[i + 1:]))  # drop the last letter
            if w[-1] != "s":
                out.add(" ".join(words[:i] + [w + "s"] + words[i + 1:]))
    out.discard(low)
    return sorted(out)


def is_eval_variant(platform: str, tid: str, v: str) -> bool:
    return h32(f"osv|{platform}|{tid}|{v}") % 100 < 25


def load(platform: str) -> list[dict]:
    d = json.load(open(TERMS_DIR / f"{platform}.json"))
    return d["terms"]


def held_out_term(platform: str, t: dict) -> bool:
    return (not t.get("core")) and h32(f"osterm|{platform}|{t['id']}") % 100 < 20


def word_in(s: str, text: str) -> bool:
    return re.search(rf"(?<![a-z0-9]){re.escape(s.lower())}(?![a-z0-9])", text.lower()) is not None


class Intent:
    """One thing a term can be asked for: a template with {x} (the term word) and optionally {app}, and the call it maps to."""

    def __init__(self, term: dict, tmpl: str, tool: str, args: dict, app_key: str | None = None, app_val: str | None = None, kind: str = "ex"):
        self.term, self.tmpl, self.tool, self.args, self.app_key, self.app_val, self.kind = term, tmpl, tool, args, app_key, app_val, kind

    def uses_x(self) -> bool:
        return "{x}" in self.tmpl or self.kind == "pane"


def surfaces(t: dict) -> list[str]:
    return [t["name"]] + list(t.get("synonyms", []))


DIRECTIONAL = re.compile(r"\d|\b(left|right|up|down|next|previous|prev|last|first|second|third|new|on|off|mute|unmute|more|less|increase|decrease|bigger|smaller|full|half|top|bottom|back|forward)\b", re.I)
SINGLE_SETTING = {"dark_mode", "night_shift", "night_light", "focus_mode", "focus_assist"}
SINGLE_ACTION = {"screenshot", "lock_screen", "force_quit"}


def intents_of(platform: str, t: dict) -> list[Intent]:
    """Examples and fast entries of a term as templates. Coordinates, element refs, invented paths and apps the request does not name are skipped.
    A term word is only swapped for another when the example is about that one thing (not for terms that bundle several features)."""
    out: list[Intent] = []
    surf = sorted(surfaces(t), key=len, reverse=True)
    swap_ok = t["kind"] in ("part", "folder", "app", "pane", "widget") or t["id"] in SINGLE_SETTING or t["id"] in SINGLE_ACTION
    for ex in t.get("tools", []):
        tool, args, say = ex["tool"], dict(ex["args"]), ex["say"]
        if tool in ("ui_click", "file_reveal") or "x" in args or "ref" in args:
            continue
        say = re.sub(r"\b(settings) \1\b", r"\1", say)
        app_key = app_val = None
        if isinstance(args.get("app"), str):
            if not word_in(args["app"], say):
                continue  # the call would name an app the request does not
            if args["app"].lower() not in [s.lower() for s in surf]:
                app_key, app_val = "app", args["app"]
                say = re.sub(rf"(?i)\b{re.escape(app_val)}\b", "{app}", say, count=1)
        tm = None
        if swap_ok:
            for s in surf:
                if DIRECTIONAL.search(s):
                    continue  # "desktop 2", "tile left": swapping it for a sibling name would change what is asked for
                if word_in(s, say):
                    tm = re.sub(rf"(?i)(?<![a-z0-9]){re.escape(s)}(?![a-z0-9])", "{x}", say, count=1)
                    break
        if tm is not None and len(re.sub(r"\{x\}|\{app\}", "", tm).strip()) < 3:
            tm = None
        try:
            call(tool, **{k: (v if k != app_key else "App") for k, v in args.items()})
        except AssertionError:
            continue
        out.append(Intent(t, tm or say, tool, args, app_key, app_val, "ex_x" if tm else "ex"))
    fast = t.get("fast") or {}
    for fc in fast.get("calls", []) or []:
        out.append(Intent(t, "{v} the {x}", fc["tool"], dict(fc["args"]), kind="fast"))
        break
    if t["kind"] == "pane":
        pane = t["id"].split(".", 1)[1]
        out.append(Intent(t, "{settings}", "settings_open", {"pane": pane}, kind="pane"))
    elif not any(i.kind == "fast" for i in out) and t["kind"] in ("part", "folder", "app"):
        for it in out:
            if it.kind == "ex_x" and it.app_key is None and re.fullmatch(r"(open|show|launch|go to|bring up) (the )?\{x\}", it.tmpl) and it.tool in ("ui_key", "app_open", "file_open"):
                out.append(Intent(t, "{v} the {x}", it.tool, it.args, kind="prim"))
                break
    return out


def primary_call(t: dict, ints: list[Intent]) -> Intent | None:
    for it in ints:
        if it.kind in ("fast", "prim", "pane"):
            return it
    return None


class Gen:
    def __init__(self, platform: str, rng: random.Random):
        self.platform, self.rng = platform, rng
        self.terms = load(platform)
        self.ints = {t["id"]: intents_of(platform, t) for t in self.terms}
        self.apps = P.MAC_APPS if platform == "macos" else P.WIN_APPS
        self.prim = {t["id"]: primary_call(t, self.ints[t["id"]]) for t in self.terms}
        self.train_terms = [t for t in self.terms if not held_out_term(platform, t) and self.ints[t["id"]]]
        self.eval_terms = [t for t in self.terms if held_out_term(platform, t) and self.ints[t["id"]]]
        self.core_ids = {t["id"] for t in self.terms if t.get("core")}

    # ---- surfaces by family
    def surface(self, t: dict, fam: str, mode: str) -> str | None:
        rng = self.rng
        held = held_out_term(self.platform, t)
        if fam == "plain":
            return t["name"].lower() if rng.random() < 0.8 else t["name"]
        syns = [s for s in t.get("synonyms", []) if re.search(r"[a-z]", s) and not DIRECTIONAL.search(s)]
        if fam == "everyday":
            pool = [s for s in syns if held or (h32(f"ossyn|{self.platform}|{t['id']}|{s}") % 100 < 25) == (mode == "eval")]
            return pick(rng, pool) if pool else None
        vs = list(t.get("heard", []) or [])
        base = [t["name"]] + syns[:3]
        for b in base:
            vs += stt_variants(b)
        pool = [v for v in vs if held or is_eval_variant(self.platform, t["id"], v) == (mode == "eval")]
        return pick(rng, pool) if pool else None

    def one(self, mode: str, fam: str) -> dict | None:
        rng = self.rng
        pool = self.eval_terms if (mode == "eval" and rng.random() < 0.55 and self.eval_terms) else self.train_terms
        pool = [t for t in pool if (t["kind"] in ("pane", "setting")) == (rng.random() < 0.27)] or pool
        t = pick(rng, pool)
        if fam == "example":
            its = [i for i in self.ints[t["id"]] if not i.uses_x() and i.kind != "fast"]
            if not its:
                return None
            it = pick(rng, its)
            return self.make(t, it, t["name"], mode, "example")
        its = [i for i in self.ints[t["id"]] if i.uses_x()]
        if not its or t["kind"] == "key":
            return None
        it = pick(rng, its)
        x = self.surface(t, fam, mode)
        if x is None:
            return None
        if re.match(rf"({'|'.join(VERBISH)})", x.lower()) and it.kind not in ("prim", "fast"):
            return None
        return self.make(t, it, x, mode, fam)

    def fill(self, it: Intent, x: str, mode: str) -> tuple[str, dict] | None:
        rng = self.rng
        app = None
        args = dict(it.args)
        if it.app_key:
            app = self.apps.pick(rng, mode)
            args[it.app_key] = app
        if it.kind == "pane":
            x_ = re.sub(r"\bsettings?\b", "", x, flags=re.I).strip() or x
            text = SETTINGS_FR.pick(rng, mode).format(x=x_)
        elif it.tmpl.startswith("{v}"):
            text = NOUN_FR.pick(rng, mode).format(v=OPEN_VERBS.pick(rng, mode), x=x)
            text = re.sub(r"\bthe the\b", "the", text)
        else:
            text = it.tmpl.format(x=x, app=app or "", v="open", settings="")
        text = text.strip().lower() if rng.random() < 0.5 else text.strip()
        return text, args

    def make(self, t: dict, it: Intent, x: str, mode: str, fam: str) -> dict | None:
        rng = self.rng
        r = R(rng, mode, self.platform)
        out = self.fill(it, x, mode)
        if not out:
            return None
        text, args = out
        # a request phrase given as the synonym itself ("show all windows") is the request, not a noun
        if it.kind in ("prim", "fast") and re.match(rf"({'|'.join(VERBISH)})", x.lower()):
            text = x
        text = re.sub(r"\s+", " ", text)
        text = re.sub(r"\b(\w+) \1\b", r"\1", text)
        req = r.say(text, plain=0.55)
        try:
            c = call(it.tool, **args)
        except AssertionError:
            return None
        st = S.make_state(rng, self.platform, mode, show_apps=rng.random() < 0.5)
        return dict(cat=f"{fam}", request=req, target=calls_target(c), state=st, term=t["id"], kind=t["kind"], held=held_out_term(self.platform, t))

    def compound(self, mode: str) -> dict | None:
        rng = self.rng
        pool = self.train_terms if mode == "train" else (self.eval_terms + self.train_terms)
        cands = [t for t in pool if self.prim[t["id"]] and self.prim[t["id"]].kind in ("fast", "prim", "pane")]
        if len(cands) < 2:
            return None
        a, b = rng.sample(cands, 2)
        parts, calls = [], []
        for t in (a, b):
            it = self.prim[t["id"]]
            fam = pick(rng, ["plain", "plain", "everyday"])
            x = self.surface(t, fam, mode) or t["name"]
            o = self.fill(it, x, mode)
            if not o:
                return None
            txt = o[0].lower()
            parts.append(txt)
            calls.append(call(it.tool, **o[1]))
        if calls[0] == calls[1]:
            return None
        text = CONN.pick(rng, mode).format(a=parts[0], b=re.sub(r"^(open|show|show me|bring up|pull up|go to|launch|display|get me|let me see|i need|start|access|fire up|take me to|i want to see|can you open|open up)\s+", "", parts[1]) if rng.random() < 0.0 else parts[1])
        req = R(rng, mode, self.platform).say(text, plain=0.55)
        st = S.make_state(rng, self.platform, mode, show_apps=rng.random() < 0.5)
        return dict(cat="compound", request=req, target=calls_target(*calls), state=st, term=f"{a['id']}+{b['id']}", kind="compound", held=held_out_term(self.platform, a) or held_out_term(self.platform, b))

    def question(self, mode: str) -> dict | None:
        rng = self.rng
        t = pick(rng, [t for t in (self.train_terms if mode == "train" else self.eval_terms + self.train_terms) if t["kind"] in ("part", "app", "folder") and t.get("what")])
        what = re.split(r"(?<=[.;])\s", t["what"].strip())[0].rstrip(".;")
        if len(what) > 150:
            what = what[:150].rsplit(" ", 1)[0]
        if len(what) < 40:
            return None
        q = pick(rng, ["what is the {x}", "what's the {x}", "what does the {x} do", "tell me about the {x}", "what is {x}", "explain the {x}", "what's {x} for"])
        x = self.surface(t, pick(rng, ["plain", "everyday"]), mode) or t["name"]
        req = R(rng, mode, self.platform).say(q.format(x=x), plain=0.6)
        st = S.make_state(rng, self.platform, mode, show_apps=False)
        return dict(cat="question", request=req, target=reply(f"{what}."), state=st, term=t["id"], kind="question", held=held_out_term(self.platform, t))


# ---------------------------------------------------------------- the failure patterns of the project notes

def failures(platform: str) -> list[tuple[str, str, list[str], dict]]:
    """(pattern, family, request cores, call) per platform; cores are written freely, the sealed texts are dropped by the builder."""
    mac = platform == "macos"
    out: list[tuple[str, list[str], dict]] = []
    if mac:
        out += [
            ("other_platform_app", ["open file explorer", "launch file explorer", "open the file explorer app", "open windows explorer", "open explorer", "show me file explorer", "start file explorer",
                                    "bring up the file manager", "i need file explorer", "open file explorar"], call("app_open", app="Finder")),
            ("other_platform_app", ["open task manager", "launch the task manager", "show me the task manager", "open the process list", "bring up task manager", "open the system monitor",
                                    "start task manager", "open tusk manager"], call("app_open", app="Activity Monitor")),
            ("dock_hide", ["hide the dok", "hide the dock", "hide the doc", "hide the dog", "hide my dock", "unhide the dock", "show the dock again", "bring back the dock", "auto hide the dock",
                           "hide the taskbar", "hide the launcher bar", "make the dock go away", "get the dock out of the way", "hide the bottom bar", "toggle the dock"], call("ui_key", chord="cmd+option+d")),
            ("spotlight_spaced", ["open spot light", "spot light", "open spotlite", "launch spot light", "bring up spot light search", "spot light search please", "start spot light", "open the spot light",
                                  "i want spot light", "open spotlight search"], call("ui_key", chord="cmd+space")),
            ("hidden_files", ["show hidden files", "show the hidden files in finder", "reveal hidden files", "unhide the files", "show invisible files", "show dot files", "display hidden files in finder",
                              "i want to see hidden files", "make hidden files visible", "toggle hidden files"], call("ui_key", chord="cmd+shift+.")),
            ("quick_look", ["peek at a file", "preview this file", "quick look this", "take a quick look at the file", "preview the selected file", "show a preview of the file", "quicklook it",
                            "peek at the selected file", "give me a quick look at it", "spacebar preview"], call("ui_key", chord="space")),
            ("startup_apps", ["open startup apps", "show the startup apps", "open the apps that start at login", "open startup items", "which apps launch at startup", "manage startup apps",
                              "open the list of apps that open at login", "show me login items", "open login items"], call("settings_open", pane="login_items")),
            ("emoji", ["open the emoji picker", "emoji panel", "show emojis", "open the emoji keyboard", "i want to put an emoji", "bring up the emoji and symbols", "open emojis", "show the character picker"],
             call("ui_key", chord="ctrl+cmd+space")),
        ]
    else:
        out += [
            ("other_platform_app", ["open finder", "launch finder", "open the finder app", "show me finder", "start finder", "open the file manager", "bring up finder", "i need finder",
                                    "open finda"], call("app_open", app="File Explorer")),
            ("other_platform_app", ["open activity monitor", "launch activity monitor", "show me the activity monitor", "bring up activity monitor", "start activity monitor",
                                    "open the activity monitor app", "open activty monitor", "open the process monitor"], call("app_open", app="Task Manager")),
            ("emoji", ["open the emoji panel", "open emoji", "emoji picker", "show emojis", "bring up the emoji keyboard", "i want to put in an emoji", "open the symbols panel", "show me the emoji",
                       "open emojis", "start the emoji panel"], call("ui_key", chord="win+.")),
            ("startup_apps", ["open startup apps", "show the startup apps", "open the apps that start at login", "open startup items", "which apps launch at startup", "manage startup apps",
                              "open login items", "open autostart", "show me startup programs", "open the apps that open at startup"], call("settings_open", pane="startup_apps")),
            ("clipboard", ["open clipboard history", "show my clipboard history", "show copy history", "open the clipboard", "bring up the paste history", "open clip board history"], call("ui_key", chord="win+v")),
            ("task_view", ["open task view", "show all my windows", "show me every window", "open the windows overview", "bring up task view", "open mission control", "open task viw"], call("ui_key", chord="win+tab")),
            ("snap", ["snap this window to the left", "snap it left", "put this window on the left half", "tile this window left", "dock this window to the left"], call("ui_key", chord="win+left")),
            ("snap", ["snap this window to the right", "snap it right", "put this window on the right half", "tile this window right", "dock this window to the right"], call("ui_key", chord="win+right")),
            ("hidden_files", ["show hidden files", "show the hidden files in file explorer", "reveal hidden files"], call("ui_key", chord="alt+v")),
        ]
        out = out[:-1]  # hidden files in Explorer has no one chord: leave it out
    return [(f"{i}", pat[0], pat[1], pat[2]) for i, pat in enumerate(out)] if False else [(p[0], p[0], p[1], p[2]) for p in out]


def failure_rows(platform: str, rng: random.Random, mode: str, n: int) -> list[dict]:
    fs = failures(platform)
    out = []
    pats = {}
    for p, _, cores, c in fs:
        pats.setdefault(p, []).append((cores, c))
    for _ in range(n):
        p = pick(rng, sorted(pats))
        cores, c = pick(rng, pats[p])
        voc = Vocab(f"fail_{platform}_{c['name']}_{json.dumps(c['arguments'], sort_keys=True)}", cores, 0.3)
        core = voc.pick(rng, mode)
        r = R(rng, mode, platform)
        st = S.make_state(rng, platform, mode, show_apps=rng.random() < 0.5)
        out.append(dict(cat="failure_" + p, request=r.say(core, plain=0.5), target=calls_target(c), state=st, term=p, kind="failure", held=False))
    return out


# ---------------------------------------------------------------- negatives and other-platform guards

NEG_MAC = [("my friend talks a lot of trash", None), ("the start menu at this restaurant is huge", None), ("i took out the trash this morning", None),
           ("the dock at the harbour is closed today", None), ("that spotlight movie was great", None), ("trash talk is not allowed in this game", None),
           ("search for dock designs for a boat", "https://www.google.com/search?q=dock+designs+for+a+boat"), ("look up recycle bin pickup days in my area", "https://www.google.com/search?q=recycle+bin+pickup+days+in+my+area"),
           ("search for the spotlight movie reviews", "https://www.google.com/search?q=spotlight+movie+reviews"), ("search for mission control song lyrics", "https://www.google.com/search?q=mission+control+song+lyrics"),
           ("search for stage manager jobs", "https://www.google.com/search?q=stage+manager+jobs"), ("google launchpad rocket launches", "https://www.google.com/search?q=launchpad+rocket+launches"),
           ("start the music", ("media_play_pause", {})), ("start a new tab", ("browser_tab_new", {})), ("trash this tab", ("browser_tab_close", {})), ("launch Spotify", ("app_open", {"app": "Spotify"})),
           ("dock this window to the left", ("ui_key", {"chord": "fn+ctrl+left"})), ("dock this window to the right", ("ui_key", {"chord": "fn+ctrl+right"})),
           ("start Notes", ("app_open", {"app": "Notes"})), ("launch the Calendar", ("app_open", {"app": "Calendar"}))]
NEG_WIN = [("my friend talks a lot of trash", None), ("the start menu at this restaurant is huge", None), ("i took out the recycle bin this morning", None),
           ("the taskbar of that website is confusing", None), ("snap judgement is not my thing", None), ("trash talk is not allowed in this game", None),
           ("search for start menu designs for a restaurant", "https://www.google.com/search?q=start+menu+designs+for+a+restaurant"), ("look up recycle bin pickup days in my area", "https://www.google.com/search?q=recycle+bin+pickup+days+in+my+area"),
           ("search for task view song lyrics", "https://www.google.com/search?q=task+view+song+lyrics"), ("google snap layouts in lego", "https://www.google.com/search?q=snap+layouts+in+lego"),
           ("search for run box jobs", "https://www.google.com/search?q=run+box+jobs"), ("start the music", ("media_play_pause", {})), ("start a new tab", ("browser_tab_new", {})),
           ("trash this tab", ("browser_tab_close", {})), ("launch Spotify", ("app_open", {"app": "Spotify"})), ("start Notepad", ("app_open", {"app": "Notepad"})),
           ("launch the Calculator", ("app_open", {"app": "Calculator"})), ("start Word", ("app_open", {"app": "Word"}))]
GUARD_MAC = [("snap layouts", "Windows"), ("the run dialog", "Windows"), ("clipboard history", "Windows"), ("the quick link menu", "Windows"), ("device manager", "Windows"),
             ("the registry editor", "Windows"), ("the game bar", "Windows"), ("the snipping tool", "Windows"), ("the system tray", "Windows"), ("task view", "Windows"),
             ("the start button", "Windows"), ("the taskbar jump lists", "Windows"), ("windows update", "Windows"), ("the control panel", "Windows"), ("the action center", "Windows")]
GUARD_WIN = [("stage manager", "Mac"), ("airdrop", "Mac"), ("hot corners", "Mac"), ("time machine", "Mac"), ("the apple menu", "Mac"), ("siri", "Mac"), ("the menu bar", "Mac"),
             ("quick look", "Mac"), ("filevault", "Mac"), ("the touch bar", "Mac"), ("the dock magnification", "Mac"), ("imessage", "Mac"), ("spotlight", "Mac"), ("mission control", "Mac"),
             ("launchpad", "Mac")]


_GUARDS: dict = {}


def guards(platform: str) -> list:
    """Other-platform words that have no term, name or synonym on this platform."""
    if platform not in _GUARDS:
        have = {s.lower() for t in load(platform) for s in surfaces(t)}
        have |= {re.sub(r"^the ", "", s) for s in have}
        _GUARDS[platform] = [(x, o) for x, o in (GUARD_MAC if platform == "macos" else GUARD_WIN) if re.sub(r"^the ", "", x) not in have]
    return _GUARDS[platform]


def neg_rows(platform: str, rng: random.Random, mode: str, n: int) -> list[dict]:
    mac = platform == "macos"
    lst = NEG_MAC if mac else NEG_WIN
    gl = guards(platform)
    out = []
    for _ in range(n):
        r = R(rng, mode, platform)
        st = S.make_state(rng, platform, mode, show_apps=rng.random() < 0.5)
        if rng.random() < 0.65:
            core, tg = pick(rng, lst)
            if tg is None:
                tgt, cat = reply(pick(rng, ["Okay.", "Okay, got it.", "Alright."])), "negative_statement"
            elif isinstance(tg, str):
                tgt, cat = calls_target(call("browser_open_url", url=tg)), "negative_search"
            else:
                tgt, cat = calls_target(call(tg[0], **tg[1])), "negative_action"
            out.append(dict(cat=cat, request=r.say(core, plain=0.5), target=tgt, state=st, term="neg", kind="negative", held=False))
        else:
            x, other = pick(rng, gl)
            verb = pick(rng, ["open", "show me", "bring up", "launch", "turn on", "go to", "pull up"])
            core = f"{verb} {x}"
            here = "Mac" if mac else "PC"
            tgt = reply(f"{x[0].upper() + x[1:]} is a {other} feature and is not on this {here}.".replace("the the", "the").replace("The The", "The"))
            out.append(dict(cat="guard_other_platform", request=r.say(core, plain=0.5), target=tgt, state=st, term="guard", kind="guard", held=False))
    return out


# ---------------------------------------------------------------- driver

SHARE = [("plain", 0.17), ("everyday", 0.30), ("stt", 0.17), ("example", 0.08), ("compound", 0.09), ("negative", 0.09), ("failure", 0.07), ("question", 0.03)]


def generate_platform(platform: str, rng: random.Random, n_train: int, n_eval: int) -> list[dict]:
    g = Gen(platform, rng)
    items: list[dict] = []
    for mode, n in (("train", n_train), ("eval", n_eval)):
        for fam, share in SHARE:
            k = round(n * share)
            seen, got, tries = set(), 0, 0
            while got < k and tries < k * 25:
                tries += 1
                if fam in ("plain", "everyday", "stt", "example"):
                    it = g.one(mode, fam)
                    its = [it] if it else []
                elif fam == "compound":
                    it = g.compound(mode)
                    its = [it] if it else []
                elif fam == "question":
                    it = g.question(mode)
                    its = [it] if it else []
                elif fam == "failure":
                    its = failure_rows(platform, rng, mode, 1)
                else:
                    its = neg_rows(platform, rng, mode, 1)
                for it in its:
                    key = (it["request"], json.dumps(it["target"], sort_keys=True))
                    if key in seen:
                        continue
                    seen.add(key)
                    it["mode"], it["platform"] = mode, platform
                    items.append(it)
                    got += 1
    return items


def drop_section_lines(system: str, rng: random.Random, frac: float = 0.3) -> str:
    """The `[os]` section with a random share of its term lines removed (the section changes when terms are added). The panes and keys lines stay."""
    lines = system.split("\n")
    idx = [i for i, l in enumerate(lines) if l.startswith("- ") and not l.startswith("- More settings_open") and not l.startswith("- Keys")]
    start = next((i for i, l in enumerate(lines) if l.startswith("- ")), None)
    if start is None:
        return system
    # only the lines of the [os] block (the first "- " line of the whole system text is the block's first term line)
    drop = {i for i in idx if rng.random() < frac}
    return "\n".join(l for i, l in enumerate(lines) if i not in drop)


def build(seed: int, per_platform: int):
    rng = random.Random(seed)
    items = []
    for platform in ("macos", "windows"):
        n_eval = round(per_platform * 0.15)
        items += generate_platform(platform, rng, per_platform - n_eval, n_eval)
    reqs = [S.render_req(it["state"], it["request"]) for it in items]
    rd = C.render(reqs)
    rows, no_lookup = [], Counter()
    for it, d in zip(items, rd):
        t_core = it["term"] in {x["id"] for x in load(it["platform"]) if x.get("core")}
        if it["kind"] in ("ex", "plain") or it["cat"] in ("plain", "everyday", "stt", "example"):
            # a term outside the always-on section whose lookup came back empty: the section is silent, keep a few so the model acts on its own knowledge
            if not t_core and it["kind"] not in ("pane", "setting") and d["lookup"] is None and "+" not in it["term"] and rng.random() > 0.2:
                no_lookup[it["cat"]] += 1
                continue
        if it["mode"] == "train" and rng.random() < 0.2:
            d = dict(d, system=drop_section_lines(d["system"], rng))
        rows.append(C.make_row("os_terms", it["cat"], it["platform"], "eval" if it["mode"] == "eval" else "train", d, it["request"], it["target"], term=it["term"], term_kind=it["kind"],
                               new_term=bool(it["held"]), has_lookup=d["lookup"] is not None))
    kept = C.finalize(rows, seed)
    dropped = dict(C.finalize.dropped)  # type: ignore[attr-defined]
    dropped["no_lookup_for_non_core_term"] = sum(no_lookup.values())
    return kept, dropped


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--per-platform", type=int, default=3200)
    ap.add_argument("--out", default=str(C.OUT / "os_terms.jsonl"))
    a = ap.parse_args()
    rows, dropped = build(a.seed, a.per_platform)
    C.write_jsonl(Path(a.out), rows)
    info = C.split_counts(rows)
    info["dropped"] = dropped
    info["new_term_rows"] = sum(1 for r in rows if r.get("new_term"))
    info["with_lookup"] = sum(1 for r in rows if r.get("has_lookup"))
    Path(a.out).with_suffix(".counts.json").write_text(json.dumps(info, indent=1, sort_keys=True))
    print(json.dumps({k: info[k] for k in ("rows", "by_split", "by_platform", "by_target", "dropped", "new_term_rows", "with_lookup")}, indent=1))
    print(Counter(r["category"] for r in rows).most_common())


if __name__ == "__main__":
    main()

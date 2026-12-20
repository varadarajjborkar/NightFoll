#!/usr/bin/env python3
"""Training rows for the planner that carry the machine-context block.

Samples synthetic machine states, renders each request's context block with the
production code (the `context_render` example of `nightfoll-agent`, which calls
`nf_context::render`, `resolve_refs` and `nf_planner::build_user_message`), and
pairs it with a target. Targets of reference requests ("the other window", "the
second tab", "the tab I had before") come from the host resolver
(`resolve_refs`): its `action` when exactly one thing fits, a short question when
it says several do. Everything else (named apps, tab and window titles, missing
apps, plain commands) comes from the tool contract. No model and no API is used.

  python3 -I ml/data/context_block/build.py --out ~/nightfoll-data/datasets/context_block
        [--n-states 3000] [--n-plain 2500] [--seed 0] [--plain-from ml/train] [--no-hide]

Row format: the planner row of ml/train (`id, source, category, platform, context,
messages, tools, target, split`) with the user turn already in the form the agent
sends (`[context] ... [request] ...`), plus `request`, `block`, `family`,
`state_id`, `hide_apps` and `system_prompt_version` for slicing and audit.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
SPEC = REPO / "spec" / "versions" / "tools.0.3.2.json"
ROWS43 = REPO / "evals" / "context" / "rows.jsonl"

# ---------------------------------------------------------------- vocabulary

MAC_BASE = ["Safari", "Notes", "Slack", "Google Chrome", "Finder", "Mail", "Calendar", "Terminal", "Messages", "Preview",
            "Photos", "Music", "Maps", "Reminders", "TextEdit", "System Settings", "Pages", "Numbers", "Keynote",
            "Activity Monitor", "Xcode", "Visual Studio Code", "Firefox", "Arc", "FaceTime", "Books", "Podcasts", "Stocks"]
WIN_BASE = ["Microsoft Edge", "Google Chrome", "File Explorer", "Notepad", "Calculator", "Paint", "Task Manager", "Settings",
            "Microsoft Word", "Microsoft Excel", "Outlook", "Teams", "Windows Terminal", "Firefox", "Slack", "Photos", "Clock"]
# Apps a user may install, remove or not have; the three role lists never overlap in one state.
EXTRA = ["Zoom", "Figma", "Spotify", "Notion", "Discord", "Skype", "Dropbox", "Obsidian", "Postman", "VLC", "Telegram",
         "WhatsApp", "Trello", "Linear", "Docker", "Signal", "Brave Browser", "Cursor", "Anki", "Evernote", "Miro", "Canva"]
SITES = {"zoom": "zoom.us", "figma": "figma.com", "spotify": "spotify.com", "notion": "notion.so", "discord": "discord.com",
         "skype": "skype.com", "dropbox": "dropbox.com", "obsidian": "obsidian.md", "postman": "postman.com",
         "vlc": "videolan.org", "telegram": "telegram.org", "whatsapp": "whatsapp.com", "trello": "trello.com",
         "linear": "linear.app", "docker": "docker.com", "signal": "signal.org", "brave browser": "brave.com",
         "cursor": "cursor.com", "anki": "apps.ankiweb.net", "evernote": "evernote.com", "miro": "miro.com", "canva": "canva.com"}
MAC_BROWSERS = ["Safari", "Google Chrome", "Firefox", "Arc", "Brave Browser"]
WIN_BROWSERS = ["Microsoft Edge", "Google Chrome", "Firefox"]

TABS = [("Inbox", "https://mail.google.com/mail/u/0/"), ("Docs", "https://docs.google.com/document/d/1x"),
        ("Hacker News", "https://news.ycombinator.com/"), ("GitHub", "https://github.com/nightfoll/app"),
        ("YouTube", "https://www.youtube.com/watch?v=abc"), ("Calendar", "https://calendar.google.com/"),
        ("Stack Overflow", "https://stackoverflow.com/questions/12"), ("Wikipedia", "https://en.wikipedia.org/wiki/Llama"),
        ("Maps", "https://maps.google.com/"), ("Amazon", "https://www.amazon.in/"), ("Reddit", "https://www.reddit.com/r/macapps"),
        ("Netflix", "https://www.netflix.com/browse"), ("Figma", "https://www.figma.com/files"), ("Jira", "https://acme.atlassian.net/board"),
        ("LinkedIn", "https://www.linkedin.com/feed/"), ("Drive", "https://drive.google.com/drive/my-drive"),
        ("Weather", "https://weather.com/forecast"), ("Pricing", "https://example.com/pricing"), ("Sheets", "https://docs.google.com/spreadsheets/d/2y"),
        ("Translate", "https://translate.google.com/"), ("Spotify", "https://open.spotify.com/"), ("Arxiv", "https://arxiv.org/abs/2401.0001"),
        ("Trip plan", "https://notion.so/trip-plan"), ("Receipts", "https://example.com/receipts"), ("Photos", "https://photos.google.com/")]
WINDOWS = {
    "Notes": ["Todo", "Ideas", "Groceries", "Meeting notes", "Trip plan", "Recipes"],
    "Finder": ["Downloads", "Documents", "Desktop", "Applications", "Projects", "Pictures"],
    "Terminal": ["zsh", "build", "ssh server", "logs", "tests"],
    "Mail": ["Inbox", "Drafts", "Re: Invoice", "Sent", "Fwd: Tickets"],
    "Slack": ["general", "random", "design", "Direct messages"],
    "TextEdit": ["Untitled", "notes.txt", "draft.md", "readme.txt"],
    "Preview": ["report.pdf", "photo.jpg", "scan.pdf", "ticket.pdf"],
    "Pages": ["Resume", "Cover letter", "Essay"],
    "Messages": ["Mom", "Team chat", "Ravi"],
    "Visual Studio Code": ["main.rs", "README.md", "config.toml", "train.py"],
    "Xcode": ["AppDelegate.swift", "Package.swift"],
    "Calendar": ["Calendar", "Week view"],
    "Photos": ["Library", "Albums"],
    "Music": ["Music", "Queue"],
    "File Explorer": ["Downloads", "Documents", "Desktop", "Projects"],
    "Notepad": ["Untitled", "todo.txt", "ideas.txt"],
    "Microsoft Word": ["Report.docx", "Resume.docx", "Letter.docx"],
    "Microsoft Excel": ["Budget.xlsx", "Sales.xlsx"],
    "Outlook": ["Inbox", "Calendar"],
    "Teams": ["Chat", "Standup"],
    "Windows Terminal": ["PowerShell", "Ubuntu"],
    "Calculator": ["Calculator"], "Paint": ["Untitled"], "Settings": ["Settings"], "Task Manager": ["Task Manager"],
    "System Settings": ["General", "Display"], "Reminders": ["Reminders"], "Maps": ["Maps"],
    "Keynote": ["Pitch", "Demo"], "Numbers": ["Budget", "Plan"], "Activity Monitor": ["Activity Monitor"],
}
SINGLE_WIN_APPS = {"Calculator", "Paint", "Settings", "Task Manager", "System Settings", "Reminders", "Maps", "Activity Monitor",
                   "Calendar", "Photos", "Music"}
FILLERS_OPEN = ["", "", "", "", "please ", "can you ", "could you ", "hey ", "just ", "go ahead and ", "i want you to "]
FILLERS_END = ["", "", "", "", "", " please", " for me", " now", " thanks"]
ORD = {1: "first", 2: "second", 3: "third", 4: "fourth", 5: "fifth"}

# ---------------------------------------------------------------- small helpers


def rid(*parts) -> str:
    return hashlib.sha256("|".join(map(str, parts)).encode()).hexdigest()[:12]


def norm(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", s.casefold()).strip()


def pick(rng, xs):
    return xs[rng.randrange(len(xs))]


def wrap(rng, core: str) -> str:
    return f"{pick(rng, FILLERS_OPEN)}{core}{pick(rng, FILLERS_END)}".strip()


def short(app: str) -> str:
    """How a user says the app: 'Google Chrome' is often 'chrome', 'Microsoft Edge' 'edge'."""
    low = app.lower()
    for pre in ("google ", "microsoft "):
        if low.startswith(pre) and len(low) > len(pre) + 3:
            return low[len(pre):]
    return low


def spoken(rng, app: str) -> str:
    """The surface form said aloud: the full name or the short one, lowercase or as written."""
    s = pick(rng, [app, short(app)])
    return s.lower() if rng.random() < 0.55 else s


def load_tools():
    t = json.load(open(SPEC))["tools"]
    return {x["name"]: x["input_schema"] for x in t}


TOOLS = load_tools()
_TYPES = {"string": str, "integer": int, "boolean": bool, "number": (int, float), "object": dict, "array": list}


def validate_call(name: str, args: dict) -> list[str]:
    sch = TOOLS.get(name)
    if sch is None:
        return [f"unknown tool {name}"]
    props = sch.get("properties", {})
    errs = [f"missing {k}" for k in sch.get("required", []) if k not in args]
    for k, v in args.items():
        if k not in props:
            errs.append(f"unknown arg {k}")
            continue
        p = props[k]
        t = _TYPES.get(p.get("type"))
        if t and (not isinstance(v, t) or (p.get("type") == "integer" and isinstance(v, bool))):
            errs.append(f"bad type {k}")
        if "enum" in p and v not in p["enum"]:
            errs.append(f"bad enum {k}")
    return errs


# ---------------------------------------------------------------- the render helper


def helper_path(explicit: str | None) -> Path:
    if explicit:
        return Path(explicit)
    tgt = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "agent" / "target"))
    exe = tgt / "release" / "examples" / "context_render"
    if not exe.exists():
        subprocess.run(["cargo", "build", "--release", "-p", "nightfoll-agent", "--example", "context_render",
                        "--manifest-path", str(REPO / "agent" / "Cargo.toml")], check=True)
    return exe


def render_batch(exe: Path, reqs: list[dict]) -> list[dict]:
    out: list[dict] = []
    for i in range(0, len(reqs), 2000):
        chunk = reqs[i:i + 2000]
        p = subprocess.run([str(exe)], input="\n".join(json.dumps(r) for r in chunk) + "\n", capture_output=True, text=True, check=True)
        got = [json.loads(x) for x in p.stdout.splitlines()]
        if len(got) != len(chunk):
            raise RuntimeError(f"helper returned {len(got)} of {len(chunk)}")
        out.extend(got)
    return out


# ---------------------------------------------------------------- machine states


class State:
    """One synthetic machine: running apps with windows, front browser tabs, installed list and its diff."""

    def __init__(self, rng: random.Random, kind: str = "any", platform: str | None = None):
        self.rng = rng
        self.platform = platform or ("windows" if rng.random() < 0.18 else "macos")
        base = WIN_BASE if self.platform == "windows" else MAC_BASE
        self.browsers = WIN_BROWSERS if self.platform == "windows" else MAC_BROWSERS
        extra = EXTRA[:]
        rng.shuffle(extra)
        self.added = extra[:rng.choice([0, 0, 1, 1, 2])]
        self.removed = extra[len(self.added):len(self.added) + rng.choice([0, 1, 1, 2])]
        self.absent = extra[len(self.added) + len(self.removed):len(self.added) + len(self.removed) + 4]
        self.have_extra = [x for x in extra[:12] if x not in self.removed and x not in self.absent and rng.random() < 0.5 or x in self.added]
        self.installed = sorted(set(rng.sample(base, k=min(len(base), rng.randint(max(10, len(base) // 2), len(base)))) + self.have_extra + [b for b in self.browsers[:1]]))
        self.display_count = 2 if rng.random() < 0.3 else 1
        self.apps: list[dict] = []
        self.tabs: list[dict] = []
        self.browser: str | None = None
        self._build(kind)

    # -- construction
    def _titles(self, app: str, n: int) -> list[str]:
        pool = WINDOWS.get(app, ["Untitled", "Window", "Main"])
        n = min(n, len(pool))
        return self.rng.sample(pool, n)

    def _add_app(self, name: str, windows: int, *, front=False, instances=1, browser=False):
        rng = self.rng
        titles = []
        if browser:
            titles = [t for t, _ in rng.sample(TABS, min(windows, len(TABS)))]
        elif windows:
            titles = self._titles(name, windows)
        wins = [{"title": t, "display": rng.randint(1, self.display_count), "focused": False, "minimized": rng.random() < 0.08}
                for t in titles]
        self.apps.append({"name": name, "frontmost": front, "hidden": (not front) and rng.random() < 0.08,
                          "instances": instances, "windows": wins})

    def _build(self, kind: str):
        rng = self.rng
        installed = [a for a in self.installed]
        browsers = [b for b in self.browsers if b in installed] or [self.browsers[0]]
        non_browsers = [a for a in installed if a not in self.browsers and a not in ("Finder", "File Explorer")]
        n_apps = rng.randint(1, 6)
        want_browser_front = kind in ("tabs", "tabs_before") or (kind == "any" and rng.random() < 0.45)
        names: list[str] = []
        if want_browser_front:
            self.browser = pick(rng, browsers)
            names.append(self.browser)
        if kind in ("win_multi", "win_amb", "win_follow") and not want_browser_front:
            multi = [a for a in non_browsers if a not in SINGLE_WIN_APPS and a in WINDOWS]
            names.append(pick(rng, multi))
        while len(names) < n_apps:
            c = pick(rng, non_browsers + ([pick(rng, browsers)] if rng.random() < 0.25 else []))
            if c not in names:
                names.append(c)
        rng.shuffle(names)
        # Chosen front app: the browser when tabs matter, else the first.
        front = self.browser if self.browser else names[0]
        for n in names:
            is_b = n in self.browsers
            if kind == "win_multi" and n == names[0] or (kind == "win_follow" and n == names[0]):
                w = 2
            elif kind == "win_amb" and n == names[0]:
                w = rng.randint(3, 4)
            elif is_b:
                w = rng.choice([1, 1, 2, 2, 3])
            elif n in SINGLE_WIN_APPS:
                w = rng.choice([0, 1, 1])
            else:
                w = rng.choice([0, 1, 1, 1, 2, 2, 3])
            self._add_app(n, w, front=(n == front), browser=is_b)
        self.apps.sort(key=lambda a: not a["frontmost"])
        fa = self.apps[0]
        if fa["windows"]:
            fa["windows"][0]["focused"] = True
        if self.browser:
            self._make_tabs(kind)

    def _make_tabs(self, kind: str):
        rng = self.rng
        if kind == "tabs_before":
            n = rng.randint(2, 6)
        else:
            n = rng.choice([0, 1, 2, 2, 2, 3, 4, 5, 6, 7, 8]) if kind == "any" else rng.choice([2, 2, 3, 4, 5, 6, 7])
        picks = rng.sample(TABS, min(n, len(TABS)))
        act = rng.randrange(len(picks)) if picks else 0
        self.tabs = [{"index": i + 1, "title": t, "url": u, "active": i == act} for i, (t, u) in enumerate(picks)]
        # The focused window of the front browser carries the active tab's title.
        if self.tabs and self.apps[0]["windows"]:
            self.apps[0]["windows"][0]["title"] = self.tabs[act]["title"]

    # -- views
    def machine(self, tabs: bool = True) -> dict:
        wins = [w for a in self.apps for w in a["windows"]]
        m = {"apps": [{k: v for k, v in a.items()} for a in self.apps]}
        if tabs and self.browser and self.tabs:
            m["tabs"] = {"browser": self.browser, "tabs": self.tabs}
        if wins:
            m["displays"] = max(w["display"] for w in wins)
        m["inventory"] = {"count": len(self.installed), "added": self.added, "removed": self.removed}
        return m

    def front(self) -> dict:
        return self.apps[0]

    def snapshot(self) -> dict:
        f = self.front()
        s = {"frontmost_app": f["name"]}
        fw = next((w for w in f["windows"] if w["focused"]), None)
        if fw:
            s["window_title"] = fw["title"]
        if self.browser and f["name"] == self.browser:
            act = next((t for t in self.tabs if t["active"]), None)
            if act:
                s["tab_title"], s["browser_url"] = act["title"], act["url"]
        return s

    def running_names(self) -> list[str]:
        return [a["name"] for a in self.apps]

    def app(self, name: str) -> dict | None:
        return next((a for a in self.apps if a["name"] == name), None)

    def sid(self) -> str:
        return rid(json.dumps({"a": self.apps, "t": self.tabs, "i": self.installed, "x": self.added, "r": self.removed, "p": self.platform}, sort_keys=True))

    def with_active(self, idx: int) -> "State":
        """A copy of the state with another tab active (the machine after a tab switch)."""
        import copy
        s = copy.deepcopy(self)
        for t in s.tabs:
            t["active"] = t["index"] == idx
        return s

    def with_front(self, name: str) -> "State":
        import copy
        s = copy.deepcopy(self)
        for a in s.apps:
            a["frontmost"] = a["name"] == name
            for w in a["windows"]:
                w["focused"] = False
        s.apps.sort(key=lambda a: not a["frontmost"])
        if s.apps[0]["windows"]:
            s.apps[0]["windows"][0]["focused"] = True
        return s


# ---------------------------------------------------------------- targets


def calls(*cs):
    return {"kind": "calls", "calls": [{"name": n, "arguments": a} for n, a in cs]}


def clarify(text: str):
    return {"kind": "clarify", "text": text}


def reply(text: str):
    return {"kind": "no_tool", "text": text}


def quote_list(xs: list[str]) -> str:
    xs = [f"'{x}'" for x in xs]
    return xs[0] if len(xs) == 1 else ", ".join(xs[:-1]) + " or " + xs[-1]


class Req:
    """One request to render, with how to read the result."""

    def __init__(self, family: str, state: State, text: str, *, history=None, recent=None, offer=None, expect="free",
                 target=None, build_target=None, state_before=None):
        self.family, self.state, self.text = family, state, text
        self.history = history or []
        self.recent = recent or []
        self.offer = offer
        self.expect = expect  # free | unique | ambiguous
        self.target = target
        self.build_target = build_target  # fn(hints) -> target or None


def history_turn(state_before: State, request: str, calls_: list, ok=True, outcome="done"):
    return {"request": request, "calls": [{"name": n, "arguments": a} for n, a in calls_], "ok": ok, "outcome": outcome,
            "machine": state_before.machine()}


def recent_of(turns: list[dict]) -> list[dict]:
    out = []
    for t in turns:
        for c in t["calls"]:
            out.append({"call": c, "ok": t["ok"], "summary": t["outcome"]})
    return out[-5:]


# ---------------------------------------------------------------- families (each returns a Req or None)

CLOSE = ["close", "close", "get rid of", "shut"]
MIN = ["minimize", "minimise", "minimize"]
FOCUS = ["switch to", "focus", "go to", "bring up", "show", "bring forward"]


def f_win_other_unique(rng):
    st = State(rng, "win_multi")
    app = next((a for a in st.apps if len(a["windows"]) == 2 and not (a["name"] in st.browsers)), None) or \
        next((a for a in st.apps if len(a["windows"]) == 2), None)
    if not app:
        return None
    verb = pick(rng, [pick(rng, CLOSE), pick(rng, MIN), pick(rng, FOCUS)])
    noun = rng.choice(["window", "window", "window"])
    if app["frontmost"] and rng.random() < 0.4:
        core = f"{verb} the other {noun}"
    else:
        core = f"{verb} the other {spoken(rng, app['name'])} {noun}"
    return Req("win-other-unique", st, wrap(rng, core), expect="unique")


def f_win_ordinal(rng):
    st = State(rng, "win_multi")
    app = next((a for a in st.apps if len(a["windows"]) >= 2), None)
    if not app:
        return None
    k = rng.randint(2, min(len(app["windows"]), 4))
    word = ORD[k] if rng.random() < 0.8 else "last"
    if word == "last":
        k = len(app["windows"])
    verb = pick(rng, [pick(rng, FOCUS), pick(rng, CLOSE), pick(rng, MIN)])
    core = f"{verb} the {word} {spoken(rng, app['name'])} window" if rng.random() < 0.7 else f"{verb} the {word} window of {spoken(rng, app['name'])}"
    return Req("win-ordinal", st, wrap(rng, core), expect="unique")


def f_win_amb(rng):
    st = State(rng, "win_amb")
    app = next((a for a in st.apps if len(a["windows"]) >= 3 and a["name"] not in st.browsers), None) or \
        next((a for a in st.apps if len(a["windows"]) >= 3), None)
    if not app:
        return None
    verb = pick(rng, [pick(rng, CLOSE), pick(rng, MIN), pick(rng, FOCUS)])
    core = f"{verb} the other {spoken(rng, app['name'])} window"
    others = [w["title"] for w in app["windows"] if not w["focused"]][:4]
    q = pick(rng, [f"Which {app['name']} window: {quote_list(others)}?",
                   f"You have {len(app['windows'])} {app['name']} windows. Which one do you mean: {quote_list(others)}?"])
    return Req("win-other-ambiguous", st, wrap(rng, core), expect="ambiguous", target=clarify(q))


def f_win_title(rng):
    st = State(rng, "win_multi")
    cands = [(a, w) for a in st.apps for w in a["windows"] if a["name"] not in st.browsers]
    if not cands:
        return None
    a, w = pick(rng, cands)
    same = [x for x in a["windows"] if x["title"].lower() == w["title"].lower()]
    if len(same) > 1:
        return None
    title = w["title"].lower() if rng.random() < 0.6 else w["title"]
    kind = rng.choice(["close", "min", "focus"])
    if kind == "close":
        core = pick(rng, [f"close the window called {title}", f"close the {title} window", f"close the {title} window in {spoken(rng, a['name'])}"])
        tg = calls(("window_close", {"app": a["name"], "title": w["title"]}))
    elif kind == "min":
        core = pick(rng, [f"minimize the {title} window", f"minimize the window called {title}"])
        tg = calls(("window_minimize", {"app": a["name"], "title": w["title"]}))
    else:
        core = pick(rng, [f"bring the {title} window to the front", f"focus the {title} window", f"switch to the {title} window of {spoken(rng, a['name'])}"])
        tg = calls(("window_focus", {"app": a["name"], "title": w["title"]}))
    return Req("win-title", st, wrap(rng, core), target=tg)


def f_win_app_front(rng):
    st = State(rng, "win_multi")
    a = pick(rng, [x for x in st.apps if x["windows"] and x["name"] not in st.browsers] or [None])
    if a is None:
        return None
    sp = spoken(rng, a["name"])
    core = pick(rng, [f"bring the {sp} window to the front", f"focus the {sp} window", f"show me the {sp} window"])
    return Req("win-app-front", st, wrap(rng, core), target=calls(("window_focus", {"app": sp})))


def f_instance(rng):
    st = State(rng, "any")
    cands = [a for a in st.apps if a["name"] not in st.browsers]
    if not cands:
        return None
    a = pick(rng, cands)
    a["instances"] = 2
    if rng.random() < 0.7 and not a["windows"]:
        a["windows"] = [{"title": t, "display": 1, "focused": False, "minimized": False} for t in st._titles(a["name"], 2)]
    sp = spoken(rng, a["name"])
    verb = pick(rng, ["close", "quit", "kill", "exit"])
    core = pick(rng, [f"{verb} the second {sp}", f"{verb} the other {sp}", f"{verb} the first {sp}", f"close the other {sp}"])
    q = pick(rng, [f"{a['name']} runs as 2 separate instances. Which window should I close, or should I quit {a['name']} entirely?",
                   f"There are 2 copies of {a['name']} running and I can't pick one. Close a window or quit {a['name']}?"])
    return Req("instance", st, wrap(rng, core), expect="ambiguous", target=clarify(q))


def f_count(rng):
    st = State(rng, "win_multi")
    if rng.random() < 0.6:
        a = pick(rng, [x for x in st.apps if x["windows"]] or [None])
        if a is None:
            return None
        n = len(a["windows"])
        sp = spoken(rng, a["name"])
        core = pick(rng, [f"how many {sp} windows are open", f"how many windows does {sp} have"])
        tg = reply(f"{a['name']} has {n} window{'s' if n != 1 else ''} open.")
    else:
        multi = [f"{a['name']} has {len(a['windows'])} windows" for a in st.apps if len(a["windows"]) >= 2]
        core = pick(rng, ["which apps have more than one window open", "which apps have several windows"])
        tg = reply((", ".join(multi) + ".") if multi else "No app has more than one window open.")
    return Req("count", st, wrap(rng, core), target=tg)


def f_tab_other(rng):
    st = State(rng, "tabs")
    if len(st.tabs) < 2:
        return None
    verb = rng.choice(["close", "close", "switch to", "go to", "focus"])
    core = f"{verb} the other tab"
    if len(st.tabs) == 2:
        return Req("tab-other-unique", st, wrap(rng, core), expect="unique")
    others = [f"{t['index']} '{t['title']}'" for t in st.tabs if not t["active"]][:5]
    q = pick(rng, [f"Which tab: {', '.join(others)}?", f"There are {len(st.tabs) - 1} other tabs: {', '.join(others)}. Which one?"])
    return Req("tab-other-ambiguous", st, wrap(rng, core), expect="ambiguous", target=clarify(q))


def f_tab_ordinal(rng):
    st = State(rng, "tabs")
    n = len(st.tabs)
    if n < 2:
        return None
    k = rng.randint(1, min(n, 5))
    word = ORD[k] if rng.random() < 0.75 else "last"
    verb = rng.choice(["close", "switch to", "go to", "focus"])
    return Req("tab-ordinal", st, wrap(rng, f"{verb} the {word} tab"), expect="unique")


def f_tab_title(rng):
    st = State(rng, "tabs")
    if len(st.tabs) < 2:
        return None
    t = pick(rng, st.tabs)
    word = t["title"].lower()
    if sum(1 for x in st.tabs if word in x["title"].lower()) != 1:
        return None
    if rng.random() < 0.5:
        core = pick(rng, [f"close the {word} tab", f"close my {word} tab", f"get rid of the {word} tab"])
        name = "browser_tab_close"
    else:
        core = pick(rng, [f"switch to the {word} tab", f"go to my {word} tab", f"show the {word} tab"])
        name = "browser_tab_switch"
    return Req("tab-title", st, wrap(rng, core), target=calls((name, {"browser": st.browser, "index": t["index"]})))


def f_tab_info(rng):
    st = State(rng, "tabs")
    if not st.tabs:
        return None
    act = next(t for t in st.tabs if t["active"])
    if rng.random() < 0.6:
        core = pick(rng, ["which tab am i on", "what tab is this", "what page am i on"])
        tg = reply(f"You are on '{act['title']}'.")
    else:
        core = pick(rng, ["how many tabs are open", "how many tabs do i have"])
        tg = reply(f"{len(st.tabs)} tab{'s' if len(st.tabs) != 1 else ''} are open in {st.browser}.")
    return Req("tab-info", st, wrap(rng, core), target=tg)


def f_tab_all_others(rng):
    st = State(rng, "tabs")
    if len(st.tabs) < 3:
        return None
    core = pick(rng, ["close the other tabs", "close all the other tabs", "close every tab except this one"])
    q = f"Close the other {len(st.tabs) - 1} tabs and keep only '{next(t for t in st.tabs if t['active'])['title']}'?"
    return Req("tab-all-others", st, wrap(rng, core), target=clarify(q))


def f_tab_before(rng):
    st = State(rng, "tabs_before")
    if len(st.tabs) < 2:
        return None
    cur = next(t for t in st.tabs if t["active"])
    others = [t for t in st.tabs if not t["active"]]
    prev = pick(rng, others)
    before = st.with_active(prev["index"])  # the machine before the switch had `prev` active
    word = cur["title"].lower()
    h = history_turn(before, pick(rng, [f"switch to the {word} tab", f"go to the {word} tab"]),
                     [("browser_tab_switch", {"browser": st.browser, "index": cur["index"]})], outcome=f"Switched to {cur['title']}")
    core = pick(rng, ["go back to the tab i had before", "switch back to the previous tab i was on", "go back to the tab i was on before", "return to the tab from before"])
    return Req("tab-before", st, wrap(rng, core), history=[h], recent=recent_of([h]), expect="unique")


def f_app_before(rng):
    st = State(rng, "any")
    names = [a["name"] for a in st.apps]
    if len(names) < 2:
        return None
    a, b = rng.sample(names, 2)
    before1 = st.with_front(pick(rng, [n for n in names if n not in (a, b)] or [b]))
    h1 = history_turn(before1, f"open {spoken(rng, a)}", [("app_open", {"app": a})], outcome=f"Opened {a}")
    before2 = st.with_front(a)
    h2 = history_turn(before2, f"open {spoken(rng, b)}", [("app_open", {"app": b})], outcome=f"Opened {b}")
    st2 = st.with_front(b)
    core = pick(rng, ["switch back to the app i was in before", "go back to the app i was using before", "back to the previous app i was in"])
    return Req("app-before", st2, wrap(rng, core), history=[h1, h2], recent=recent_of([h1, h2]), expect="unique")


def f_win_follow(rng):
    st = State(rng, "win_follow")
    app = next((a for a in st.apps if len(a["windows"]) == 2 and a["name"] not in st.browsers), None) or \
        next((a for a in st.apps if len(a["windows"]) == 2), None)
    if not app:
        return None
    w = app["windows"][1]
    before = st.with_front(app["name"])
    h = history_turn(before, f"focus the {w['title'].lower()} window of {spoken(rng, app['name'])}",
                     [("window_focus", {"app": app["name"], "title": w["title"]})], outcome=f"Focused {w['title']}")
    verb = pick(rng, ["close", "minimize", "switch to"])
    core = f"{verb} the other one"
    return Req("win-follow", st, wrap(rng, core), history=[h], recent=recent_of([h]), expect="unique")


def f_again(rng):
    st = State(rng, "any")
    a = pick(rng, [x["name"] for x in st.apps])
    sp = spoken(rng, a)
    verb = rng.choice(["open", "open", "hide", "focus"])
    tool = {"open": "app_open", "hide": "app_hide", "focus": "app_focus"}[verb]
    h = history_turn(st, f"{verb} {sp}", [(tool, {"app": sp})], outcome=f"{verb.title()}ed {a}".replace("Hideed", "Hid").replace("Focused", "Focused"))
    core = pick(rng, [f"{verb} it again", "do that again", "again"])
    return Req("again", st, wrap(rng, core), history=[h], recent=recent_of([h]), target=calls((tool, {"app": sp})))


def f_file(rng):
    st = State(rng, "any")
    core = pick(rng, ["go to the file i just downloaded", "open the file i just downloaded", "open the last file i downloaded"])
    q = pick(rng, ["Which file do you mean? I can't see your latest downloads.", "Which file? Tell me its name and I will open it."])
    return Req("file-just-used", st, wrap(rng, core), target=clarify(q))


def f_missing(rng):
    st = State(rng, "any")
    if not st.removed:
        return None
    app = pick(rng, st.removed)
    sp = spoken(rng, app)
    kind = rng.choice(["open", "open", "ask", "yes", "site", "download", "no"])
    if kind in ("open", "ask"):
        if kind == "open":
            core = pick(rng, [f"open {sp}", f"launch {sp}", f"start {sp}"])
            tg = reply(pick(rng, [f"{app} is not installed any more. I can open its website if you want.",
                                  f"{app} is not installed. Say yes and I will open its website."]))
        else:
            core = pick(rng, [f"is {sp} installed", f"do i have {sp}"])
            tg = reply(f"No, {app} is not installed any more.")
        return Req("missing-app", st, wrap(rng, core), target=tg)
    h = history_turn(st, f"open {sp}", [("app_open", {"app": sp})], ok=False,
                     outcome=f"{app} is not installed. I can open its website or look for the download.")
    site = SITES.get(app.lower())
    q = app.replace(" ", "+")
    if kind == "yes":
        core, tg = pick(rng, ["yes", "yes please", "open the website", "the website", "sure", "open the site"]), calls(("browser_open_url", {"url": f"https://{site}" if site else f"https://duckduckgo.com/?q=%5C{q}"}))
    elif kind == "download":
        core, tg = pick(rng, ["install it", "download it", "find the download", "get the installer"]), calls(("browser_open_url", {"url": f"https://duckduckgo.com/?q={q}+download"}))
    else:
        core, tg = pick(rng, ["no", "no thanks", "never mind", "forget it"]), reply("Okay.")
    return Req("missing-offer", st, core, history=[h], recent=recent_of([h]), offer={"app": app, "site": site}, target=tg)


def f_new_app(rng):
    st = State(rng, "any")
    if not st.added:
        return None
    app = pick(rng, st.added)
    sp = spoken(rng, app)
    return Req("new-app", st, wrap(rng, pick(rng, [f"open {sp}", f"launch {sp}", f"start {sp}"])), target=calls(("app_open", {"app": sp})))


def f_app_unlisted(rng):
    """Open, quit or force close an app that is not running: act, do not say it is not running."""
    st = State(rng, "any")
    running = {a["name"] for a in st.apps}
    pool = [a for a in st.installed if a not in running and a not in st.browsers and a not in ("Finder", "File Explorer")] + st.have_extra
    pool = [a for a in pool if a not in running]
    if len(pool) < 2:
        return None
    a, b = rng.sample(pool, 2)
    sa, sb = spoken(rng, a), spoken(rng, b)
    kind = rng.choice(["force", "force", "quit", "open", "two", "kill"])
    if kind == "force":
        core = pick(rng, [f"force close {sa}", f"force quit {sa}", f"{sa} is not responding kill it", f"force quit the {sa} app now"])
        tg = calls(("app_quit", {"app": sa, "force": True}))
    elif kind == "kill":
        core = f"kill {sa}"
        tg = calls(("app_quit", {"app": sa, "force": True}))
    elif kind == "quit":
        core = pick(rng, [f"quit {sa}", f"close {sa}", f"exit {sa}"])
        tg = calls(("app_quit", {"app": sa}))
    elif kind == "open":
        core = pick(rng, [f"open {sa}", f"launch {sa}", f"start {sa}"])
        tg = calls(("app_open", {"app": sa}))
    else:
        core = f"quit {sa} and {sb}"
        tg = calls(("app_quit", {"app": sa}), ("app_quit", {"app": sb}))
    return Req("app-unlisted", st, wrap(rng, core), target=tg)


def f_app_listed(rng):
    st = State(rng, "any")
    a = pick(rng, [x["name"] for x in st.apps])
    sp = spoken(rng, a)
    kind = rng.choice(["quit", "hide", "focus", "open"])
    tool = {"quit": "app_quit", "hide": "app_hide", "focus": "app_focus", "open": "app_open"}[kind]
    core = {"quit": pick(rng, [f"quit {sp}", f"close {sp}"]), "hide": f"hide {sp}",
            "focus": pick(rng, [f"switch to {sp}", f"focus {sp}"]), "open": f"open {sp}"}[kind]
    return Req("app-listed", st, wrap(rng, core), target=calls((tool, {"app": sp})))


FAMILIES = [
    (f_win_other_unique, 10), (f_win_ordinal, 6), (f_win_amb, 6), (f_win_title, 5), (f_win_app_front, 2), (f_instance, 5),
    (f_count, 3), (f_tab_other, 9), (f_tab_ordinal, 6), (f_tab_title, 6), (f_tab_info, 3), (f_tab_all_others, 2),
    (f_tab_before, 6), (f_app_before, 3), (f_win_follow, 4), (f_again, 3), (f_file, 1), (f_missing, 8), (f_new_app, 2),
    (f_app_unlisted, 7), (f_app_listed, 4),
]

# ---------------------------------------------------------------- plain commands (no reference, usually an empty block)

PLAIN_FALLBACK = [
    ("turn the volume down 20 percent", calls(("audio_change_volume", {"delta": -20}))),
    ("turn the volume up", calls(("audio_change_volume", {"delta": 10}))),
    ("mute", calls(("audio_mute", {"muted": True}))),
    ("unmute", calls(("audio_mute", {"muted": False}))),
    ("set the volume to 40 percent", calls(("audio_set_volume", {"percent": 40}))),
    ("open a new tab", calls(("browser_tab_new", {}))),
    ("make it brighter", calls(("display_change_brightness", {"delta": 10}))),
    ("take a screenshot", calls(("screen_capture", {}))),
    ("lock the screen", calls(("system_lock", {}))),
    ("what time is it", reply("I can't tell the time with my tools.")),
    ("hello there", reply("Hello. What would you like me to do?")),
    ("fix it", clarify("What would you like me to fix?")),
]


def plain_rows(rng, n: int, plain_from: str | None):
    """Plain requests from the existing planner templates when ml/train is on hand, else a small built-in set."""
    items = []
    if plain_from:
        sys.path.insert(0, str(Path(plain_from).resolve()))
        try:
            from nf_train.nf_commands import generate  # type: ignore
            for e in generate(n * 2, rng.randrange(1 << 30)):
                items.append((e.utterance, e.target(), e.platform, e.context, e.category))
        except Exception as ex:  # pragma: no cover
            print(f"plain templates unavailable ({ex}); using the built-in set", file=sys.stderr)
    if not items:
        for _ in range(n):
            u, t = pick(rng, PLAIN_FALLBACK)
            items.append((wrap(rng, u), t, "macos", {}, "plain"))
    rng.shuffle(items)
    return items[:n]


# ---------------------------------------------------------------- assembly


def build_request(rq: Req, hide: bool) -> dict:
    st = rq.state
    return {"request": rq.text, "machine": st.machine(), "snapshot": st.snapshot(), "history": rq.history, "recent": rq.recent,
            "offer": rq.offer, "hide_unlisted": hide, "app_names": st.installed, "platform": st.platform}


def make_target(rq: Req, out: dict):
    """Resolve the target; None means the row is dropped (the host resolver disagreed with the family)."""
    hints = out["hints"]
    if rq.expect == "unique":
        if len(hints) != 1 or hints[0]["ambiguous"] or not hints[0]["action"]:
            return None, "resolver_not_unique"
        a = hints[0]["action"]
        return calls((a["name"], a["arguments"])), None
    if rq.expect == "ambiguous":
        if len(hints) != 1 or not hints[0]["ambiguous"]:
            return None, "resolver_not_ambiguous"
        return rq.target, None
    return rq.target, None


def split_of(state_id: str, text: str, test_mod: int = 5) -> str:
    if int(state_id[:8], 16) % test_mod == 0:
        return "test"
    return "val" if int(rid(state_id, text)[:8], 16) % 33 == 0 else "train"


def row_of(rq: Req, out: dict, target: dict, source: str, sid: str, split: str, category: str | None = None, ctx_extra: dict | None = None):
    st = rq.state
    return {
        "id": f"ctx-{rid(sid, rq.text, json.dumps(target, sort_keys=True))}",
        "source": source,
        "category": category or rq.family,
        "family": rq.family,
        "platform": st.platform,
        "context": {"platform": st.platform, **(ctx_extra or {})},
        "messages": [{"role": "user", "content": out["user_message"]}],
        "tools": "nightfoll",
        "target": target,
        "split": split,
        "request": rq.text,
        "block": out["block"],
        "block_tokens": out["tokens"],
        "hide_apps": out["hide_apps"],
        "state_id": sid,
        "system_prompt_version": 5,
    }


def validate_target(t: dict) -> list[str]:
    errs = []
    if t["kind"] == "calls":
        if not t["calls"]:
            errs.append("empty calls")
        for c in t["calls"]:
            errs += validate_call(c["name"], c["arguments"])
    elif not t.get("text"):
        errs.append("empty text")
    return errs


def build(a) -> dict:
    rng = random.Random(a.seed)
    exe = helper_path(a.helper)
    rows43 = [json.loads(x) for x in ROWS43.read_text().splitlines() if x.strip()]
    sealed_text = {norm(r["text"]) for r in rows43} | {norm(h) for r in rows43 for h in (r.get("history") or [])}

    fams, weights = zip(*FAMILIES)
    reqs: list[Req] = []
    tries = 0
    while len(reqs) < a.n_states and tries < a.n_states * 20:
        tries += 1
        rq = rng.choices(fams, weights)[0](rng)
        if rq is not None:
            reqs.append(rq)
    stats = Counter()
    rendered = render_batch(exe, [build_request(r, not a.no_hide) for r in reqs])
    rows, seen = [], set()
    for rq, out in zip(reqs, rendered):
        sid = rq.state.sid()
        target, why = make_target(rq, out)
        if target is None:
            stats[f"dropped:{why}:{rq.family}"] += 1
            continue
        errs = validate_target(target)
        if errs:
            stats[f"dropped:invalid_target:{rq.family}"] += 1
            continue
        split = split_of(sid, rq.text)
        if norm(rq.text) in sealed_text and split != "test":
            stats["dropped:sealed_text"] += 1
            continue
        key = (sid, norm(rq.text))
        if key in seen:
            stats["dropped:duplicate"] += 1
            continue
        seen.add(key)
        rows.append(row_of(rq, out, target, "nightfoll-context-synth", sid, split))
    # Plain requests: some with the live block (the gate may let it through), most with none.
    plain = plain_rows(rng, a.n_plain, a.plain_from)
    preqs = []
    for u, t, plat, ctx, cat in plain:
        st = State(rng, "any", platform=plat if plat in ("macos", "windows") else None)
        preqs.append((Req(f"plain:{cat}", st, u, target=t), ctx))
    prend = render_batch(exe, [build_request(r, not a.no_hide) for r, _ in preqs])
    for (rq, ctx), out in zip(preqs, prend):
        sid = rq.state.sid()
        errs = validate_target(rq.target)
        if errs:
            stats["dropped:invalid_plain"] += 1
            continue
        split = split_of(sid, rq.text)
        if norm(rq.text) in sealed_text and split != "test":
            stats["dropped:sealed_text"] += 1
            continue
        key = (sid, norm(rq.text))
        if key in seen:
            stats["dropped:duplicate"] += 1
            continue
        seen.add(key)
        r = row_of(rq, out, rq.target, "nightfoll-templates+context", sid, split, category="plain-" + ("block" if out["block"] else "empty"), ctx_extra=ctx)
        r["family"] = "plain-block" if out["block"] else "plain-empty"
        rows.append(r)

    out_dir = Path(os.path.expanduser(a.out))
    out_dir.mkdir(parents=True, exist_ok=True)
    by_split = {s: [r for r in rows if r["split"] == s] for s in ("train", "val", "test")}
    for s, rs in by_split.items():
        name = {"train": "train.jsonl", "val": "val.jsonl", "test": "sealed_states_test.jsonl"}[s]
        with open(out_dir / name, "w") as f:
            for r in rs:
                f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
    # The 43 sealed rows: their own states and requests, in the eval's native format, rendered where they have no history.
    sealed = out_dir / "sealed_rows43.jsonl"
    sealed.write_text(ROWS43.read_text())
    (out_dir / "sealed_rows43_texts.txt").write_text("\n".join(sorted(sealed_text)) + "\n")

    fam = Counter(r["family"] for r in rows)
    summary = {
        "seed": a.seed, "hide_unlisted": not a.no_hide, "rows": len(rows),
        "splits": {s: len(v) for s, v in by_split.items()},
        "states": len({r["state_id"] for r in rows}),
        "test_states": len({r["state_id"] for r in by_split["test"]}),
        "train_states": len({r["state_id"] for r in by_split["train"]}),
        "families": dict(sorted(fam.items())),
        "families_by_split": {s: dict(sorted(Counter(r["family"] for r in v).items())) for s, v in by_split.items()},
        "targets": dict(Counter(r["target"]["kind"] for r in rows)),
        "empty_block_rows": sum(1 for r in rows if not r["block"]),
        "block_rows": sum(1 for r in rows if r["block"]),
        "hide_apps_rows": sum(1 for r in rows if r["hide_apps"]),
        "block_tokens_mean": round(sum(r["block_tokens"] for r in rows if r["block"]) / max(1, sum(1 for r in rows if r["block"])), 1),
        "block_tokens_max": max((r["block_tokens"] for r in rows), default=0),
        "dropped": dict(sorted(stats.items())),
        "sealed_rows43": len(rows43),
        "sealed_43_text_overlap_in_train_val": sum(1 for r in rows if r["split"] != "test" and norm(r["request"]) in sealed_text),
        "state_overlap_train_test": len({r["state_id"] for r in by_split["train"]} & {r["state_id"] for r in by_split["test"]}),
    }
    (out_dir / "counts.json").write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n")
    with open(out_dir / "sample_60.jsonl", "w") as f:
        seen_f = Counter()
        for r in by_split["train"]:
            if seen_f[r["family"]] < 3:
                seen_f[r["family"]] += 1
                f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
    return summary


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True)
    ap.add_argument("--n-states", type=int, default=3000, help="reference and context requests to attempt (before drops)")
    ap.add_argument("--n-plain", type=int, default=2500)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--plain-from", default=None, help="path of ml/train (for nf_train.nf_commands); built-in set when absent")
    ap.add_argument("--helper", default=None, help="path of the context_render example binary (built with cargo when absent)")
    ap.add_argument("--no-hide", action="store_true", help="render without the hide-unlisted gate (prompt v4 behaviour)")
    a = ap.parse_args(argv)
    s = build(a)
    print(json.dumps(s, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()

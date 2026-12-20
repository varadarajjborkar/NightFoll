"""Synthetic machine states for the planner v3 rows: the `[context]` lines the agent puts above the request.

The text layout is the one of `ml/data/context_block` (`open apps`, `tabs of`); the surrounding lines (`platform:`, `frontmost:`,
`now:`, `recent:`, `[request]`) are rendered by the production code through `common.render`.
"""

from __future__ import annotations

import random
from dataclasses import dataclass, field

import build as cb  # ml/data/context_block/build.py: window and tab title pools
from common import pick
import pools

LISTED = {"macos": {"Chrome": "Google Chrome", "Brave": "Brave Browser", "VS Code": "Visual Studio Code", "Edge": "Microsoft Edge", "Word": "Microsoft Word",
                    "Excel": "Microsoft Excel", "PowerPoint": "Microsoft PowerPoint", "Teams": "Microsoft Teams", "Zen": "Zen Browser"},
          "windows": {"Chrome": "Google Chrome", "Edge": "Microsoft Edge", "Word": "Microsoft Word", "Excel": "Microsoft Excel", "PowerPoint": "Microsoft PowerPoint",
                      "Teams": "Microsoft Teams", "Brave": "Brave Browser", "Terminal": "Windows Terminal", "Camera": "Camera"}}
BROWSER_NAMES = {"Safari", "Chrome", "Firefox", "Arc", "Brave", "Comet", "Opera", "Vivaldi", "Edge", "Zen", "Orion"}


def listed(platform: str, app: str) -> str:
    """The name the app list shows for an app as the user says it."""
    return LISTED[platform].get(app, app)


@dataclass
class State:
    platform: str
    front: str  # as listed
    running: list[str]  # as listed, front first
    snapshot: dict
    block: str = ""  # context_block text (open apps, tabs of)
    tabs: list[tuple[str, str]] = field(default_factory=list)
    browser: str | None = None  # listed name of the browser the tabs belong to

    def is_running(self, platform_name: str) -> bool:
        return listed(self.platform, platform_name) in self.running


def _wins(rng: random.Random, app: str, front: bool) -> str:
    titles = cb.WINDOWS.get(app, [app])
    n = 1 if app in cb.SINGLE_WIN_APPS or rng.random() < 0.6 else rng.randint(2, 3)
    ts = [pick(rng, titles) for _ in range(n)]
    if n == 1:
        return f'1 window: "{ts[0]}"' + ("*" if front else "")
    return f"{n} windows: " + ", ".join(f'"{t}"' + ("*" if front and i == 0 else "") for i, t in enumerate(ts))


def make_state(rng: random.Random, platform: str, mode: str, running: list[str] = (), front: str | None = None, absent: list[str] = (), browser: str | None = None,
               tabs: list[tuple[str, str]] | None = None, show_apps: bool = True, min_extra: int = 0) -> State:
    """`running` and `front` are names as the user says them; `absent` apps are kept out of the list. With `browser`, the front app is that browser and its tabs are listed."""
    pool = (pools.MAC_APPS if platform == "macos" else pools.WIN_APPS)(mode)
    base = [listed(platform, a) for a in running]
    gone = {listed(platform, a).casefold() for a in absent}
    extra = [listed(platform, pick(rng, pool)) for _ in range(rng.randint(min_extra, 3))]
    apps: list[str] = []
    for a in base + extra:
        if a.casefold() not in gone and a not in apps:
            apps.append(a)
    if browser:
        front = browser
    f = listed(platform, front) if front else (apps[0] if apps else listed(platform, pick(rng, pool)))
    if f.casefold() in gone:
        f = pick(rng, [a for a in apps if a.casefold() not in gone] or [pick(rng, ["Finder" if platform == "macos" else "File Explorer"])])
    if f in apps:
        apps.remove(f)
    apps.insert(0, f)
    snap: dict = {"frontmost_app": f}
    block_tabs: list[tuple[str, str]] = []
    if browser:
        block_tabs = tabs if tabs is not None else [cb.TABS[i] for i in rng.sample(range(len(cb.TABS)), rng.randint(2, 6))]
        cur = block_tabs[0]
        snap["window_title"] = cur[0]
        snap["tab_title"] = cur[0]
        snap["browser_url"] = cur[1]
    elif rng.random() < 0.7:
        snap["window_title"] = pick(rng, cb.WINDOWS.get(f, ["Untitled", "Home", "General", "Draft"]))
    lines = []
    if show_apps:
        lines.append("open apps (* front, ~ minimised):")
        for i, a in enumerate(apps):
            mark = "*" if i == 0 else ("~" if rng.random() < 0.12 else "")
            if i == 0 and browser:
                body = f'1 window: "{block_tabs[0][0]}"*'
            else:
                body = _wins(rng, a, i == 0)
            lines.append(f"- {a}{mark} ({body})")
        if browser:
            lines.append(f"tabs of {f} front window ({len(block_tabs)}, * active):")
            for i, (t, u) in enumerate(block_tabs):
                host = u.split("//", 1)[-1].split("/", 1)[0].removeprefix("www.")
                lines.append(f'- {i + 1} "{t}" ({host})' + ("*" if i == 0 else ""))
    return State(platform, f, apps, snap, "\n".join(lines) + ("\n" if lines else ""), block_tabs, f if browser else None)


def render_req(st: State, request: str, recent: list[dict] | None = None, version: int = 3) -> dict:
    r = {"platform": st.platform, "request": request, "snapshot": st.snapshot, "version": version, "os_knowledge": True}
    if st.block:
        r["context_block"] = st.block
    if recent:
        r["recent"] = recent
    return r


def recent_item(name: str, args: dict, ok: bool, summary: str) -> dict:
    return {"call": {"name": name, "arguments": args}, "ok": ok, "summary": summary}

"""Planner rows for the pointer tools when the target is NOT in ui_tree: the `screen:<description>` ref convention (docs/design/pointer-grounding.md).

The planner has no screenshot. When the user names something on screen that ui_tree does not list, and gives no coordinates, the call carries
`ref: "screen:<description>"` (`from_ref` and `to_ref` for a drag). The agent resolves such a ref with the grounder before the call reaches the executor, building the
grounder instruction from the description with the role prefix of ml/data/mix/newaction_mix_v1.json:

    ui_drag  from_ref  ->  "Start point of the drag: <description>"      to_ref  ->  "End point of the drag: <description>"
    ui_scroll ref      ->  "Scroll area: <description>"                  ui_move ref ->  "Hover target: <description>"
    ui_click ref (modifiers, hold_ms, right click)  ->  "<description>" (the plain click prompt)

The description is the request itself with the opener and closer removed ("drag the volume slider to 75"), the same text at both ends of a drag. Everything else
(coordinates the user dictated, refs listed in ui_tree, plain keyboard shortcuts, system tools) keeps its old form; control rows below keep the model honest.

Row sources: (1) `synthetic`: templates over a vocabulary, split into a train part and a held-out part by hash (templates and vocabulary, so the eval measures new
wording and new targets); (2) `real`: the instruction of a real new-action row (tasks_*.jsonl of build_newaction_mix.py) as the request, same description rule;
(3) `modifier`/`hold` rows, synthetic only (real data has none): cmd/shift/alt/ctrl clicks, long presses and key holds, always tagged `synthetic`.
Deterministic in the seed. Every call is validated against spec/tools.json.
"""

from __future__ import annotations

import hashlib
import json
import random
import re
from typing import Any

from .nf_commands import Example, _c, _pick, _wrap, make_context, to_stt_style
from .nf_pointer import KEYS, MODS, SECS
from .toolcalls import tool_index, validate_call

PREFIX = "screen:"

SLIDERS = ["volume slider", "brightness slider", "zoom slider", "timeline scrubber", "progress bar", "price filter handle", "font size slider", "opacity slider", "speed slider",
           "playback position", "color temperature slider", "sensitivity slider", "contrast slider", "mic level slider", "gain knob", "range slider", "seek bar", "size slider"]
SLIDER_TO = ["to {n} percent", "to the middle", "all the way to the right", "all the way to the left", "to the end", "to the start", "a little to the right", "a bit to the left",
             "to {n}", "up to {n} percent", "halfway"]
TEXTS = ["first paragraph", "second paragraph", "last paragraph", "heading", "title", "first sentence", "last sentence", "caption", "quote", "code block", "address line", "bio",
         "description", "first line", "email signature", "price text", "second bullet point", "terms and conditions text", "error message", "table header"]
FILES = ["invoice.pdf", "notes.txt", "photo.jpg", "report.docx", "budget.xlsx", "slides.pptx", "screenshot.png", "resume.pdf", "contract.pdf", "recording.mp3", "draft.md", "logo.svg"]
FOLDERS = ["receipts folder", "Archive folder", "Projects folder", "Backup folder", "Taxes folder", "Photos folder", "Drafts folder", "Documents folder", "shared folder", "Desktop",
           "Trash", "Recycle Bin", "Downloads folder"]
CARDS = ["Design task", "bug card", "login ticket", "Launch card", "Review card", "payment card", "onboarding task", "Q3 goal", "research note", "hiring card"]
COLUMNS = ["Done column", "In Progress column", "Backlog", "Review column", "Doing list", "Blocked column", "Today list"]
PANES = ["sidebar", "chat list", "comments section", "file list", "main page", "terminal", "timeline", "message thread", "search results", "settings list", "code editor", "preview pane",
         "email list", "notifications panel", "product list", "playlist", "spreadsheet", "document", "feed", "table", "dropdown list", "inbox", "navigation menu", "log output"]
HOVERS = ["profile icon", "info icon", "cart icon", "Settings menu", "toolbar button", "user avatar", "help icon", "notification bell", "price tag", "file name", "tab title", "link in the footer",
          "chart bar", "map pin", "status badge", "undo button", "thumbnail", "menu bar item", "language selector", "share button", "volume icon", "truncated title"]
LINKS = ["Docs link", "Pricing link", "Blog link", "Downloads link", "Support link", "Changelog link", "Contact link", "first search result", "Careers link", "Login link",
         "Reply button", "Compose button", "Sign in button", "article title", "product image", "second result", "profile link", "Learn more link"]
HOLDS = ["Delete button", "app icon", "message", "send button", "record button", "photo", "list item", "link", "folder icon", "file", "emoji button", "home button", "voice note button"]
CLOSE_APPS = {"macos": ["Finder", "Safari", "Chrome", "Slack", "Figma", "Notion", "Photos", "Mail", "Preview", "Keynote", "Numbers"],
              "windows": ["Explorer", "Edge", "Chrome", "Slack", "Figma", "Notion", "Photos", "Outlook", "Paint", "PowerPoint", "Excel"]}
CTRL_APPS = ["Finder", "Chrome", "Safari", "Figma", "Slack", "Notion", "Explorer", "Photos", "Preview", "VS Code", "Terminal", "Mail", "Calendar", "Spotify", "Zoom"]
AMOUNTS = [("a bit", 3), ("a little", 3), ("slightly", 2), ("some", 5), ("a lot", 15), ("a page", 10), ("quite a bit", 8), ("way down", 20)]
NUMS = [10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90]


def _held(item: str, mode: str, mod: int = 5) -> bool:
    """True when the item belongs to the held-out part (about 1/mod of the items)."""
    h = int(hashlib.sha256(item.encode()).hexdigest()[:8], 16)
    return (h % mod == 0) == (mode == "eval")


def _pm(rng: random.Random, xs: list[str], mode: str) -> str:
    ok = [x for x in xs if _held(x, mode)]
    return _pick(rng, ok or xs)


def scr(desc: str) -> str:
    return PREFIX + desc


def _desc(core: str) -> str:
    """The description that rides in the ref: the request with a leading 'please' or 'can you' already removed (the generators build `core` without them)."""
    return re.sub(r"\s+", " ", core).strip().rstrip(".?!")


def _offtree_ctx(rng: random.Random, app: str, mode_tree: float = 0.3) -> dict[str, Any]:
    """Usually no ui_tree; sometimes a tree that does not list the target (so the model must not invent a ref)."""
    if rng.random() >= mode_tree:
        return {"frontmost_app": app}
    names = [("Button", _pick(rng, ["Back", "Forward", "Share", "Menu", "Search", "Close"])), ("Link", _pick(rng, ["Home", "About", "Help", "Settings"]))]
    lines = [f'e1 Window "{app}" @0,0,1440,900']
    n = rng.randrange(2, 30)
    for role, name in dict.fromkeys(names):
        n += rng.randrange(1, 3)
        lines.append(f' e{n} {role} "{name}" @{rng.randrange(0, 1300)},{rng.randrange(30, 800)},{rng.randrange(60, 220)},{rng.randrange(20, 60)}')
    return {"frontmost_app": app, "ui_tree": "\n".join(lines)}


# ---------------------------------------------------------------------------------------------------- synthetic generators (mode: train | eval)

def g_drag_slider(rng, p, mode):
    s = _pm(rng, SLIDERS, mode)
    to = _pick(rng, SLIDER_TO).format(n=_pick(rng, NUMS))
    core = _pick(rng, [f"drag the {s} {to}", f"move the {s} {to} by dragging", f"slide the {s} {to}", f"drag the {s} handle {to}"])
    d = scr(_desc(core))
    return core, [_c("ui_drag", from_ref=d, to_ref=d)], "newaction.drag"


def g_drag_text(rng, p, mode):
    t = _pm(rng, TEXTS, mode)
    core = _pick(rng, [f"select the {t} by dragging", f"highlight the {t}", f"drag to select the {t}", f"select the {t} with the mouse", f"drag across the {t}"])
    d = scr(_desc(core))
    return core, [_c("ui_drag", from_ref=d, to_ref=d)], "newaction.drag"


def g_drag_file(rng, p, mode):
    f, d_ = _pm(rng, FILES, mode), _pm(rng, FOLDERS, mode)
    core = _pick(rng, [f"drag {f} into the {d_}", f"drag {f} to the {d_}", f"drop {f} on the {d_}", f"move {f} to the {d_} by dragging", f"drag {f} onto the {d_}"])
    d = scr(_desc(core))
    return core, [_c("ui_drag", from_ref=d, to_ref=d)], "newaction.drag"


def g_drag_card(rng, p, mode):
    c, col = _pm(rng, CARDS, mode), _pm(rng, COLUMNS, mode)
    core = _pick(rng, [f"drag the {c} to the {col}", f"move the {c} to the {col} by dragging", f"drag the {c} over to the {col}"])
    d = scr(_desc(core))
    return core, [_c("ui_drag", from_ref=d, to_ref=d)], "newaction.drag"


def g_drag_resize(rng, p, mode):
    pane = _pm(rng, PANES, mode)
    core = _pick(rng, [f"resize the {pane} by dragging its edge", f"drag the divider next to the {pane} to the left", f"make the {pane} wider by dragging its border",
                       f"drag the {pane} divider to the right", f"drag the corner of the {pane} to make it bigger"])
    d = scr(_desc(core))
    return core, [_c("ui_drag", from_ref=d, to_ref=d)], "newaction.drag"


def g_drag_mod(rng, p, mode):
    f, d_ = _pm(rng, FILES, mode), _pm(rng, FOLDERS, mode)
    say, mod = _pick(rng, MODS[p])
    core = _pick(rng, [f"{say} drag {f} into the {d_}", f"hold {say} and drag {f} to the {d_}"])
    d = scr(_desc(f"drag {f} into the {d_}"))
    return core, [_c("ui_drag", from_ref=d, to_ref=d, modifiers=[mod])], "newaction.drag"


def g_scroll(rng, p, mode):
    pane = _pm(rng, PANES, mode)
    dirn = _pick(rng, ["down", "down", "up"])
    amt_say, amt = _pick(rng, AMOUNTS)
    sign = 1 if dirn == "down" else -1
    r = rng.random()
    if r < 0.55:
        core = _pick(rng, [f"scroll {dirn} in the {pane}", f"scroll the {pane} {dirn}", f"scroll {dirn} the {pane}", f"in the {pane}, scroll {dirn}"])
        return core, [_c("ui_scroll", ref=scr(_desc(f"the {pane}")), dy=sign * 5)], "newaction.scroll"
    if r < 0.85:
        core = _pick(rng, [f"scroll {dirn} {amt_say} in the {pane}", f"scroll the {pane} {dirn} {amt_say}"])
        return core, [_c("ui_scroll", ref=scr(_desc(f"the {pane}")), dy=sign * amt)], "newaction.scroll"
    n = _pick(rng, [3, 5, 10, 20, 200, 300, 500])
    unit = "lines" if n < 50 else "pixels"
    core = f"scroll the {pane} {dirn} {n} {unit}"
    return core, [_c("ui_scroll", ref=scr(_desc(f"the {pane}")), dy=sign * n)], "newaction.scroll"


def g_scroll_h(rng, p, mode):
    pane = _pm(rng, PANES, mode)
    dirn = _pick(rng, ["left", "right"])
    core = _pick(rng, [f"scroll {dirn} in the {pane}", f"scroll the {pane} to the {dirn}", f"pan the {pane} {dirn}"])
    return core, [_c("ui_scroll", ref=scr(_desc(f"the {pane}")), dx=(5 if dirn == "right" else -5))], "newaction.scroll"


def g_hover(rng, p, mode):
    h = _pm(rng, HOVERS, mode)
    if rng.random() < 0.4:
        ms = _pick(rng, list(SECS))
        say = _pick(rng, SECS[ms])
        core = _pick(rng, [f"hover over the {h} for {say}", f"hold the mouse over the {h} for {say}", f"keep the pointer on the {h} for {say}"])
        return core, [_c("ui_move", ref=scr(_desc(f"the {h}")), hold_ms=ms)], "newaction.hover"
    core = _pick(rng, [f"hover over the {h}", f"move the mouse over the {h}", f"point at the {h}", f"mouse over the {h}", f"show the tooltip for the {h}", f"move the pointer to the {h}"])
    return core, [_c("ui_move", ref=scr(_desc(f"the {h}")))], "newaction.hover"


def g_click_mod(rng, p, mode):
    t = _pm(rng, LINKS, mode)
    say, mod = _pick(rng, MODS[p])
    r = rng.random()
    if r < 0.8:
        core = _pick(rng, [f"{say} click the {t}", f"{say} click on the {t}", f"hold {say} and click the {t}"])
        return core, [_c("ui_click", ref=scr(_desc(f"the {t}")), modifiers=[mod])], "newaction.click_mod"
    (s1, m1), (s2, m2) = rng.sample(MODS[p], 2)
    if m1 == m2:
        return g_click_mod(rng, p, mode)
    core = f"{s1} {s2} click the {t}"
    return core, [_c("ui_click", ref=scr(_desc(f"the {t}")), modifiers=sorted([m1, m2]))], "newaction.click_mod"


def g_click_button(rng, p, mode):
    t = _pm(rng, LINKS + HOLDS, mode)
    b = _pick(rng, ["right", "right", "middle"])
    core = _pick(rng, [f"right click the {t}", f"right-click on the {t}", f"open the context menu on the {t}"]) if b == "right" else f"middle click the {t}"
    return core, [_c("ui_click", ref=scr(_desc(f"the {t}")), button=b)], "newaction.click_button"


def g_click_hold(rng, p, mode):
    t = _pm(rng, HOLDS, mode)
    ms = _pick(rng, list(SECS))
    say = _pick(rng, SECS[ms])
    core = _pick(rng, [f"long press the {t} for {say}", f"press and hold the {t} for {say}", f"hold down on the {t} for {say}", f"click and hold the {t} for {say}"])
    return core, [_c("ui_click", ref=scr(_desc(f"the {t}")), hold_ms=ms)], "newaction.click_hold"


def g_key_hold(rng, p, mode):
    ms = _pick(rng, list(SECS))
    say = _pick(rng, SECS[ms])
    k = _pick(rng, KEYS)
    spoken = {"space": "the space bar", "up": "the up arrow", "down": "the down arrow", "left": "the left arrow", "right": "the right arrow"}.get(k, k)
    core = _pick(rng, [f"hold {spoken} for {say}", f"keep {spoken} pressed for {say}", f"press and hold {spoken} for {say}", f"hold down {spoken} for {say}"])
    return core, [_c("ui_key", chord=k, hold_ms=ms)], "newaction.key_hold"


# controls: requests that look like the new tools but must keep their old, simpler form
def c_controls(rng, p, mode):
    n = _pick(rng, NUMS)
    app = _pick(rng, CLOSE_APPS[p])
    mod = "cmd" if p == "macos" else "ctrl"
    opts = [
        (f"select all", [_c("ui_key", chord=f"{mod}+a")], "newaction.control"),
        (f"select everything on the page", [_c("ui_key", chord=f"{mod}+a")], "newaction.control"),
        (f"set the volume to {n} percent", [_c("audio_set_volume", percent=n)], "newaction.control"),
        (f"turn the brightness down", [_c("display_change_brightness", delta=-10)], "newaction.control"),
        (f"scroll down", [_c("ui_scroll", dy=5)], "newaction.control"),
        (f"scroll up a bit", [_c("ui_scroll", dy=-3)], "newaction.control"),
        (f"copy this", [_c("ui_key", chord=f"{mod}+c")], "newaction.control"),
        (f"open {app}", [_c("app_open", app=app)], "newaction.control"),
        (f"zoom in", [_c("ui_key", chord=f"{mod}+=")], "newaction.control"),
        (f"hover at {n * 7}, {n * 5}", [_c("ui_move", x=n * 7, y=n * 5)], "newaction.control"),
        (f"drag from {n * 6}, {n * 4} to {n * 12}, {n * 4}", [_c("ui_drag", from_x=n * 6, from_y=n * 4, to_x=n * 12, to_y=n * 4)], "newaction.control"),
    ]
    core, calls, cat = _pick(rng, opts)
    return core, calls, cat


GENS = [(g_drag_slider, 3), (g_drag_text, 3), (g_drag_file, 3), (g_drag_card, 1.5), (g_drag_resize, 2), (g_drag_mod, 1), (g_scroll, 6), (g_scroll_h, 1), (g_hover, 5),
        (g_click_mod, 5), (g_click_button, 1.5), (g_click_hold, 3), (g_key_hold, 1.5), (c_controls, 9)]


def synthetic(n: int, seed: int = 0, mode: str = "train", platforms: tuple[str, ...] = ("macos", "windows"), exclude: set[str] | None = None) -> list[Example]:
    rng = random.Random(f"na-syn:{seed}:{mode}")
    idx = tool_index()
    gens, wts = [g for g, _ in GENS], [w for _, w in GENS]
    out: list[Example] = []
    seen: set[str] = set(exclude or ())
    tries = 0
    while len(out) < n and tries < n * 60:
        tries += 1
        p = _pick(rng, list(platforms))
        core, calls, cat = rng.choices(gens, wts)[0](rng, p, mode)
        # template held-out: for eval, keep only a hash part of the core text; for train, drop that part (wording split on top of the vocabulary split)
        if mode == "train" and _held(core, "eval", 7) and cat != "newaction.control":
            continue
        if mode == "eval" and not _held(core, "eval", 7) and rng.random() < 0.7 and cat != "newaction.control":
            continue
        utt = core
        if rng.random() < 0.3:
            utt = _wrap(rng, utt)
        if rng.random() < 0.3:
            utt = to_stt_style(utt, rng)
        e = Example(utt, "calls", calls, category=cat, platform=p)
        e.tag = "synthetic"  # type: ignore[attr-defined]
        e.context = make_context(rng, p, _offtree_ctx(rng, _pick(rng, CTRL_APPS)))
        for c in e.calls:
            problems = validate_call(c, idx)
            if problems:
                raise AssertionError(f"newaction generator bug, invalid call {c}: {problems}")
        key = e.utterance.casefold()
        if key in seen:
            continue
        seen.add(key)
        out.append(e)
    return out


# ---------------------------------------------------------------------------------------------------- real instructions

OPENERS = re.compile(r"^(please |kindly |now |next |then |okay |ok |so |first |finally |could you |can you |you should |you need to |we need to |let's |go ahead and )+", re.I)


def real_request(instruction: str) -> str:
    s = re.sub(r"\s+", " ", instruction).strip()
    s = OPENERS.sub("", s)
    return s[:1].lower() + s[1:] if s else s


def from_tasks(tasks: list[dict], seed: int = 0, exclude: set[str] | None = None) -> list[tuple[Example, dict]]:
    """Planner examples from real new-action tasks (tasks_*.jsonl rows): the instruction is the request, the call carries its description."""
    rng = random.Random(f"na-real:{seed}")
    idx = tool_index()
    out: list[tuple[Example, dict]] = []
    seen: set[str] = set(exclude or ())
    for t in tasks:
        ins = t["instruction"]
        if t.get("generated_instruction") or len(ins) > 115 or len(ins) < 12 or t["source"] in ("molmoweb",):
            continue
        if t["tool"] == "ui_move" and t["source"] == "agentnet":
            continue  # AgentNet moves prepare a click, they are not requested hovers
        core = real_request(ins)
        d = scr(_desc(core))
        if t["tool"] == "ui_drag":
            calls = [_c("ui_drag", from_ref=d, to_ref=d)]
            cat = "newaction.drag"
        elif t["tool"] == "ui_scroll":
            dy = t["args"].get("dy", 0)
            if not dy:
                continue
            low = core.lower()
            mag = min(abs(int(dy)), 20)
            if re.search(r"slightly|a bit|a little|small|slowly|just a", low):
                mag = min(mag, 3)
            elif re.search(r"all the way|bottom|end of|top of|far", low):
                mag = max(mag, 15)
            dy = mag if dy > 0 else -mag
            calls = [_c("ui_scroll", ref=d, dy=dy)]
            cat = "newaction.scroll_real"
        else:
            calls = [_c("ui_move", ref=d)]
            cat = "newaction.hover"
        p = t["platform"] if t["platform"] in ("macos", "windows") else _pick(rng, ["macos", "windows"])
        utt = core
        if rng.random() < 0.2:
            utt = _wrap(rng, utt)
        key = utt.casefold()
        if key in seen:
            continue
        seen.add(key)
        e = Example(utt, "calls", calls, category=cat, platform=p)
        e.tag = "real"  # type: ignore[attr-defined]
        app = t.get("app") or _pick(rng, CTRL_APPS)
        e.context = make_context(rng, p, _offtree_ctx(rng, app.title() if app.islower() else app))
        for c in e.calls:
            problems = validate_call(c, idx)
            if problems:
                raise AssertionError(f"newaction real bug, invalid call {c}: {problems}")
        out.append((e, t))
    return out


def to_planner_row(e: Example, split: str, source: str) -> dict[str, Any]:
    h = hashlib.sha256((e.utterance + e.signature()).encode()).hexdigest()[:12]
    return {"id": f"na-{h}", "source": source, "category": e.category, "platform": e.platform, "context": e.context,
            "messages": [{"role": "user", "content": e.utterance}], "tools": "nightfoll", "target": e.target(), "split": split, "tag": getattr(e, "tag", "synthetic")}


def dumps(rows: list[dict]) -> str:
    return "\n".join(json.dumps(r, ensure_ascii=False, sort_keys=True) for r in rows) + "\n"

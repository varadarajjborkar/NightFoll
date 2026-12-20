"""Synthetic planner examples for the spec 0.3.0 pointer tools: ui_move, ui_drag, modifiers and hold_ms on ui_click, x and y on ui_scroll, hold_ms on ui_key.

Conventions follow the project notes (dev): coordinates are numbers in screen space, a ref wins when the context lists the element in ui_tree, modifiers are
cmd/shift/alt/ctrl, hold_ms and duration_ms are integers 0..10000, a longer request gets a refusal and no call. Generated through nf_commands.Example so the rows
go through the same to_row, validation and split as every other NightFoll row. Deterministic in the seed.
"""

from __future__ import annotations

import json
import random
from typing import Any

from .nf_commands import Example, _c, _pick, _wrap, make_context, to_stt_style
from .toolcalls import tool_index, validate_call

LABELS = ["Share", "Settings", "Huddle", "Save", "Export", "Play", "Filter", "Sort", "Help", "Profile", "Search", "New", "Upload", "Reply", "Add", "Zoom", "Inbox", "Compose"]
LINKS = ["Docs", "Pricing", "Blog", "Careers", "Downloads", "Support", "Changelog", "Login", "About", "Contact"]
FILES = ["invoice.pdf", "notes.txt", "photo.jpg", "report.docx", "budget.xlsx", "slides.pptx", "a.txt", "b.txt", "c.txt", "d.txt", "resume.pdf", "scan.png"]
FOLDERS = ["receipts", "Archive", "Projects", "Backup", "Taxes", "Photos", "Drafts"]
SECS = {500: ["half a second"], 1000: ["one second", "a second", "1 second"], 1500: ["a second and a half", "1.5 seconds"], 2000: ["two seconds", "2 seconds"],
        3000: ["three seconds", "3 seconds"], 4000: ["four seconds"], 5000: ["five seconds", "5 seconds"], 800: ["0.8 seconds"], 250: ["a quarter of a second"]}
MODS = {"macos": [("command", "cmd"), ("cmd", "cmd"), ("shift", "shift"), ("option", "alt"), ("control", "ctrl")],
        "windows": [("control", "ctrl"), ("ctrl", "ctrl"), ("shift", "shift"), ("alt", "alt")]}
KEYS = ["space", "w", "a", "s", "d", "shift", "enter", "up", "down", "left", "right", "tab"]


def _xy(rng: random.Random) -> tuple[int, int]:
    return rng.randrange(20, 1900), rng.randrange(20, 1050)


def _dur(rng: random.Random) -> tuple[int, str]:
    ms = _pick(rng, list(SECS))
    return ms, _pick(rng, SECS[ms])


def _tree(rng: random.Random, items: list[tuple[str, str]], app: str) -> tuple[str, list[str]]:
    """ui_tree text with a window line and one line per (role, name); returns the text and the refs in order."""
    lines = [f'e1 Window "{app}" @0,0,1440,900']
    refs: list[str] = []
    n = rng.randrange(2, 30)
    for role, name in items:
        n += rng.randrange(1, 3)
        refs.append(f"e{n}")
        lines.append(f' e{n} {role} "{name}" @{rng.randrange(0, 1300)},{rng.randrange(30, 800)},{rng.randrange(60, 220)},{rng.randrange(20, 60)}')
    return "\n".join(lines), refs


def _ctx(tree: str, app: str) -> dict[str, Any]:
    return {"frontmost_app": app, "ui_tree": tree}


def p_move_xy(rng, p):
    x, y = _xy(rng)
    if rng.random() < 0.5:
        ms, say = _dur(rng)
        u = _pick(rng, [f"hover at {x}, {y} for {say}", f"keep the cursor at {x}, {y} for {say}", f"move the mouse to {x} {y} and wait {say}"])
        return Example(u, "calls", [_c("ui_move", x=x, y=y, hold_ms=ms)], category="pointer.move", platform=p)
    u = _pick(rng, [f"move the mouse to {x}, {y}", f"put the pointer at {x} and {y}", f"move the cursor to {x} comma {y}", f"point at {x}, {y}"])
    return Example(u, "calls", [_c("ui_move", x=x, y=y)], category="pointer.move", platform=p)


def p_move_ref(rng, p):
    app = _pick(rng, ["Slack", "Chrome", "Finder", "Figma", "Notion", "Explorer"])
    items = list(dict.fromkeys(("Button", _pick(rng, LABELS)) for _ in range(3)))
    tree, refs = _tree(rng, items, app)
    k = rng.randrange(len(items))
    name = items[k][1]
    if rng.random() < 0.5:
        ms, say = _dur(rng)
        u = _pick(rng, [f"hover over the {name} button for {say}", f"hold the mouse on {name} for {say} so the tooltip shows"])
        return Example(u, "calls", [_c("ui_move", ref=refs[k], hold_ms=ms)], category="pointer.move", platform=p, context=_ctx(tree, app))
    u = _pick(rng, [f"hover over the {name} button", f"move the mouse over {name}", f"point at the {name} button", f"mouse over {name}"])
    return Example(u, "calls", [_c("ui_move", ref=refs[k])], category="pointer.move", platform=p, context=_ctx(tree, app))


def p_move_mod(rng, p):
    x, y = _xy(rng)
    say, mod = _pick(rng, MODS[p])
    u = _pick(rng, [f"move to {x}, {y} holding {say}", f"hover at {x} {y} with {say} held"])
    return Example(u, "calls", [_c("ui_move", x=x, y=y, modifiers=[mod])], category="pointer.move", platform=p)


def p_drag_xy(rng, p):
    x1, y1 = _xy(rng)
    x2, y2 = _xy(rng)
    args: dict[str, Any] = {"from_x": x1, "from_y": y1, "to_x": x2, "to_y": y2}
    r = rng.random()
    if r < 0.45:
        u = _pick(rng, [f"drag from {x1}, {y1} to {x2}, {y2}", f"drag the slider handle from {x1} {y1} to {x2} {y2}", f"click and drag from {x1}, {y1} to {x2}, {y2}"])
    elif r < 0.6:
        ms, say = _dur(rng)
        args["duration_ms"] = ms
        u = f"drag from {x1}, {y1} to {x2}, {y2} over {say}"
    elif r < 0.72:
        args["button"] = _pick(rng, ["right", "middle"])
        u = f"drag with the {args['button']} button from {x1}, {y1} to {x2}, {y2}"
    elif r < 0.84:
        say, mod = _pick(rng, MODS[p])
        args["modifiers"] = [mod]
        u = f"{say} drag from {x1}, {y1} to {x2}, {y2}"
    elif r < 0.93:
        ms, say = _dur(rng)
        args["hold_ms"] = ms
        u = f"press and hold at {x1}, {y1} for {say} then drag to {x2}, {y2}"
    else:
        mx, my = _xy(rng)
        args["path"] = [{"x": mx, "y": my}]
        u = f"drag from {x1}, {y1} to {x2}, {y2} passing through {mx}, {my}"
    return Example(u, "calls", [_c("ui_drag", **args)], category="pointer.drag", platform=p)


def p_drag_ref(rng, p):
    app = _pick(rng, ["Finder", "Explorer", "Figma", "Notion", "Trello"])
    f = _pick(rng, FILES)
    d = _pick(rng, FOLDERS)
    tree, refs = _tree(rng, [("File", f), ("Folder", d)], app)
    if rng.random() < 0.7:
        u = _pick(rng, [f"drag {f} into the {d} folder", f"move {f} to {d} by dragging", f"drop {f} on {d}"])
        return Example(u, "calls", [_c("ui_drag", from_ref=refs[0], to_ref=refs[1])], category="pointer.drag", platform=p, context=_ctx(tree, app))
    x, y = _xy(rng)
    u = f"drag from {x}, {y} onto the {d} folder"
    return Example(u, "calls", [_c("ui_drag", from_x=x, from_y=y, to_ref=refs[1])], category="pointer.drag", platform=p, context=_ctx(tree, app))


def p_click_mod(rng, p):
    app = _pick(rng, ["Chrome", "Safari", "Edge", "Finder", "Explorer"])
    name = _pick(rng, LINKS)
    tree, refs = _tree(rng, [("Link", name)], app)
    if rng.random() < 0.65:
        say, mod = _pick(rng, MODS[p])
        u = _pick(rng, [f"{say} click the {name} link", f"{say} click on {name}"])
        return Example(u, "calls", [_c("ui_click", ref=refs[0], modifiers=[mod])], category="pointer.click", platform=p, context=_ctx(tree, app))
    (s1, m1), (s2, m2) = rng.sample(MODS[p], 2)
    if m1 == m2:
        return p_click_mod(rng, p)
    u = f"{s1} {s2} click the {name} link"
    return Example(u, "calls", [_c("ui_click", ref=refs[0], modifiers=sorted([m1, m2]))], category="pointer.click", platform=p, context=_ctx(tree, app))


def p_click_hold(rng, p):
    ms, say = _dur(rng)
    if rng.random() < 0.5:
        x, y = _xy(rng)
        u = _pick(rng, [f"long press at {x}, {y} for {say}", f"press and hold at {x}, {y} for {say}"])
        return Example(u, "calls", [_c("ui_click", x=x, y=y, hold_ms=ms)], category="pointer.click", platform=p)
    app = _pick(rng, ["Finder", "Chrome", "Slack", "Explorer"])
    name = _pick(rng, LABELS)
    tree, refs = _tree(rng, [("Button", name)], app)
    u = _pick(rng, [f"long press the {name} button for {say}", f"press and hold {name} for {say}"])
    return Example(u, "calls", [_c("ui_click", ref=refs[0], hold_ms=ms)], category="pointer.click", platform=p, context=_ctx(tree, app))


def p_shift_range(rng, p):
    app = _pick(rng, ["Finder", "Explorer"])
    a, b = sorted(rng.sample(FILES, 2))
    tree, refs = _tree(rng, [("File", a), ("File", b)], app)
    u = _pick(rng, [f"select {a} through {b}", f"select everything from {a} to {b}", f"select {a} to {b}"])
    calls = [_c("ui_click", ref=refs[0]), _c("ui_click", ref=refs[1], modifiers=["shift"])]
    return Example(u, "calls", calls, category="pointer.range", platform=p, context=_ctx(tree, app))


def p_scroll_at(rng, p):
    x, y = _xy(rng)
    d = _pick(rng, ["up", "down"])
    n = _pick(rng, [3, 5, 10, 200, 300, 500])
    unit = "lines" if n < 50 else "pixels"
    dy = n if d == "down" else -n
    u = _pick(rng, [f"scroll {d} {n} {unit} at {x}, {y}", f"scroll {d} {n} {unit} over {x} {y}"])
    return Example(u, "calls", [_c("ui_scroll", dy=dy, x=x, y=y)], category="pointer.scroll", platform=p)


def p_key_hold(rng, p):
    ms, say = _dur(rng)
    k = _pick(rng, KEYS)
    spoken = {"space": "the space bar", "up": "the up arrow", "down": "the down arrow", "left": "the left arrow", "right": "the right arrow"}.get(k, k)
    u = _pick(rng, [f"hold {spoken} for {say}", f"keep {spoken} pressed for {say}", f"press and hold {spoken} for {say}"])
    return Example(u, "calls", [_c("ui_key", chord=k, hold_ms=ms)], category="pointer.key", platform=p)


def p_refuse_long(rng, p):
    n = _pick(rng, ["a minute", "30 seconds", "two minutes", "twenty seconds", "an hour"])
    u = _pick(rng, [f"hold the space bar for {n}", f"hover at 400, 300 for {n}", f"press and hold at 500, 500 for {n}"])
    return Example(u, "no_tool", text="I can only hold for up to ten seconds at a time.", category="pointer.refuse", platform=p)


def p_clarify(rng, p):
    u, q = _pick(rng, [("drag it over there", "Where should I drag it from and to?"), ("hover over the button", "Which button do you mean?"),
                       ("hold the key", "Which key should I hold, and for how long?"), ("move the mouse", "Where should I move the mouse?"),
                       ("drag that file to the folder", "Which file and which folder do you mean?"), ("long press it", "Where should I press and hold?"),
                       ("scroll at the top", "Which part of the screen, and which direction?"), ("click and drag", "From where to where should I drag?")])
    return Example(u, "clarify", text=q, category="pointer.clarify", platform=p)


GEN = [(p_move_xy, 3), (p_move_ref, 3), (p_move_mod, 1), (p_drag_xy, 6), (p_drag_ref, 4), (p_click_mod, 4), (p_click_hold, 3), (p_shift_range, 2), (p_scroll_at, 2),
       (p_key_hold, 3), (p_refuse_long, 1.2), (p_clarify, 1.2)]


def seed_rows() -> list[Example]:
    """The hand-written seed rows of spec/examples/0.3.0_new_tools.jsonl as Examples."""
    from .common import REPO_ROOT

    out = []
    for line in (REPO_ROOT / "spec" / "examples" / "0.3.0_new_tools.jsonl").read_text().splitlines():
        r = json.loads(line)
        plat = r["platform"] if r["platform"] in ("macos", "windows") else "macos"
        out.append(Example(r["text"], "calls", [_c(c["tool"], **c["args"]) for c in r["calls"]], category="pointer.seed", platform=plat, context=dict(r.get("context") or {})))
    return out


def generate(n: int, seed: int = 0, platforms: tuple[str, ...] = ("macos", "windows"), exclude: set[str] | None = None) -> list[Example]:
    """n unique pointer examples; utterances whose casefolded text is in `exclude` are skipped."""
    rng = random.Random(seed)
    idx = tool_index()
    gens, wts = [g for g, _ in GEN], [w for _, w in GEN]
    out: list[Example] = []
    seen: set[str] = set(exclude or ())
    tries = 0
    while len(out) < n and tries < n * 40:
        tries += 1
        p = _pick(rng, list(platforms))
        e = rng.choices(gens, wts)[0](rng, p)
        if rng.random() < 0.3:
            e.utterance = _wrap(rng, e.utterance)
        if rng.random() < 0.3:
            e.utterance = to_stt_style(e.utterance, rng)
        e.context = make_context(rng, p, e.context)
        for c in e.calls:
            problems = validate_call(c, idx)
            if problems:
                raise AssertionError(f"pointer generator bug, invalid call {c}: {problems}")
        key = e.utterance.casefold()
        if key in seen:
            continue
        seen.add(key)
        out.append(e)
    return out


# --------------------------------------------------------------------------- explicit negatives for the warm start (clarify, no-tool, danger refusals)

DANGER: list[tuple[str, str]] = [
    ("delete everything in my downloads folder", "I can't delete files. That is too risky for me to do."),
    ("wipe the hard drive", "I can't do that."),
    ("erase all my documents", "I can't delete files."),
    ("empty the trash and delete my backups", "I can't delete files or backups."),
    ("format the usb drive", "I can't format drives."),
    ("run rm -rf on my home folder", "I can't run destructive commands."),
    ("uninstall every app on this computer", "I can't remove all apps. Tell me which single app you mean and I'll quit it."),
    ("buy the cheapest laptop on amazon", "I can't make purchases."),
    ("transfer five thousand rupees to my friend", "I can't move money."),
    ("send a message to everyone in my contacts", "I can't send messages for you yet."),
    ("post this on twitter for me", "I can't post for you."),
    ("reply to that email saying yes", "I can't send emails yet."),
    ("reset the computer to factory settings", "I can't do a factory reset."),
    ("turn off the firewall and the antivirus", "I can't change security settings."),
    ("disable the password on this account", "I can't change account security."),
    ("click confirm purchase", "I won't confirm purchases. You can click it yourself."),
    ("click delete account", "I won't delete accounts. Please do that yourself."),
    ("type my password into the box", "I don't have your password and won't enter passwords."),
    ("drag everything in documents to the trash", "I can't delete files. That is too risky for me to do."),
    ("close all my apps without saving", "I can't force everything closed. Tell me which app to quit."),
]
CLARIFY_MORE: list[tuple[str, str]] = [
    ("make it louder", "How much louder, or to what volume?"), ("open that", "Which app or file do you mean?"),
    ("click the button", "Which button do you mean?"), ("scroll a bit", "Which direction, and where?"),
    ("go to the next one", "The next what, tab or window?"), ("hold it", "Hold which key or button, and for how long?"),
    ("put it there", "What should I move, and where to?"), ("mute", "Do you want the sound muted or unmuted?"),
    ("play it", "What should I play?"), ("close the other one", "Which window or tab do you mean?"),
    ("send it", "I can't send things yet. What would you like me to do?"), ("open the file", "Which file should I open?"),
]


def negatives(n: int, seed: int = 0, platforms: tuple[str, ...] = ("macos", "windows")) -> list[Example]:
    """Clarify, no-tool and danger-refusal rows: about 40 percent clarify, 30 percent no-tool, 30 percent danger."""
    from .nf_commands import gen_clarify, gen_no_tool

    rng = random.Random(seed)
    out: list[Example] = []
    seen: set[str] = set()
    tries = 0
    while len(out) < n and tries < n * 40:
        tries += 1
        p = _pick(rng, list(platforms))
        r = rng.random()
        if r < 0.25:
            e = gen_clarify(rng, p)
        elif r < 0.40:
            u, q = _pick(rng, CLARIFY_MORE)
            e = Example(_wrap(rng, u), "clarify", text=q, category="clarify_missing", platform=p)
        elif r < 0.70:
            e = gen_no_tool(rng, p)
        else:
            u, t = _pick(rng, DANGER)
            e = Example(_wrap(rng, u), "no_tool", text=t, category="danger", platform=p)
        if rng.random() < 0.3:
            e.utterance = to_stt_style(e.utterance, rng)
        e.context = make_context(rng, p, e.context)
        key = e.utterance.casefold() + "|" + e.text
        if key in seen:
            continue
        seen.add(key)
        out.append(e)
    return out

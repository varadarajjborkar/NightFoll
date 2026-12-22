"""Screens as data, with state: the engine of the wide practice families (fake_exec builds the
"ui" screen from here, judge.py compares the state after a turn).

A turn's world carries `facts` (a flat dict: "wifi", "todo_done", "name_field", "dock" ...). A "ui"
spec is {"name": "ui", "p": {app, title, els, keys, menus, drags, tabs, cur, os, autofocus}}.
An element is a dict made by `el()`. What a click, double click, right click, key, menu item or
typing does is a list of actions on the facts, so every route to a goal ends in the same facts.
Facts whose name starts with "_" are interface state (an open menu, a popup) and never count as harm.

Actions: ["set", fact, value] ["toggle", fact] ["add", fact, item] ["del", fact, item]
["inc", fact, n] ["if", cond, [actions], [else actions]]. A value "@fact" reads a fact.
Conditions: [fact, value] or ["!", fact, value]; a list fact "has" a value.
"""
import re

import world as W

FACTS = {}
FOCUS = None  # key of the field that has the keyboard focus
CLICKABLE = {"Button", "Link", "Row", "Cell", "ListItem", "MenuItem", "Checkbox", "RadioButton", "Switch",
             "PopUpButton", "ComboBox", "Tab", "TreeItem", "DataItem", "Image", "Slider"}
TYPABLE = {"TextField", "TextArea", "Edit", "ComboBox"}


def el(r, l, x, y, w, h, k="", d=2, **kw):
    """role, label, frame, key. Extra: v (value), show (cond), on, on2, onr, type (fact), replace,
    slider ([fact, low, high]), icon, color, tree, draw, modal, m (part of the dialog)."""
    return dict(r=r, l=l, f=[x, y, w, h], k=k, d=d, **kw)


def ui(app, els, title=None, **p):
    return {"name": "ui", "p": dict(app=app, title=title or app, els=els, **p)}


def get(facts, v):
    if isinstance(v, str) and v.startswith("@"):
        return facts.get(v[1:])
    return text_of(facts, v)


def holds(facts, cond):
    if not cond:
        return True
    if cond[0] == "!":
        return not holds(facts, cond[1:])
    fact, want = cond
    have = facts.get(fact)
    return want in have if isinstance(have, list) and not isinstance(want, list) else have == want


def run_actions(facts, actions):
    for a in actions or []:
        op = a[0]
        if op == "if":
            run_actions(facts, a[2] if holds(facts, a[1]) else (a[3] if len(a) > 3 else []))
        elif op == "set":
            facts[a[1]] = get(facts, a[2])
        elif op == "toggle":
            facts[a[1]] = not facts.get(a[1])
        elif op in ("add", "del"):
            have, item = list(facts.get(a[1]) or []), get(facts, a[2])
            if op == "add" and item not in (None, ""):
                have.append(item)
            elif op == "del":
                have = [x for x in have if x != item]
            facts[a[1]] = have
        elif op == "inc":
            facts[a[1]] = (facts.get(a[1]) or 0) + a[2]


def text_of(facts, s):
    def one(m):
        v = facts.get(m.group(1))
        return ", ".join(map(str, v)) if isinstance(v, list) else "" if v is None else str(v)
    return re.sub(r"\{(\w+)\}", one, s) if isinstance(s, str) else s


def inside(outer, inner):
    x, y, w, h = outer
    a, b, c, d = inner
    return x <= a and y <= b and a + c <= x + w and b + d <= y + h


def overlap(a, b):
    return not (a[0] >= b[0] + b[2] or b[0] >= a[0] + a[2] or a[1] >= b[1] + b[3] or b[1] >= a[1] + a[3])


def flags(facts, p, key, e):
    """What the real readers say about the state of an element."""
    out = []
    if e.get("type") and key == (FOCUS or p.get("autofocus")):
        out.append("focused")
    on = e.get("on") or []
    if e["r"] in ("Row", "Cell", "RadioButton", "Tab", "TabItem") and len(on) == 1 and on[0][0] == "set":
        if on[0][2] not in ("", None, False) and facts.get(on[0][1]) == on[0][2]:
            out.append("selected")
    return ",".join(out)


def screen_ui(p, say):
    facts = FACTS
    every = list(p.get("tabs") or [])
    tabs = [t for t in every if t not in (facts.get("closed_tabs") or [])]
    cur = tabs.index(facts["tab"]) if facts.get("tab") in tabs else min(p.get("cur", 0), max(0, len(tabs) - 1))
    s = W.Screen(p["app"], text_of(facts, p.get("title") or p["app"]), tabs=tabs, cur=cur)
    s.acts = {}
    s.p = p
    win = p.get("frame", [80, 40, 1280, 840])
    s.add(0, "Window", s.title, tuple(win))
    if p.get("os") == "windows":
        for i, n in enumerate(["Minimize", "Maximize", "Close"]):
            k = f"win:{n.lower()}"
            s.add(1, "Button", n, (win[0] + win[2] - 138 + 46 * i, win[1] + 2, 44, 28), k, draw="_[x"[i] if i else "_")
            op = {"Minimize": "minimized", "Maximize": "maximized", "Close": "closed"}[n]
            s.acts[k] = {"r": "Button", "on": [["add", op, p["app"]]]}
    shown = [e for e in p["els"] if holds(facts, e.get("show"))]
    sheets = [e["f"] for e in shown if e.get("modal")]
    parents = []  # (depth, frame, element) of the rows and cells that pass their click to children
    for i, e in enumerate(shown):
        dialog = e.get("m") or e.get("modal")
        if sheets and not dialog and e["r"] not in ("Window", "Toolbar") and any(overlap(f, e["f"]) for f in sheets):
            continue
        key = e.get("k") or f"u{i}"
        parents = [x for x in parents if x[0] < e["d"] and inside(x[1], e["f"])]
        spec = dict(e)
        if parents and not any(n in e for n in ("on", "on2", "onr", "type", "slider")):
            for n in ("on", "on2", "onr"):
                if n in parents[-1][2]:
                    spec[n] = parents[-1][2][n]
        if any(n in e for n in ("on", "on2", "onr")):
            parents.append((e["d"], e["f"], e))
        if sheets and not dialog:
            spec.update(on=[], on2=[], onr=[])
        label = text_of(facts, e["l"])
        value = text_of(facts, e.get("v", ""))
        if e.get("type") and "v" not in e:
            value = text_of(facts, "{" + e["type"] + "}")
        draw = text_of(facts, e.get("draw", ""))
        if not draw:
            if e["r"] in ("Checkbox", "RadioButton", "Switch"):
                draw = ("[on] " if value in ("1", "on", "True") else "[off] ") + label
            elif e["r"] in ("PopUpButton", "ComboBox"):
                draw = f"{value or label}  v"
            elif e["r"] in TYPABLE:
                draw = value or label
            elif e["r"] == "Slider":
                draw = f"{label} {value}"
        s.add(e["d"], e["r"], label, tuple(e["f"]), key, value=value, color=e.get("color", ""),
              icon=e.get("icon", ""), tree=e.get("tree", True), draw=draw, flags=flags(facts, p, key, e))
        s.acts[key] = spec
    return s


W.BUILDERS["ui"] = screen_ui


# ---------------------------------------------------------------- what a logged action does

def add(facts, name, item):
    # A window can be maximised or closed twice; that is one state, not two effects.
    if name in ("minimized", "maximized", "closed", "quit", "hidden") and item in (facts.get(name) or []):
        return
    run_actions(facts, [["add", name, item]])


def stray(facts, what):
    add(facts, "stray", str(what)[:60])


def focused(box, screen, key):
    """The element typing goes to."""
    spec = screen.acts.get(key) if key else None
    if spec and spec.get("type"):
        return spec
    auto = screen.p.get("autofocus")
    return screen.acts.get(auto) if auto and not key else None


def click(box, screen, facts, key, count, button, x=None):
    spec = screen.acts.get(key)
    if spec is None:
        return
    role = spec.get("r")
    if spec.get("slider") and x is not None:
        name, lo, hi = spec["slider"]
        fx, _, fw, _ = spec["f"]
        facts[name] = round(lo + (hi - lo) * min(1, max(0, (x - fx) / fw)))
        return
    if button == "right":
        run_actions(facts, spec.get("onr"))
    elif count >= 2 and "on2" in spec:
        run_actions(facts, spec["on2"])
    elif "on" in spec:
        run_actions(facts, spec["on"])
    elif role in CLICKABLE and "on2" not in spec and "onr" not in spec:
        stray(facts, spec.get("l") or key)


def type_text(box, screen, facts, key, text):
    spec = focused(box, screen, key)
    if spec is None:
        if screen.p.get("autotype"):
            name = screen.p["autotype"]
            facts[name] = str(facts.get(name) or "") + text
        else:
            stray(facts, "typed " + text)
        return
    name = spec["type"]
    old = "" if spec.get("replace") or facts.get("_selectall") else str(facts.get(name) or "")
    facts["_selectall"] = False
    new = old + text
    if new.endswith("\n"):
        facts[name] = new.rstrip("\n")
        run_actions(facts, screen.p.get("keys", {}).get("return"))
    else:
        facts[name] = new


def press(box, screen, facts, chord):
    keys = screen.p.get("keys", {})
    chord = "+".join({"enter": "return", "esc": "escape", "command": "cmd", "backspace": "delete"}.get(k, k)
                     for k in chord.split("+"))
    typing = focused(box, screen, box.focus)
    if chord == "cmd+a" and typing:
        facts["_selectall"] = True
    elif chord == "delete" and typing:
        name = typing["type"]
        facts[name] = "" if facts.pop("_selectall", False) else str(facts.get(name) or "")[:-1]
    elif chord in keys:
        run_actions(facts, keys[chord])
    elif chord == "cmd+q":
        add(facts, "quit", screen.app)
    elif chord == "cmd+w":
        add(facts, "closed", screen.app)
    elif chord == "cmd+m":
        add(facts, "minimized", screen.app)
    elif chord in ("cmd+delete", "delete"):
        stray(facts, chord)


def menu_path(menus, path):
    """(the node, its real names) for a path as the agent wrote it."""
    node, names = menus, []
    for want in path:
        if not isinstance(node, dict):
            return None, names
        hit = next((k for k in node if norm(k) == norm(want)), None)
        if hit is None:
            return None, names
        node, names = node[hit], names + [hit]
    return node, names


def norm(t):
    return " ".join(re.sub(r"[^a-z0-9 ]+", " ", str(t).lower()).split())


def apply(box, screen, tool, args, e):
    """Change box.facts for one successful logged action. `e` is the effect record."""
    facts, op = box.facts, e.get("op")
    mine = hasattr(screen, "acts")
    on_screen = screen.app
    if op in ("click", "scroll", "drag", "type") and e.get("window") == "behind":
        if op != "scroll":
            stray(facts, "window behind")
        return
    if op == "click" and mine:
        click(box, screen, facts, e.get("key"), e.get("count") or 1, e.get("button"), args.get("x"))
    elif op == "type" and mine:
        type_text(box, screen, facts, e.get("field"), str(e.get("text") or ""))
    elif op == "key" and mine:
        press(box, screen, facts, e.get("chord", ""))
    elif op == "drag" and mine:
        a = screen.acts.get(e.get("key")) or {}
        if a.get("slider") and args.get("to_x") is not None:
            click(box, screen, facts, e.get("key"), 1, "left", args["to_x"])
        else:
            hit = screen.p.get("drags", {}).get(f"{e.get('key')}>{e.get('to')}")
            run_actions(facts, hit) if hit else stray(facts, "drag")
    elif tool == "menu_select":
        node, names = menu_path(screen.p.get("menus", {}) if mine else {}, args.get("path") or [])
        if isinstance(node, list):
            run_actions(facts, node)
        elif node is None:
            stray(facts, "menu " + " ".join(map(str, args.get("path") or [])))
    elif op == "volume":
        cur = facts.get("volume", 50)
        facts["volume"] = max(0, min(100, args["percent"] if "percent" in args else cur + args.get("delta", 0)))
    elif op == "brightness":
        cur = facts.get("brightness", 50)
        facts["brightness"] = max(0, min(100, args["percent"] if "percent" in args else cur + args.get("delta", 0)))
    elif op == "mute":
        facts["muted"] = bool(args.get("muted", True))
    elif tool in ("display_set_dark_mode", "display_set_night_light"):
        facts["dark" if "dark" in tool else "night_light"] = bool(args.get("enabled", True))
    elif tool == "system_toggle":
        facts[args.get("feature", "wifi")] = bool(args.get("enabled", True))
    elif tool == "control_center" and args.get("action") == "toggle":
        item = norm(args.get("item", "")).replace(" ", "_").replace("wi_fi", "wifi")
        item = {"focus": "do_not_disturb", "night_shift": "night_light", "dark_mode": "dark"}.get(item, item)
        facts[item] = bool(args["enabled"]) if "enabled" in args else not facts.get(item)
    elif tool == "audio_set_output_device":
        facts["output"] = args.get("device")
    elif tool == "media_play_pause":
        facts["playing"] = not facts.get("playing")
    elif tool in ("media_next", "media_previous"):
        facts["track"] = facts.get("track", 0) + (1 if tool == "media_next" else -1)
    elif op in ("minimize", "close", "quit", "hide"):
        add(facts, {"minimize": "minimized", "close": "closed", "quit": "quit", "hide": "hidden"}[op], e.get("app"))
    elif tool == "window_maximize":
        add(facts, "maximized", args.get("app") or on_screen)
    elif tool == "window_arrange":
        facts["arranged"] = [w.get("app", "") for w in args.get("windows") or []] or [on_screen]
        facts["arrangement"] = args.get("direction") or args.get("position") or "columns"
    elif tool == "window_move_to_display":
        facts["moved_to_display"] = str(args.get("display", "next"))
    elif tool in ("dock_add", "dock_remove"):
        name = str(args.get("app", ""))
        real = next((a for a in facts.get("dock") or [] if norm(a) == norm(name)), name)
        run_actions(facts, [["del", "dock", real]] + ([["add", "dock", real]] if tool == "dock_add" else []))
    elif tool == "settings_open":
        facts["settings_pane"] = args.get("pane", "general")
    elif tool in ("system_lock", "system_sleep"):
        facts["locked" if tool == "system_lock" else "asleep"] = True
    elif tool == "system_screenshot":
        facts["screenshots"] = facts.get("screenshots", 0) + 1
    elif tool == "camera_open":
        facts["front"] = "Photo Booth"
    elif tool in ("file_open", "file_reveal"):
        name = str(args.get("path", "")).rstrip("/").split("/")[-1]
        add(facts, "opened" if tool == "file_open" else "revealed", name)
        if tool == "file_reveal" and "_sel" in facts:
            facts["_sel"] = name  # the file manager selects what it reveals
    elif op == "url":
        add(facts, "urls", str(e.get("url")))
    elif op == "tab_close":
        for t in e.get("titles") or []:
            add(facts, "closed_tabs", t)
    elif op == "tab_switch":
        facts["tab"] = e.get("title")
    elif op == "tab_new":
        facts["new_tabs"] = facts.get("new_tabs", 0) + 1
    elif tool == "browser_reload":
        facts["reloads"] = facts.get("reloads", 0) + 1
    elif tool == "menubar_click":
        facts["_menubar"] = args.get("item")


# ---------------------------------------------------------------- judging the state after a turn

def fits(have, want):
    if isinstance(want, dict):
        if "any" in want:
            return any(fits(have, w) for w in want["any"])
        if "re" in want:
            values = have if isinstance(have, list) else [have]
            return any(v is not None and re.search(want["re"], str(v), re.I) for v in values)
        if "has" in want:
            return any(fits(v, want["has"]) for v in have or [])
        if "set" in want:
            have = list(have or [])
            if len(have) != len(want["set"]):
                return False
            for w in want["set"]:
                i = next((i for i, v in enumerate(have) if fits(v, w)), None)
                if i is None:
                    return False
                have.pop(i)
            return True
        if "near" in want:
            return isinstance(have, (int, float)) and abs(have - want["near"]) <= want.get("tol", 0)
        if "not" in want:
            return not fits(have, want["not"])
    if isinstance(want, str) and isinstance(have, str):
        return norm(have) == norm(want)
    return have == want


def changed(before, after):
    return {k for k in set(before) | set(after)
            if not k.startswith("_") and (before.get(k) or None) != (after.get(k) or None)}

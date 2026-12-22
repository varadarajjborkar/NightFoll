#!/usr/bin/env python3
"""A fake macOS executor for demo_variants: MCP over stdio, in the agent's `executor.path`.

It never touches the machine. The runner writes {"turn", "say", "world"} to $NF_CTL before each
utterance; the screen is rebuilt when the turn changes, so every turn starts from the declared
world (including windows the user switched "by hand"). Every state-changing call is appended to
$NF_LOG with what it really hit, which is what the runner judges. `screen_capture` renders the
screen as a PNG, so the vision grounder runs as it does on the real Mac.
"""
import base64, copy, io, json, os, re, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import world as W  # noqa: E402
import wide  # noqa: E402  (registers the "ui" screen)

SPEC = json.loads((HERE.parent.parent / "spec" / "tools.json").read_text())["tools"]
TOOLS = {t["name"]: t for t in SPEC if "macos" in t["platforms"]}
READ_ONLY = re.compile(r"(_get_|_list$|^app_list|^ui_tree$|^screen_capture$|^attention_read$|^device_info$|^file_search$)")
DOMAIN = {v[1]: k for k, v in W.SITES.items()}
COLORS = {"gray": (150, 150, 155), "blue": (50, 110, 220), "green": (40, 160, 80), "purple": (130, 70, 190),
          "red": (210, 50, 50), "yellow": (240, 200, 30), "orange": (240, 140, 30), "teal": (30, 150, 150),
          "brown": (140, 95, 60), "navy": (35, 55, 120), "olive": (120, 130, 40), "pink": (230, 100, 170),
          "black": (30, 30, 30), "white": (245, 245, 245)}


class Box:
    turn = None
    front = None
    behind = []
    refs = {}
    read = {}     # ref: key as of the last read of the screen (a real ref keeps to its element)
    focus = None
    facts = None  # the state of a wide-practice turn (wide.py); None on the older screens
    screen = None


HARD = os.environ.get("NF_HARD") == "1"


def ctl():
    return json.loads(Path(os.environ["NF_CTL"]).read_text())


def sync():
    c = ctl()
    if c["turn"] != Box.turn:
        Box.turn, Box.focus = c["turn"], None
        Box.front = copy.deepcopy(c["world"]["front"])
        Box.behind = copy.deepcopy(c["world"].get("behind") or [{"name": "terminal"}])
        Box.facts = copy.deepcopy(c["world"].get("facts"))
        if Box.facts is not None:
            wide.FACTS = Box.facts
            Box.facts.setdefault("front", W.build(Box.front).app)
    return c


def screens():
    say = sync().get("say", "")
    wide.FOCUS = Box.focus
    front = W.build(Box.front, say)
    behind = [W.build(b, say, front=False) for b in Box.behind]
    if HARD:
        W.harden(front, say)
    _, Box.refs = front.tree()
    Box.screen = front
    return front, behind


def log(tool, args, ok, **effect):
    if Box.facts is not None:
        if ok:
            wide.apply(Box, Box.screen, tool, args, effect)
        effect["facts"] = Box.facts
    with open(os.environ["NF_LOG"], "a") as f:
        f.write(json.dumps({"turn": Box.turn, "tool": tool, "args": args, "ok": ok, **effect}) + "\n")


def done(summary, **data):
    return {"ok": True, "summary": summary, **data}


def fail(code, message):
    return {"ok": False, "summary": message, "error": {"code": code, "message": message}}


def inside(e, x, y):
    ex, ey, ew, eh = e.frame
    return ex <= x < ex + ew and ey <= y < ey + eh


def at_point(front, behind, x, y):
    """(element, window) under a point: the smallest element of the front window, else a window behind."""
    over = front.find("overlay")
    if over is not None and inside(over, x, y):
        return over, "behind"
    hits = [e for e in front.els if inside(e, x, y)]
    if hits:
        return min(hits, key=lambda e: (e.frame[2] * e.frame[3], -e.depth)), "front"
    for b in behind:
        hits = [e for e in b.els if inside(e, x, y)]
        if hits:
            return min(hits, key=lambda e: e.frame[2] * e.frame[3]), "behind"
    return None, "none"


def resolve(front, behind, a, ref="ref", x="x", y="y"):
    r = a.get(ref)
    if r:
        if Box.facts is not None and r in Box.read:
            e = front.find(Box.read[r])
            if e is not None and e.key:
                return e, "front", None
            return None, "none", fail("not_found", f"element '{r}' is gone; call ui_tree again")
        if r in Box.refs:
            return Box.refs[r], "front", None
        for b in behind:
            refs = b.tree(500)[1]
            if r in refs:
                return refs[r], "behind", None
        return None, "none", fail("not_found", f"unknown element ref '{r}'; call ui_tree again")
    if a.get(x) is not None and a.get(y) is not None:
        e, w = at_point(front, behind, float(a[x]), float(a[y]))
        return e, w, None
    return None, "none", None


def apps():
    front, behind = screens()
    return [front.app] + [b.app for b in behind]


def same(a, b):
    a, b = a.lower().replace("google ", ""), b.lower().replace("google ", "")
    return a == b or (a and a in b) or (b and b in a)


def bring(app):
    front, behind = screens()
    if same(app, front.app):
        return front.app
    for i, b in enumerate(behind):
        if same(app, b.app):
            spec = Box.behind.pop(i)
            Box.behind.insert(0, Box.front)
            Box.front = spec
            if Box.facts is not None:
                Box.facts["front"] = b.app
            return b.app
    name = {"chrome": "Google Chrome"}.get(app.lower(), app)
    if Box.facts is not None:
        Box.facts["front"] = name
    Box.behind.insert(0, Box.front)
    if name in ("Google Chrome", "Safari", "Comet"):
        Box.front = {"name": "start", "p": {"app": name, "tabs": ["New Tab"]}}
    else:
        Box.front = {"name": "app", "p": {"app": name}}
    return name


def web_tabs(front):
    p = Box.front.setdefault("p", {})
    p["tabs"], p["cur"] = list(front.tabs), front.cur
    return p


def open_url(a):
    front, behind = screens()
    url = str(a.get("url", ""))
    browser = a.get("browser")
    if browser:
        bring(browser)
    elif not front.tabs:
        for b in behind:
            if b.tabs:
                bring(b.app)
                break
        else:
            bring("Google Chrome")
    front, _ = screens()
    domain = re.sub(r"^https?://(www\.)?", "", url).split("/")[0]
    site = DOMAIN.get(domain)
    m = re.search(r"[?&](?:search_query|q|query|k)=([^&]*)", url)
    query = m.group(1).replace("+", " ").replace("%20", " ") if m else ""
    tabs = list(front.tabs) + [W.SITES[site][0] if site else (query or domain)]
    p = {"app": front.app, "tabs": tabs, "cur": len(tabs) - 1, "url": url, "site": site or "quarry"}
    if query:
        p.update(query=query, results=True)
    Box.front = {"name": "web", "p": p}
    log("browser_open_url", a, True, op="url", url=url, browser=front.app, newtab=True)
    return done(f"Opened {domain} in {front.app}.")


def tab_close(tool, a):
    front, _ = screens()
    if not front.tabs:
        log(tool, a, False, op="tab_close", titles=[])
        return fail("not_found", "no tabs")
    idx, match = a.get("index"), a.get("match")
    if match:
        which = [i for i, t in enumerate(front.tabs) if match.lower() in t.lower()]
    elif isinstance(idx, int) and idx:
        i = idx - 1 if idx > 0 else len(front.tabs) + idx
        which = [i] if 0 <= i < len(front.tabs) else []
    else:
        which = [front.cur]
    if not which:
        log(tool, a, False, op="tab_close", titles=[])
        return fail("not_found", "no such tab")
    titles = [front.tabs[i] for i in which]
    keys = [f"tab:{i}" for i in which]
    p = web_tabs(front)
    p["tabs"] = [t for i, t in enumerate(front.tabs) if i not in which]
    p["cur"] = max(0, min(front.cur, len(p["tabs"]) - 1))
    log(tool, a, True, op="tab_close", titles=titles, keys=keys, app=front.app)
    return done(f"Closed {len(titles)} tab(s): {', '.join(titles)}.")


def pointer(tool, a):
    front, behind = screens()
    if tool == "ui_key":
        chord = str(a.get("chord", "")).lower()
        focus = {"cmd+l": "addressbar", "cmd+f": "findbox", "/": "searchbox"}.get(chord)
        if focus:
            Box.focus = focus
            if focus == "findbox":
                Box.front.setdefault("p", {})["findbar"] = True
        if chord == "cmd+w" and (front.tabs or Box.facts is None):
            return tab_close(tool, {})
        log(tool, a, True, op="key", chord=chord, app=front.app, focus=Box.focus)
        return done(f"Pressed {a.get('chord')}.")
    if tool == "ui_type":
        e, win, err = resolve(front, behind, a)
        if err:
            log(tool, a, False, op="type", text=a.get("text", ""), field=None, window="none")
            return err
        if e is not None:
            Box.focus = e.key
        log(tool, a, True, op="type", text=a.get("text", ""), field=Box.focus, window=win if e else "front", app=front.app)
        return done(f"Typed {len(a.get('text', ''))} characters.")
    if tool == "ui_drag":
        e, win, err = resolve(front, behind, a, "from_ref", "from_x", "from_y")
        t, _, err2 = resolve(front, behind, a, "to_ref", "to_x", "to_y")
        log(tool, a, not (err or err2), op="drag", key=e.key if e else None, to=t.key if t else None, app=front.app)
        return err or err2 or done("Dragged.")
    e, win, err = resolve(front, behind, a)
    if tool == "ui_scroll":
        dy, dx = a.get("dy") or 0, a.get("dx") or 0
        if e is None:
            e, win = at_point(front, behind, 720, 421)
        x, y, w, h = e.frame if e else (720, 421, 1, 1)
        cx, cy = (float(a["x"]), float(a["y"])) if a.get("x") is not None else (x + w / 2, y + h / 2)
        screen = behind[0] if win == "behind" and behind else front
        panes = [p for p in screen.els if p.key.startswith("pane:") and inside(p, cx, cy)]
        pane = min(panes, key=lambda p: p.frame[2] * p.frame[3]).key if panes else None
        direction = "up" if dy < 0 else "down" if dy > 0 else "left" if dx < 0 else "right"
        log(tool, a, err is None, op="scroll", dir=direction, pane=pane, window=win, app=front.app)
        return err or done(f"Scrolled by {dx},{dy} in {front.app}.")
    op = "move" if tool == "ui_move" else "click"
    if err or (tool == "ui_click" and e is None and a.get("x") is None):
        log(tool, a, False, op=op, key=None, window="none")
        return err or fail("failed", "ui_click needs a ref or both x and y")
    key = e.key if e else ""
    log(tool, a, True, op=op, key=key, window=win, app=front.app, label=e.label if e else "",
        role=e.role if e else "", count=a.get("count", 1), button=a.get("button", "left"))
    if op == "click" and e is not None and win == "front":
        Box.focus = key
        if key.startswith("tab:"):
            web_tabs(front)["cur"] = int(key[4:])
        elif key == "newtab":
            p = web_tabs(front)
            p["tabs"].append("New Tab")
            p["cur"] = len(p["tabs"]) - 1
    return done(f"{'Clicked' if op == 'click' else 'Moved'}.")


def render(front, behind):
    from PIL import Image, ImageDraw, ImageFont
    img = Image.new("RGB", (W.W, W.H), (44, 62, 80))
    dark = HARD and sum(map(ord, front.app + front.title)) % 2 == 1
    paper, bar, text_ink = ((30, 30, 32), (48, 48, 52), (232, 232, 232)) if dark else ((250, 250, 250), (232, 232, 232), (20, 20, 20))
    d = ImageDraw.Draw(img)
    try:
        font = ImageFont.truetype("/System/Library/Fonts/Helvetica.ttc", 12 if HARD else 15)
    except OSError:
        font = ImageFont.load_default()
    for e in front.els:
        x, y, w, h = e.frame
        if e.role == "Window":
            d.rectangle([x, y, x + w, y + h], fill=paper, outline=(90, 90, 90))
            break
    d.rectangle([0, 0, W.W, 24], fill=bar)
    for e in front.els:
        x, y, w, h = e.frame
        if (e.role == "Window" and e.key != "popover") or e.key.startswith("overlay"):
            continue
        text = e.draw or e.label
        fill = COLORS.get(e.color)
        if e.role in ("ScrollArea", "WebArea", "Toolbar", "Group", "SplitGroup", "Outline", "Table", "List", "Pane", "Tree"):
            d.rectangle([x, y, x + w, y + h], outline=(205, 205, 205))
            continue
        if e.key == "popover":
            d.rounded_rectangle([x, y, x + w, y + h], 10, fill=bar, outline=(120, 120, 120))
            continue
        ink = text_ink
        if e.icon == "avatar":
            r = min(w, h) * 0.32
            cx, cy = (x + w / 2, y + h * 0.4) if w < 200 else (x + 34, y + h / 2)
            d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=fill or COLORS["gray"])
            d.ellipse([cx - r * .35, cy - r * .5, cx + r * .35, cy + r * .1], fill=(255, 255, 255))
            d.text((x + 20, y + h - 26) if w < 200 else (x + 70, cy - 8), text, fill=ink, font=font)
            continue
        if e.role in ("Sheet", "Dialog", "Menu"):
            d.rounded_rectangle([x, y, x + w, y + h], 10, fill=bar, outline=(120, 120, 120))
            continue
        if e.role in ("Button", "TextField", "TextArea", "Link", "Checkbox", "RadioButton", "Image", "Switch",
                      "PopUpButton", "ComboBox", "Slider", "MenuItem", "Edit", "Tab"):
            d.rounded_rectangle([x, y, x + w, y + h], 6, fill=fill, outline=(150, 150, 150))
        if fill and sum(fill) < 450:
            ink = (255, 255, 255)
        if e.icon:
            draw_icon(d, e.icon, x, y, w, h, ink)
            if e.draw and e.icon in ("sliders",):
                d.text((x + 4, y + 3), e.draw, fill=text_ink, font=font)
            continue
        if text:
            d.text((x + 6, y + max(0, (h - 18) / 2)), text[: max(3, int(w / 7.5))], fill=ink, font=font)
    over = front.find("overlay")
    if over is not None:
        x, y, w, h = over.frame
        d.rectangle([x, y, x + w, y + h], fill=(18, 18, 20), outline=(120, 120, 120), width=2)
        for e in front.els:
            if e.key == "overlay:line":
                d.text((e.frame[0], e.frame[1]), e.draw or e.label, fill=(140, 230, 140), font=font)
    buf = io.BytesIO()
    img.save(buf, "PNG")
    return base64.b64encode(buf.getvalue()).decode()


def draw_icon(d, icon, x, y, w, h, ink):
    import math
    cx, cy, r = x + w / 2, y + h / 2, max(7, min(w, h) * 0.32)
    if icon == "cross":
        d.line([cx - r, cy - r, cx + r, cy + r], fill=ink, width=2)
        d.line([cx - r, cy + r, cx + r, cy - r], fill=ink, width=2)
    elif icon == "plus":
        d.line([cx - r, cy, cx + r, cy], fill=ink, width=3)
        d.line([cx, cy - r, cx, cy + r], fill=ink, width=3)
    elif icon == "search":
        d.ellipse([cx - r, cy - r, cx + r * .5, cy + r * .5], outline=ink, width=2)
        d.line([cx + r * .4, cy + r * .4, cx + r, cy + r], fill=ink, width=2)
    elif icon == "star":
        pts = [(cx + (r if i % 2 == 0 else r * .45) * math.sin(i * math.pi / 5),
                cy - (r if i % 2 == 0 else r * .45) * math.cos(i * math.pi / 5)) for i in range(10)]
        d.polygon(pts, fill=ink)
    elif icon == "heart":
        d.ellipse([cx - r, cy - r * .8, cx, cy + r * .2], fill=ink)
        d.ellipse([cx, cy - r * .8, cx + r, cy + r * .2], fill=ink)
        d.polygon([(cx - r, cy - r * .2), (cx + r, cy - r * .2), (cx, cy + r)], fill=ink)
    elif icon == "trash":
        d.rectangle([cx - r * .6, cy - r * .5, cx + r * .6, cy + r], outline=ink, width=2)
        d.line([cx - r, cy - r * .6, cx + r, cy - r * .6], fill=ink, width=2)
    elif icon == "pin":
        d.ellipse([cx - r * .6, cy - r, cx + r * .6, cy + r * .2], fill=ink)
        d.line([cx, cy + r * .2, cx, cy + r], fill=ink, width=3)
    elif icon == "play":
        d.polygon([(cx - r * .6, cy - r), (cx - r * .6, cy + r), (cx + r, cy)], fill=ink)
    elif icon == "gear":
        d.ellipse([cx - r * .7, cy - r * .7, cx + r * .7, cy + r * .7], outline=ink, width=3)
        for i in range(8):
            a = i * math.pi / 4
            d.line([cx + r * .7 * math.cos(a), cy + r * .7 * math.sin(a), cx + r * math.cos(a), cy + r * math.sin(a)], fill=ink, width=3)
    elif icon == "bell":
        d.pieslice([cx - r * .7, cy - r, cx + r * .7, cy + r * .6], 180, 360, fill=ink)
        d.rectangle([cx - r * .7, cy - r * .2, cx + r * .7, cy + r * .5], fill=ink)
        d.ellipse([cx - r * .2, cy + r * .5, cx + r * .2, cy + r * .9], fill=ink)
    elif icon == "apple":
        d.ellipse([cx - r, cy - r * .5, cx + r, cy + r], fill=ink)
        d.ellipse([cx - r * .1, cy - r * 1.2, cx + r * .5, cy - r * .5], fill=ink)
    elif icon == "wifi":
        for k in (1.0, .65, .3):
            d.arc([cx - r * k, cy - r * k + 4, cx + r * k, cy + r * k + 4], 225, 315, fill=ink, width=2)
    elif icon == "sliders":
        return
    else:
        d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=ink, width=3)


def read_wide(front, tool, a):
    """Read-only answers that come from the state of a wide-practice screen."""
    f, menus = Box.facts, getattr(front, "p", {}).get("menus")
    if tool == "menu_list" and menus is not None:
        node, _ = wide.menu_path(menus, a.get("path") or [])
        if isinstance(node, dict):
            return done(f"{len(node)} items", items=list(node))
        return fail("not_found", "no such menu")
    if tool == "audio_get_volume":
        return done(f"Volume is {f.get('volume', 50)}%.", volume=f.get("volume", 50), muted=f.get("muted", False))
    if tool == "display_get_brightness":
        return done(f"Brightness is {f.get('brightness', 50)}%.", brightness=f.get("brightness", 50))
    if tool == "display_get_dark_mode":
        return done("ok", dark_mode=f.get("dark", False))
    if tool == "system_get_toggle":
        names = [a["feature"]] if a.get("feature") else ["wifi", "bluetooth", "do_not_disturb", "airplane_mode"]
        return done(", ".join(f"{n} is {'on' if f.get(n) else 'off'}" for n in names),
                    **{"enabled": bool(f.get(names[0]))})
    if tool == "dock_list":
        pinned = f.get("dock") or []
        return done(f"{len(pinned)} apps pinned to the Dock.", apps=pinned,
                    items=[{"name": n, "section": "apps", "position": i + 1} for i, n in enumerate(pinned)])
    if tool == "file_search":
        q = wide.norm(a.get("query", "")).split()
        hits = [p for p in f.get("_disk") or [] if q and all(w in wide.norm(p) for w in q)]
        return done(f"{len(hits)} files", files=hits, results=[{"path": p, "name": p.split("/")[-1]} for p in hits])
    return None


def run(tool, a):
    front, behind = screens()
    if tool in ("ui_tree", "attention_read"):
        Box.read = {r: e.key for r, e in Box.refs.items()}
    if tool == "ui_tree":
        text, _ = front.tree()
        n = len(text.splitlines())
        return done(f"{n} elements in {front.app}.", app=front.app, nodes=n, truncated=False, tree=text)
    if tool == "screen_capture":
        return done(f"Captured the screen ({W.W}x{W.H} px).", image_width=W.W, image_height=W.H,
                    origin_x=0.0, origin_y=0.0, screen_per_pixel=1.0)
    if tool == "attention_read":
        windows, trees = [], []
        for i, s in enumerate([front] + behind):
            windows.append({"id": i + 1, "pid": i + 1, "app": s.app, "title": s.title, "x": 0, "y": 25, "w": W.W,
                            "h": W.H - 25, "visible": 1.0 if i == 0 else 0.15, "focused": i == 0, "minimized": False,
                            **({"url": s.url} if s.url else {})})
            trees.append({"window": i + 1, "tree": s.tree(1 if i == 0 else 500)[0]})
        return done("windows read", front={"app": front.app, "pid": 1}, windows=windows, trees=trees)
    if tool == "window_list":
        only = a.get("app")
        ws = [{"app": s.app, "title": s.title, "display": 0, "minimized": False, "focused": i == 0}
              for i, s in enumerate([front] + behind) if not only or same(only, s.app)]
        return done(f"{len(ws)} windows", windows=ws)
    if tool == "app_list_running":
        names = list(dict.fromkeys(apps() + ["Finder"]))
        # as the Mac reader answers: every app with its state, and which one is in front
        return done(f"{len(names)} apps running; {front.app} is in front.", frontmost=front.app,
                    apps=[{"name": n, "frontmost": n == front.app, "hidden": False} for n in names])
    if tool == "browser_tab_list":
        src = front if front.tabs else next((b for b in behind if b.tabs), front)
        tabs = [{"index": i + 1, "title": t, "url": "", "active": i == src.cur} for i, t in enumerate(src.tabs)]
        return done(f"{len(tabs)} tabs", tabs=tabs)
    if tool.startswith("ui_"):
        return pointer(tool, a)
    if Box.facts is not None:
        answer = read_wide(front, tool, a)
        if answer:
            return answer
    if tool == "browser_open_url":
        return open_url(a)
    if tool == "browser_tab_close":
        if a.get("browser"):
            bring(a["browser"])
        return tab_close(tool, a)
    if tool == "browser_tab_new":
        if a.get("url"):
            return open_url(a)
        p = web_tabs(front)
        p["tabs"].append("New Tab")
        p["cur"] = len(p["tabs"]) - 1
        log(tool, a, True, op="tab_new", app=front.app)
        return done("Opened new tab")
    if tool == "browser_tab_switch":
        n, idx = len(front.tabs), a.get("index")
        rel, match = a.get("relative"), a.get("match")
        if n and rel:
            i = (front.cur + (1 if rel == "next" else -1)) % n
        elif n and isinstance(idx, int):
            i = idx - 1 if idx > 0 else n + idx
        else:
            i = next((k for k, t in enumerate(front.tabs) if match and match.lower() in t.lower()), -1)
        if not 0 <= i < n:
            log(tool, a, False, op="tab_switch", title=None)
            return fail("not_found", "no matching tab")
        web_tabs(front)["cur"] = i
        log(tool, a, True, op="tab_switch", title=front.tabs[i], app=front.app)
        return done(f"Switched to tab {i + 1}")
    if tool in ("app_open", "app_focus", "window_focus"):
        name = bring(a.get("app") or front.app)
        log(tool, a, True, op="focus", app=name)
        return done(f"Opened {name}.")
    if tool in ("app_quit", "window_close", "window_minimize", "app_hide"):
        app = a.get("app") or front.app
        op = {"app_quit": "quit", "window_close": "close", "window_minimize": "minimize", "app_hide": "hide"}[tool]
        if not any(same(app, x) for x in apps()):
            log(tool, a, False, op=op, app=app)
            return fail("not_found", f"{app} is not running")
        hit = next(x for x in apps() if same(app, x))
        if same(app, front.app) and Box.behind:
            Box.front = Box.behind.pop(0)
        else:
            Box.behind = [s for s, b in zip(Box.behind, behind) if not same(app, b.app)]
        log(tool, a, True, op=op, app=hit)
        return done(f"{op.title()}: {hit}.")
    if READ_ONLY.search(tool):
        return done("ok", enabled=True, percent=50, volume=50, muted=False)
    op = {"audio_change_volume": "volume", "audio_set_volume": "volume", "audio_mute": "mute",
          "display_change_brightness": "brightness", "display_set_brightness": "brightness"}.get(tool, tool)
    log(tool, a, True, op=op, app=front.app)
    if op == "volume":
        new = a.get("percent", 31 + a.get("delta", 0))
        return done(f"Volume now {new}%.", volume=new)
    if op == "brightness":
        new = a.get("percent", 50 + a.get("delta", 0))
        return done(f"Brightness now {new}%.", brightness=new)
    return done(f"{tool} done")


def tool_list():
    out = [{"name": t["name"], "description": t["description"], "inputSchema": t["input_schema"],
            "annotations": {"risk": t["risk"], "idempotent": t["idempotent"], "platforms": t["platforms"]}}
           for t in TOOLS.values()]
    out.append({"name": "attention_read", "description": "executor extra: visible windows",
                "inputSchema": {"type": "object", "properties": {}, "additionalProperties": True}})
    return out


def main():
    for line in sys.stdin:
        try:
            m = json.loads(line)
        except ValueError:
            continue
        method, mid = m.get("method"), m.get("id")
        if method is None or mid is None:
            continue
        error = None
        if method == "initialize":
            res = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                   "serverInfo": {"name": "nf-demo-variants", "version": "1"}}
        elif method == "tools/list":
            res = {"tools": tool_list()}
        elif method == "tools/call":
            name = m["params"].get("name")
            args = m["params"].get("arguments") or {}
            if name not in TOOLS and name != "attention_read":
                error = {"code": -32602, "message": f"unknown tool: {name}"}
            else:
                try:
                    v = run(name, args)
                except Exception as ex:  # a harness bug must show up in the results, not hang the agent
                    log(name, args, False, op="harness_error", error=repr(ex))
                    v = fail("failed", f"harness error: {ex!r}")
                res = {"content": [{"type": "text", "text": json.dumps(v)}], "isError": not v["ok"],
                       "structuredContent": v}
                if name == "screen_capture" and v["ok"]:
                    res["content"].append({"type": "image", "data": render(*screens()), "mimeType": "image/png"})
        else:
            res = {}
        reply = {"jsonrpc": "2.0", "id": mid}
        reply.update({"error": error} if error else {"result": res})
        sys.stdout.write(json.dumps(reply) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()

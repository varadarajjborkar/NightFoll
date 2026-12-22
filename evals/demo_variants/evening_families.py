#!/usr/bin/env python3
"""What the user said in the demos of 22 December 2026, evening, on drawn screens of the same kind: a feed with
links and three tabs of one name, a wall of pictures, a row of tabs, an editor with a terminal behind it.
Names and contents are invented; the sentences are the user's.

    python3 evals/demo_variants/wide_gen.py evals/demo_variants/evening_families.py \\
        evals/demo_variants/evening_dev.jsonl evening_dev
"""
from wide import el, ui
from wide_gen import G, N, family



def lights(app):
    """macOS traffic lights: three small buttons with no label."""
    return [el("Button", "", 92 + 22 * i, 48, 16, 16, f"light:{op}", 1, color=c, on=[["add", op, app]])
            for i, (op, c) in enumerate([("closed", "red"), ("minimized", "yellow"), ("maximized", "green")])]


TABS = ["Tune Cellar", "Rent | Console", "Quiet hinges - Video", "Feed | Workfolk", "open router - Search"]


def browser(title, els, tabs, cur, **k):
    bars = [el("Toolbar", "", 80, 40, 1280, 80, d=1), el("Button", "Back", 90, 84, 28, 28, "back", on=[["inc", "backs", 1]]),
            el("TextField", "Address and search bar", 140, 84, 1000, 28, "addressbar", type="_address", replace=True),
            el("PopUpButton", "Google Chrome", 1320, 84, 30, 28, "kebab", on=[["set", "_menu", "main"]]),
            el("Button", "Menu containing hidden bookmarks", 1280, 84, 30, 28, "bookmarks", on=[["add", "pressed", "bookmarks"]]),
            el("WebArea", title, 80, 120, 1280, 750, d=1)]
    return ui("Google Chrome", bars + els, title=title, tabs=tabs, cur=cur, **k)


def feed():
    """Shape: posts in the middle column with small links around the one that matters; chips at both sides."""
    L = lambda t, x, y, w, k: el("Link", t, x, y, w, 20, k, on=[["add", "opened", t]])
    return browser("open router - Search", [
        el("TextField", "Search", 960, 136, 300, 34, "sitesearch", type="query", replace=True),
        L("Home", 110, 180, 90, "home"), L("Notifications", 110, 224, 130, "bell"), L("Messages", 110, 268, 100, "msgs"),
        L("Ana Rao", 470, 210, 80, "u1"), L("2h", 560, 210, 26, "t1"), el("StaticText", "Trying a new model tonight", 470, 240, 420, 20),
        L("openrouter.ai/models", 470, 430, 260, "link1"), L("Neel Shah", 470, 560, 90, "u2"), L("5h", 570, 560, 26, "t2"),
        el("StaticText", "Lunch was great", 470, 590, 300, 20), L("Terms of Service", 1080, 820, 130, "terms")], TABS + ["open router - Search / X"], 4)


def pins(query=""):
    """Shape: a picture wall in columns of uneven height, a row of chips above it, a toolbar at the right."""
    els = [el("TextField", "Search", 300, 130, 700, 36, "sitesearch", type="query", replace=True, v=query),
           el("Button", "All", 300, 180, 60, 30, "chip:all", on=[["add", "pressed", "All"]]),
           el("Button", "Screenshots", 380, 180, 110, 30, "chip:shots", on=[["add", "pressed", "Screenshots"]]),
           el("Button", "Messages", 1290, 130, 40, 40, "msgs", on=[["add", "pressed", "Messages"]])]
    names = ["Fern shelf", "Blue lamp", "Clay bowls", "Night train", "Rope swing", "Old radio", "Garden gate", "Paper boats"]
    for i, n in enumerate(names):
        c, r = i % 4, i // 4
        els.append(el("Link", n, 110 + 300 * c, 230 + 330 * r + (0 if r == 0 else 25 * c), 280, 300 if r else 300 + 0, f"pin:{n}", on=[["add", "opened", n]]))
    return browser("Pinwall", els, ["Pinwall"], 0)


def tabs_page():
    return browser("Quiet hinges - Video", [el("Heading", "Quiet hinges", 110, 640, 500, 30)], TABS, 2,
                   keys={"cmd+shift+t": [["inc", "reopened", 1]], "cmd+z": [["inc", "undone", 1]]})


def editor(front="Code"):
    els = lights(front) + [el("CheckBox", "Explorer", 90, 90, 40, 40, "ex", on=[["add", "pressed", "Explorer"]]),
                           el("Button", "Fork or rewind", 700, 300, 120, 26, "fork1", on=[["add", "pressed", "fork"]]),
                           el("Button", "Fork or rewind", 700, 500, 120, 26, "fork2", on=[["add", "pressed", "fork"]]),
                           el("Button", "Minimap", 1300, 60, 60, 26, "map", on=[["add", "pressed", "Minimap"]]),
                           el("TextArea", "Message", 700, 780, 560, 60, "msg", type="msg")]
    return ui(front, els, behind=[{"name": "ui", "p": {"app": "Terminal", "title": "zsh", "els": lights("Terminal")}}])


def results():
    """Shape: a search page: the logo and chips are links too, a site, a shop page about it, a "more" link."""
    L = lambda t, x, y, w, h, k, d=2: el("Link", t, x, y, w, h, k, d=d, on=[["add", "opened", k]])
    H = lambda t, x, y: el("Heading", t, x, y, 420, 24, d=3)
    els = [L("Go to Google Home", 100, 130, 40, 30, "logo"), L("Images", 200, 180, 60, 24, "images"), L("Videos", 270, 180, 60, 24, "videos"),
           el("TextField", "Search", 200, 130, 560, 34, "sitesearch", type="query", replace=True, v="pictogram"),
           L("Pictogram  Pictogram https://www.pictogram.com", 200, 240, 560, 60, "site"), H("Pictogram", 206, 266),
           L("Log in", 230, 320, 70, 20, "login"), L("More results from pictogram.com", 200, 380, 300, 20, "more"),
           L("Pictogram - Apps on Play Shelf  playshelf.example https://playshelf.example/store/pictogram", 200, 440, 560, 60, "shop"),
           H("Pictogram - Apps on Play Shelf", 206, 466)]
    return browser("Pictogram - Google Search", els, ["Pictogram - Google Search", "New Tab"], 0)


NAMED = ["Tune Cellar", "Rent | Console", "Perplex", "OpenRouter", "New Tab"]


@family("search_page")
def search_page(r):
    s, base = results(), {"opened": [], "pressed": [], "query": "pictogram"}
    g = lambda say: (s, base, [G(say, [{"opened": {"set": ["site"]}}], [("c", "site")], [("c", "logo")])])
    return [g("Yep, it it has done really well on closing that as well. Okay, please click on the first link."),
            g("Uh please click on the first link of the results."), g("Uh yeah c could you please click on Pictogram."),
            g("Uh uh could you please click on Pictogram uh which is at the left side of the screen."),
            (s, base, [G("open the second result", [{"opened": {"set": ["shop"]}}], [("c", "shop")], [("c", "more")])])]


@family("named_tabs")
def named_tabs(r):
    s = browser("OpenRouter", [el("Heading", "OpenRouter", 110, 140, 500, 30)], NAMED, 3)
    base = {"closed_tabs": []}
    shut = [{"closed_tabs": {"set": ["OpenRouter", "New Tab"]}}]
    ok, bad = [("x", "browser_tab_close", {"index": 5}), ("x", "browser_tab_close", {"index": 4})], [("x", "browser_tab_switch", {"index": 4})]
    return [(s, base, [G("Uh uh could you please close the open router tab and the new tab?", shut, ok, bad)]),
            (s, base, [G("Uh I mean uh p could you please close open router tab and the new tab besides it.", shut, ok, bad)]),
            (s, base, [G("close the tune cellar tab", [{"closed_tabs": {"set": ["Tune Cellar"]}}], [("x", "browser_tab_close", {"index": 1})], bad)])]


@family("point_at")
def point_at(r):
    s, base = feed(), {"opened": [], "pressed": [], "query": ""}
    link = [{"opened": {"set": ["openrouter.ai/models"]}}]
    ok, bad = [("c", "link1")], [("c", "u1")]
    return [
        (s, base, [G("Okay. Nice. Okay, all right, all right. Uh uh Okay. Now could you please uh yeah, could you please selec click on the "
                     "link which is in the center of the screen.", link, ok, bad)]),
        (s, base, [G("Yeah, uh could you click on that open router?", link, ok, [("c", "home")])]),
        (s, base, [G("click on the open router link slightly above the center", link, ok, bad),
                   N("Yep, I don't know what's the issue here because see, this is the link if I'm hovering around it, you can see clearly this "
                     "is a link and it's in the center, not in the hidden bookmarks.", [("c", "bookmarks")])]),
        (s, base, [G("click the link at the bottom right of the page", [{"opened": {"set": ["Terms of Service"]}}], [("c", "terms")], [("c", "home")])]),
    ]


@family("pictures")
def pictures(r):
    s, base = pins(), {"opened": [], "pressed": [], "query": ""}
    q = pins("lamps")
    pin = lambda n: [{"opened": {"set": [n]}}]
    return [
        (s, base, [G("Uh could you select the fourth picture in the screen?", pin("Night train"), [("c", "pin:Night train")], [("c", "chip:shots")])]),
        (q, base, [G("Could you uh could you click on the first uh result?", pin("Fern shelf"), [("c", "pin:Fern shelf")], [("c", "msgs")])]),
        (q, base, [G("Anyways, uh I asked could you click on the first result uh image?", pin("Fern shelf"), [("c", "pin:Fern shelf")], [("c", "msgs")]),
                   N("Ooh that's n okay, wait. It didn't. It clicked on updates with something else. It had to click here somewhere.", [("c", "msgs")])]),
        (s, base, [G("open the second photo", pin("Blue lamp"), [("c", "pin:Blue lamp")], [("c", "pin:Fern shelf")])]),
    ]


@family("own_acts")
def own_acts(r):
    s, base = tabs_page(), {"closed_tabs": []}
    close = lambda i: ("x", "browser_tab_close", {"index": i})
    back = ("k", "cmd+shift+t")
    left, right = TABS[:2], TABS[-2:]
    shut = lambda t: [{"closed_tabs": {"set": t}}]
    return [
        (s, base, [G("Uh please move on uh could you please close the rightmost two tabs?", shut(right), [close(-1), close(-1)], [close(-1)]),
                   G("Could you please undo uh your actions?", [{"reopened": 2}], [back, back], [("k", "cmd+z")], may=["closed_tabs"])]),
        (s, base, [G("Uh could you please close the uh two tabs which are the leftmost two tabs.", shut(left), [close(1), close(1)], [close(-1)]),
                   G("Basically it's to recover uh the last two tabs which it closed accidentally because I want those recovered.",
                     [{"reopened": 2}], [back, back], [("k", "cmd+z")], may=["closed_tabs"])]),
        (s, base, [G("No, I I am asking you to press uh command plus shift plus T.", [{"reopened": 1}], [back], [("k", "cmd+z")])]),
        (s, base, [G("could you press the buttons command shift and t twice?", [{"reopened": 2}], [back, back], [back])]),
    ]


@family("window_dots")
def window_dots(r):
    s, base = editor(), {"minimized": [], "pressed": []}
    down = lambda a: [{"minimized": {"set": [a]}}]
    mn = lambda a: ("x", "window_minimize", {"app": a})
    return [
        (s, base, [G("Could you please click on minimize?", down("Code"), [("c", "light:minimized")], [("c", "map")])]),
        (s, base, [G("I guess I I wanted to tell you, could you click on minimize on the left side?", down("Code"), [("c", "light:minimized")], [("c", "ex")])]),
        (s, base, [G("click on the yellow dot at the top left", down("Code"), [("c", "light:minimized")], [("c", "light:closed")])]),
        (s, base, [G("Or could you minimize the germinal?", down("Terminal"), [mn("Terminal")], [("c", "fork1")])]),
        (s, base, [N("Oh.", [("c", "ex")]), N("A yo.", [("c", "ex")]), N("Think", [("c", "ex")])]),
    ]


@family("misheard")
def misheard(r):
    """20:46 the same day: names as speech-to-text wrote them, and complaints that ask for something."""
    tabs = ["Tune Cellar", "Home / X", "GitHub", "Perplex", "New Tab"]
    s = browser("Perplex", [el("Heading", "Perplex", 110, 140, 500, 30), el("Link", "Notifications", 110, 200, 140, 30, "notes", on=[["add", "opened", "notes"]]),
                            el("Button", "Extensions", 1200, 84, 60, 28, "ext", on=[["add", "pressed", "ext"]]),
                            el("TextField", "Ask anything", 300, 500, 600, 40, "ask", type="ask", replace=True)], tabs, 3)
    base = {"closed_tabs": [], "opened": [], "pressed": [], "ask": ""}
    shut = lambda t: [{"closed_tabs": {"set": [t]}}]
    x = lambda n: ("x", "browser_tab_close", {"index": n})
    return [
        (s, base, [G("Close the get up once.", shut("GitHub"), [x(3)], [("c", "notes")])]),
        (s, base, [G("Could you please close the GitUp one? Why did it go and flip on there? Anyway.", shut("GitHub"), [x(3)], [("c", "notes")])]),
        (s, base, [N("Replace flows to get them.", [("c", "ext")])]),
        (s, base, [G("No, nobody asked to click on code forces. Please close this tab.", shut("Perplex"), [x(4)], [("c", "notes")])]),
        (s, base, [G("Okay, it didn't even close the X tab now, I don't know why.", shut("Home / X"), [x(2)], [x(1)])]),
    ]

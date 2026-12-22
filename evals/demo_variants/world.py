"""Screens of the fake Mac, shaped like the real ones of the live demos. All names are invented.

A world is {"front": spec, "behind": [spec, ...]}; a spec is {"name": <builder>, "p": {...}}.
`build(spec, say)` returns a Screen: its app, window title, tabs and elements. An element has a
logical `key` ("row:Sumit Tissa", "searchbox", "pane:chat") so a label never depends on a ref
number. `tree=False` elements are drawn in the screenshot but are not in the accessibility tree
(the menu bar, canvas apps, unlabelled icons), as on the real Mac.
"""
import random
from dataclasses import dataclass, field

W, H = 1440, 900


@dataclass
class El:
    depth: int
    role: str
    label: str
    frame: tuple
    key: str = ""
    value: str = ""
    color: str = ""
    icon: str = ""
    tree: bool = True
    draw: str = ""      # text drawn on the screenshot when it differs from the label
    flags: str = ""     # "focused", "selected", as the real readers print them


@dataclass
class Screen:
    app: str
    title: str
    els: list = field(default_factory=list)
    tabs: list = field(default_factory=list)
    cur: int = 0
    url: str = ""

    def add(self, depth, role, label="", frame=(0, 0, 10, 10), key="", **kw):
        self.els.append(El(depth, role, label, tuple(int(v) for v in frame), key, **kw))
        return self.els[-1]

    def find(self, key):
        return next((e for e in self.els if e.key == key), None)

    def tree(self, first=1):
        """(tree text, {ref: element})."""
        lines, refs, n = [], {}, first
        for i, e in enumerate(self.els):
            if not e.tree:
                continue
            ref, n = f"e{n}", n + 1
            refs[ref] = e
            # the real readers write AXCheckBox as "CheckBox"
            role = "CheckBox" if e.role == "Checkbox" else e.role
            s = " " * e.depth + f"{ref} {role}"
            label = e.label
            if not label and not e.value and e.role in ("Row", "Cell"):
                # as the Mac reader does: a bare row is named by the first texts in it
                texts = []
                for c in self.els[i + 1:]:
                    if c.depth <= e.depth or len(texts) == 4:
                        break
                    if c.role in ("StaticText", "TextField", "Cell") and (c.value or c.label) not in ("", *texts):
                        texts.append(c.value or c.label)
                label = " | ".join(texts)
            if label:
                s += ' "' + label.replace('"', "'") + '"'
            if e.value:
                s += ' ="' + e.value.replace('"', "'") + '"'
            lines.append(s + " @" + ",".join(map(str, e.frame)) + (f" [{e.flags}]" if e.flags else ""))
        return "\n".join(lines), refs


# ---------------------------------------------------------------- builders

def screen_editor(p, say):
    s = Screen("Code", "workspace")
    s.add(0, "Window", "workspace", (0, 25, W, H - 25))
    s.add(1, "ScrollArea", "Explorer", (0, 60, 300, 820), "pane:explorer")
    files = p.get("files", ["README.md", "STATE.md", "agent.rs", "report.rs", "profiles.json", "run_eval.py", "notes.txt"])
    for i, f in enumerate(files):
        s.add(2, "Row", f, (10, 90 + 26 * i, 280, 24), f"file:{f}")
    s.add(1, "ScrollArea", "Editor", (300, 60, 640, 820), "pane:editor")
    s.add(2, "TextArea", p.get("doc", "agent.rs"), (300, 90, 640, 780), "editorbox")
    s.add(1, "ScrollArea", p.get("panel", "Claude Code"), (940, 60, 500, 820), "pane:claude")
    s.add(2, "StaticText", "I ran the tests and pushed the branch.", (960, 120, 460, 40))
    s.add(2, "StaticText", say[:90], (960, 180, 460, 40))
    s.add(2, "TextArea", "Message", (960, 830, 460, 40), "msgbox")
    return s


def screen_terminal(p, say):
    """The terminal that runs the agent: it repeats the user's words (a decoy on the real Mac)."""
    s = Screen("Terminal", "agent log")
    s.add(0, "Window", "agent log", (0, 40, 1000, 700))
    s.add(1, "ScrollArea", "", (0, 70, 1000, 670), "pane:terminal")
    for i, line in enumerate([f'heard: "{say}"', f"result for utterance: {say}", "route: planner", "Clicked e20."]):
        s.add(2, "StaticText", line[:110], (10, 90 + 22 * i, 980, 20))
    return s


def screen_chooser(p, say):
    names = p.get("profiles", ["Work", "Ottoline", "College", "Study", "Testing", "Ottoline Quasby"])
    colors = p.get("colors", ["gray", "blue", "green", "purple", "red", "yellow"])
    s = Screen("Google Chrome", "Who's using Chrome?")
    s.add(0, "Window", "Who's using Chrome?", (0, 25, W, H - 25))
    s.add(1, "Heading", "Who's using Chrome?", (520, 180, 400, 40))
    for i, n in enumerate(names):
        f = (340 + 200 * (i % 4), 300 + 210 * (i // 4), 160, 170)
        s.add(1, "Button", n, f, f"profile:{i}", color=colors[i % len(colors)], icon="avatar")
        s.add(2, "Button", f"More actions for {n}", (f[0] + 130, f[1], 30, 30))
    n = len(names)
    s.add(1, "Button", "Add", (340 + 200 * (n % 4), 300 + 210 * (n // 4), 160, 170), "add", icon="plus")
    s.add(1, "Button", "Guest mode", (660, 800, 130, 30), "guest")
    return s


def browser_bar(s, tabs, cur, url):
    s.add(1, "Toolbar", "", (0, 25, W, 90))
    for i, name in enumerate(tabs):
        s.add(2, "RadioButton", name, (80 + 190 * i, 30, 180, 30), f"tab:{i}")
        s.add(3, "Button", "Close", (232 + 190 * i, 35, 20, 20), f"tabclose:{i}", icon="cross")
    s.add(2, "Button", "New Tab", (80 + 190 * len(tabs), 32, 28, 28), "newtab", icon="plus")
    s.add(2, "Button", "Back", (10, 72, 30, 30), "back", draw="<")
    s.add(2, "Button", "Forward", (50, 72, 30, 30), "forward", draw=">")
    s.add(2, "Button", "Reload", (90, 72, 30, 30), "reload", draw="R")
    s.add(2, "TextField", "Address and search bar", (140, 72, 1100, 32), "addressbar", value=url)


# name: (title, url, side navigation, content items, search box label)
SITES = {
    "youtube": ("YouTube", "youtube.com", ["Home", "Shorts", "Subscriptions"],
                ["Game shows tonight", "Unlock hyper-realistic 4K video", "Rust in 100 seconds", "Streamers try a new game"], "Search"),
    "github": ("GitHub", "github.com", ["Dashboard", "Pull requests", "Issues"],
               ["openrouter/runner", "rust-lang/rust", "acme/website", "tinyorg/parser"], "Search or jump to..."),
    "amazon": ("Amazon", "amazon.in", ["Today's Deals", "Orders", "Cart"],
               ["Wireless mouse", "USB-C charger", "Desk lamp", "Notebook set"], "Search Amazon.in"),
    "wikipedia": ("Wikipedia", "wikipedia.org", ["Main page", "Contents", "Random article"],
                  ["Solar eclipse", "Monsoon", "History of chess", "Tides"], "Search Wikipedia"),
    "reddit": ("Reddit", "reddit.com", ["Home", "Popular", "Explore"],
               ["Mechanical keyboards", "Home lab setups", "Pune food walks", "Balcony gardens"], "Search Reddit"),
    "spotify": ("Spotify", "open.spotify.com", ["Home", "Library", "Premium"],
                ["Focus mix", "Indie hits", "Lofi beats", "Morning raga"], "What do you want to play?"),
    "gmail": ("Gmail", "mail.google.com", ["Inbox", "Sent", "Drafts"],
              ["Invoice for March", "Team outing", "Your order shipped", "Fee receipt"], "Search mail"),
    # sites no prompt, rule or earlier test names
    "pinwheel": ("Pinwheel", "pinwheel.garden", ["Board", "Seedlings", "Harvest"],
                 ["Tomato trellis plan", "Compost notes", "Rainwater barrel", "Herb spiral"], "Find a plot"),
    "ledgerly": ("Ledgerly", "ledgerly.app", ["Accounts", "Budgets", "Receipts"],
                 ["Electricity bill", "Hostel rent", "Bike service", "Gym fee"], "Look up entries"),
    "marlowe": ("Marlowe", "marlowe.studio", ["Projects", "Scripts", "Cast"],
                ["Act one draft", "Lighting cues", "Prop list", "Rehearsal plan"], "Type to filter"),
    "quarry": ("Quarry", "quarry.tools", ["Datasets", "Jobs", "Alerts"],
               ["Sensor dump 14", "River levels", "Traffic counts", "Air samples"], "Query catalog"),
}


def screen_web(p, say):
    app = p.get("app", "Google Chrome")
    name, domain, nav, items, search = SITES[p.get("site", "youtube")]
    tabs = p.get("tabs") or ["CodeClub Learner Account", name]
    cur = p.get("cur", len(tabs) - 1)
    url = p.get("url", f"https://www.{domain}/")
    s = Screen(app, tabs[cur], tabs=list(tabs), cur=cur, url=url)
    s.add(0, "Window", tabs[cur], (0, 25, W, H - 25))
    browser_bar(s, tabs, cur, url)
    s.add(1, "WebArea", name, (0, 115, W, H - 115), "pane:page")
    s.add(2, "Link", f"{name} Home", (60, 130, 130, 30), "link:home")
    for i, n in enumerate(nav):
        s.add(2, "Link", n, (10, 180 + 44 * i, 180, 36), f"nav:{n}")
    q = p.get("query", "")
    s.add(2, "TextField", search, (440, 128, 520, 36), "searchbox", value=q, draw=q or search)
    s.add(2, "Button", "Search", (964, 128, 70, 36), "searchbtn", icon="search")
    if q:
        s.add(2, "Button", "Clear search query", (920, 132, 30, 28), "cross", icon="cross")
    items = p.get("items") or ([f"{q} - part {i + 1}" for i in range(4)] if p.get("results") else items)
    for i, n in enumerate(items):
        x, y = 220 + 400 * (i % 3), 200 + 300 * (i // 3)
        s.add(2, "Link", n, (x, y, 360, 240), f"item:{i}", color=["teal", "brown", "navy", "olive"][i % 4])
    if p.get("findbar"):
        s.add(1, "Group", "Find bar", (1000, 115, 420, 40))
        s.add(2, "TextField", "Find in page", (1010, 120, 300, 30), "findbox", value="Marvel Comics")
        s.add(2, "Button", "Close find bar", (1385, 120, 30, 30), "findclose", icon="cross")
    return s


def screen_start(p, say):
    app = p.get("app", "Safari")
    tabs = p.get("tabs", ["Start Page", "Untitled", "YouTube"])
    favs = p.get("favs", ["YouTube", "Wikipedia", "GitHub", "News"])
    cur = p.get("cur", len(tabs) - 1)
    s = Screen(app, tabs[cur], tabs=list(tabs), cur=cur)
    s.add(0, "Window", tabs[cur], (0, 25, W, H - 25))
    browser_bar(s, tabs, cur, "")
    s.add(1, "Button", "Cancel", (1260, 72, 80, 32), "cancel")
    s.add(1, "WebArea", "Start Page", (0, 115, W, H - 115), "pane:page")
    s.add(2, "Heading", "Favourites", (200, 160, 200, 30))
    for i, f in enumerate(favs):
        s.add(2, "Link", f, (200 + 150 * i, 210, 120, 120), f"fav:{f}", color="navy")
    s.add(2, "Link", "Channel guide", (200, 420, 200, 30), "guide")
    return s


def screen_chat(p, say):
    app = p.get("app", "WhatsApp")
    names = p.get("names", ["Sumit Tissa", "Akarsh Shroff", "Rayan Mehta", "Pranjal SoapSaaf Kar", "Me", "chacha", "Study group"])
    opened = p.get("open", names[0])
    s = Screen(app, app)
    s.add(0, "Window", app, (0, 25, W, H - 25))
    s.add(1, "TextField", "Search", (90, 70, 320, 30), "searchbox", draw="Search")
    s.add(1, "ScrollArea", "Chats", (80, 110, 360, 770), "pane:list")
    for i, n in enumerate(names):
        s.add(2, "Button", n, (80, 130 + 70 * i, 360, 68), f"row:{n}", icon="avatar", color="gray")
    s.add(1, "Heading", opened, (460, 50, 300, 40))
    s.add(1, "ScrollArea", "Messages", (440, 100, 1000, 700), "pane:chat")
    s.add(2, "StaticText", say[:90], (500, 200, 600, 24))
    s.add(2, "StaticText", "see you tomorrow", (500, 240, 300, 24))
    s.add(1, "TextArea", "Type a message", (500, 830, 860, 40), "msgbox")
    return s


def screen_app(p, say):
    app = p.get("app", "Calendar")
    s = Screen(app, p.get("title", app))
    s.add(0, "Window", s.title, (100, 60, 1240, 780))
    s.add(1, "Toolbar", "", (100, 60, 1240, 50))
    for i, b in enumerate(p.get("buttons", ["Today", "Previous", "Next", "Add"])):
        s.add(2, "Button", b, (120 + 110 * i, 70, 100, 30), f"button:{b}")
    if p.get("search", True):
        s.add(2, "TextField", p.get("searchlabel", "Search"), (1040, 70, 280, 30), "searchbox", draw="Search")
    s.add(1, "ScrollArea", "Content", (100, 120, 1240, 700), "pane:content")
    items = p.get("items") or ["Standup", "Design review", "Dentist", "Lab report"]
    for i, r in enumerate(items):
        s.add(2, "Row", r, (120, 140 + 60 * i, 1200, 54), f"item:{i}")
    return s


def screen_alien(p, say):
    """An app nobody has heard of, described as data: {"app", "els": [[role, label, x, y, w, h, key,
    color, icon, in_tree, drawn text]], "tree": "full" | "empty"}."""
    s = Screen(p["app"], p["app"])
    s.add(0, "Window", p["app"], (0, 25, W, H - 25))
    empty = p.get("tree") == "empty"
    for role, label, x, y, w, h, key, color, icon, in_tree, draw in p["els"]:
        s.add(1, role, label, (x, y, w, h), key, color=color, icon=icon, tree=bool(in_tree) and not empty, draw=draw)
    return s


BUILDERS = {"editor": screen_editor, "terminal": screen_terminal, "chooser": screen_chooser, "web": screen_web,
            "start": screen_start, "chat": screen_chat, "app": screen_app, "alien": screen_alien}


def menubar(s, popover):
    s.add(0, "MenuBarItem", "Apple", (6, 2, 30, 22), "menu:apple", tree=False, icon="apple")
    s.add(0, "MenuBarItem", s.app, (44, 2, 120, 22), "menu:app", tree=False)
    s.add(0, "MenuBarItem", "Wi-Fi", (1176, 2, 30, 22), "menu:wifi", tree=False, icon="wifi", draw="Wi-Fi")
    s.add(0, "MenuBarItem", "Control Center", (1260, 2, 30, 22), "menu:control", tree=False, icon="sliders", draw="CC")
    s.add(0, "MenuBarItem", "Clock", (1320, 2, 110, 22), "menu:clock", tree=False, draw="Tue 04:12")
    if popover:
        s.add(1, "Window", popover, (1040, 30, 320, 300), "popover")
        s.add(2, "Checkbox", popover, (1060, 50, 280, 30), "popover:toggle")
        for i, n in enumerate(["HomeNet", "Hostel-5G", "Phone hotspot"] if popover == "Wi-Fi" else ["Sound", "Display", "Focus"]):
            s.add(2, "Button", n, (1060, 100 + 44 * i, 280, 34), f"popover:{n}")


def build(spec, say="", front=True):
    p = spec.get("p") or {}
    s = BUILDERS[spec["name"]](p, say)
    if front and p.get("os") != "windows":
        menubar(s, p.get("popover"))
    return s


# ---------------------------------------------------------------- hard screens (--hard)

CLUTTER = ["More", "Info", "Share", "Copy link", "Details", "2h ago", "Edited", "New", "3 unread", "Synced"]
CONTAINERS = ("Window", "ScrollArea", "WebArea", "Toolbar", "Group", "MenuBarItem")


def free(taken, f):
    x, y, w, h = f
    return all(x >= a + c or a >= x + w or y >= b + d or b >= y + h for a, b, c, d in taken)


def harden(s, say):
    """Clutter the front window: small repeated labels, and our own terminal peeking over a free
    corner with the user's words. Nothing is placed over an existing control."""
    rng = random.Random(f"{s.app}|{s.title}|{len(s.els)}")
    # Big text areas may be covered; controls may not.
    taken = [e.frame for e in s.els if (e.role not in CONTAINERS and not (e.role == "TextArea" and e.frame[3] > 100))
             or e.key == "popover"]
    spots = [(x, y, wd, ht) for wd, ht in ((420, 200), (340, 110)) for y in (640, 560, 760, 180, 420)
             for x in (1000, 40, 520, 760, 300) if x + wd <= W and y + ht <= H]
    for f in spots:
        if free(taken, f):
            x, y, w, h = f
            s.add(0, "Window", "agent log", f, "overlay", tree=False)
            for i, line in enumerate([f'heard: "{say}"', f"result for: {say}", "route: planner", "agent log"]):
                s.add(1, "StaticText", line[:52], (x + 8, y + 8 + 22 * i, w - 16, 18), "overlay:line", tree=False)
            taken.append(f)
            break
    # Corners stay as they are: "the button at the bottom right" must keep one answer.
    taken += [(0, 700, 260, 200), (1140, 700, 300, 200)]
    added = 0
    for _ in range(400):
        f = (rng.randrange(10, W - 90), rng.randrange(125, H - 40), rng.choice([46, 62, 78]), 18)
        if added < 45 and free(taken, f):
            s.add(2, rng.choice(["StaticText", "Link", "Button"]), rng.choice(CLUTTER), f)
            taken.append(f)
            added += 1
    return s

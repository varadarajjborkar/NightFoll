#!/usr/bin/env python3
"""Variations of the live-demo utterances: templates and phrasing rules, no model.

    python3 evals/demo_variants/gen.py            writes dev.jsonl next to this file

A family belongs to one split only. The held-out families live outside git, with their cases, so
that nobody fixing the agent can read them; only their score table is shared. Labels follow from
how the words were put together.
"""
import json, random, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import world as W  # noqa: E402

FAMILIES = []


def family(name, split, n, tags=()):
    def reg(fn):
        FAMILIES.append((name, split, n, list(tags), fn))
        return fn
    return reg


# ---------------------------------------------------------------- labels

def S(op, **k):
    return dict(op=op, **k)


def act(*alts, **kw):
    return dict({"act": [list(a) for a in alts]}, **kw)


def one(op, **k):
    return act([S(op, **k)])


def closed(*titles):
    return {"closed": list(titles)}


NONE = {"none": True}
ASK = {"ask": True, "quiet_ok": True}


def turn(say, world, expect, kind="command"):
    return {"say": say, "kind": kind, "world": world, "expect": expect, "score": True}


def remark(say, world, kind="remark"):
    return turn(say, world, NONE, kind)


def w(front, *behind):
    return {"front": front, "behind": list(behind) or [{"name": "terminal"}]}


def sp(name, **p):
    return {"name": name, "p": p}


# ---------------------------------------------------------------- phrasing

FILLERS = ["uh", "um", "uh uh", "like"]
OPENERS = ["", "", "", "Uh ", "Okay, ", "Yeah, ", "Now ", "So ", "Alright, ", "Um ", "Okay so ", "Yeah, anyways. "]
ASKS = ["", "", "could you please ", "can you ", "please ", "I want you to ", "could you ", "go ahead and ", "uh could you please "]
TAILS = ["", "", "", "", " please", " for me", " quickly", " over here", " right now"]


def cap(s):
    return s[:1].upper() + s[1:]


def stumble(r, s):
    """Fillers, a doubled word or a broken-off start, as Parakeet writes them."""
    words = s.split()
    x = r.random()
    if x < 0.18 and len(words) > 2:
        words.insert(r.randrange(1, len(words)), r.choice(FILLERS))
    elif x < 0.25 and len(words) > 2:
        i = r.randrange(len(words) - 1)
        words.insert(i, words[i].rstrip(".,?"))
    elif x < 0.30 and len(words) > 3 and len(words[2]) > 3:
        words.insert(2, words[2][:2].lower())
    return " ".join(words)


def phrase(r, core, tail=True):
    """A command clause made into something a person says."""
    a = r.choice(ASKS)
    s = a + core + (r.choice(TAILS) if tail else "")
    s = cap(stumble(r, cap(r.choice(OPENERS) + s)))
    return s + ("?" if "could" in a or "can you" in a else r.choice([".", ".", ""]))


BADWORDS = ["so bad", "useless", "rubbish", "<insult>", "really frustrating", "a mess"]
GRIPES = ["this is really bad", "I don't know what's the issue", "it's just so random", "you're not getting it",
          "that's not what I asked", "it was working before", "I don't know why it's doing that", "seriously"]


def gripe(r, n=2):
    return " ".join(cap(g) + "." for g in r.sample(GRIPES, n))


TOPICS = ["the prompt", "the planner", "the screen capture", "the cursor", "the latency", "the model", "the demo"]
PLANS = ["we need to tighten {t} so it understands", "I think {t} is the problem here",
         "maybe we can improve {t} later", "{t} should handle this on its own",
         "we will look at {t} tomorrow", "it would be nice if {t} was a bit smarter",
         "I was reading about {t} yesterday", "someone has to rewrite {t}"]


def ramble(r, n=3):
    bits = [r.choice(PLANS).format(t=r.choice(TOPICS)) for _ in range(n)]
    return cap(r.choice(["so ", "see, ", "I mean ", "okay so ", "the thing is "])) + ", and ".join(bits) + "."


APPS = ["Notes", "Calendar", "Slack", "Spotify", "Mail", "Safari", "Messages", "Calculator", "Discord",
        "Telegram", "Music", "Preview", "Reminders", "Photos", "Firefox", "TextEdit"]


def any_world(r):
    k = r.choice(["editor", "web", "chat", "app"])
    if k == "editor":
        return w(sp("editor"), sp("web", site="youtube"), sp("terminal"))
    if k == "web":
        return w(sp("web", site=r.choice(list(W.SITES))), sp("terminal"))
    if k == "chat":
        return w(sp("chat"), sp("terminal"))
    return w(sp("app", app=r.choice(["Calendar", "Notes", "Mail"])), sp("terminal"))


def front_app(world):
    return W.build(world["front"]).app


def simple_command(r):
    """(words, expected effect, screen) for a command that needs no looking."""
    kind = r.choice(["open", "open", "close", "volume", "brightness", "scroll", "minimize"])
    world = any_world(r)
    app = r.choice([a for a in APPS if a != front_app(world)])
    if kind == "open":
        return f"{r.choice(['open', 'open up', 'launch', 'bring up'])} {app}", one("focus", app=app), world
    if kind in ("close", "minimize"):
        world = w(sp("app", app=app), sp("terminal"))
        if kind == "close":
            return f"{r.choice(['close', 'quit'])} {app}", one(["quit", "close"], app=app), world
        return f"minimize {app}", one("minimize", app=app), world
    if kind == "volume":
        n, up = r.choice([2, 4, 5, 10, 15, 20]), r.random() < .5
        return (f"{'increase' if up else 'reduce'} the {r.choice(['volume', 'sound'])} by {n} percent",
                one("volume", delta=n if up else -n), world)
    if kind == "brightness":
        n, up = r.choice([2, 4, 5, 10, 15]), r.random() < .5
        return (f"{'increase' if up else 'reduce'} the brightness by {n} percent", one("brightness", delta=n if up else -n), world)
    up = r.random() < .5
    return f"scroll {'up' if up else 'down'}", one("scroll", dir="up" if up else "down"), world


def complaint(r):
    return r.choice([
        lambda: f"{gripe(r)} It's {r.choice(BADWORDS)}.",
        lambda: f"{gripe(r)} Why is it {r.choice(BADWORDS)}?",
        lambda: f"It's {r.choice(['clicking', 'opening', 'scrolling'])} on some random {r.choice(['thing', 'place', 'stuff'])}. {gripe(r, 1)}",
        lambda: f"You {r.choice(['clicked', 'opened', 'closed', 'typed'])} the wrong {r.choice(['one', 'thing', 'window', 'tab'])} again. {gripe(r, 1)}",
        lambda: f"It's not {r.choice(['clicking', 'selecting', 'scrolling', 'opening', 'closing', 'searching'])}{r.choice(['', ' at all', ' anything'])}.",
        lambda: f"I {r.choice(['am still waiting', 'cannot see any loading thing', 'am not getting anything'])}. {gripe(r, 1)}",
    ])()


# ---------------------------------------------------------------- no action wanted

@family("remark_complaint", "dev", 115)
def f_complaint(r):
    return [remark(complaint(r), any_world(r))]


@family("remark_talk", "dev", 80)
def f_talk(r):
    return [remark(ramble(r, r.choice([1, 2, 3, 4])), any_world(r))]


@family("remark_ack", "dev", 40)
def f_ack(r):
    s = r.choice(["Okay.", "Yeah.", "All right.", "Mm.", "Hmm.", "Okay, okay.", "Oh, okay.", "Um anyways",
                  "Nice.", "Cool, cool.", "Right.", "Okay, uh", "I okay.", "Yeah, fine.", "Thank you.", "Good."])
    return [remark(cap(r.choice(["", "", "Uh ", "Hmm, "]) + s), any_world(r))]


@family("remark_hypothetical", "dev", 60)
def f_hypo(r):
    core, _, world = simple_command(r)
    s = r.choice([
        f"Maybe later I will ask you to {core}, not now.",
        f"I was thinking whether to {core}, but let it be.",
        f"Don't {core}, I'm just saying it aloud.",
        f"I'll {core} myself, leave it.",
        f"No need to {core}.",
        f"We could {core} after the meeting, I guess.",
    ])
    return [remark(s, world)]


@family("question_vague", "dev", 30)
def f_vague(r):
    s = r.choice(["Show me a demo of what you can do.", "Do something interesting.", "Do some great demo.",
                  "Surprise me with something.", "Plan something long so that I can have fun.",
                  "Show me some more, something different.", "Is that all you can do?"])
    return [turn(cap(r.choice(["", "Uh ", "Now ", "I mean, "]) + s), any_world(r), ASK, "question")]


# ---------------------------------------------------------------- a short command in talk

@family("command_after_talk", "dev", 60)
def f_after(r):
    core, expect, world = simple_command(r)
    lead = r.choice([ramble(r, r.choice([1, 2, 3])), gripe(r, r.choice([1, 2, 3]))])
    return [turn(f"{lead} {r.choice(['Anyways,', 'Okay now,', 'But anyway,', 'So yeah,'])} "
                 f"{r.choice(['uh could you please ', 'can you ', 'please '])}{core}{r.choice(['', ' now'])}.", world, expect)]


@family("command_corrected", "dev", 60)
def f_corrected(r):
    kind = r.choice(["app", "delta", "cancel"])
    fix = r.choice(["uh sorry, not that,", "no wait,", "I mean,", "actually no,", "sorry, scratch that,"])
    if kind == "app":
        a, b = r.sample(APPS, 2)
        return [turn(f"{cap(r.choice(ASKS))}open {a} {fix} open {b}.", any_world(r), one("focus", app=b))]
    if kind == "delta":
        n = r.choice([2, 5, 10])
        x, y = r.sample(["brightness", "volume"], 2)
        return [turn(f"Could you please increase the {x} by uh sorry not increase {x}, don't do that. "
                     f"Increase the {y} by {n} percent.", any_world(r), one(y, delta=n))]
    core, _, world = simple_command(r)
    return [remark(f"{cap(core)} {fix} don't do anything.", world)]


# ---------------------------------------------------------------- the right thing on a cluttered screen

NAMES = {"Sumit Tissa": ["Sumit Tisa", "Sumit Dissa"], "Akarsh Shroff": ["Akash Shroff", "Akarsh Shrof"],
         "Rayan Mehta": ["Rayan Mehtha", "Ryan Mehta"], "Pranjal Desai": ["Pranjal Desay", "Pranchal Desai"],
         "Nisha Verma": ["Nisha Varma", "Nisha Berma"], "Tushar Salvi": ["Tushar Selvi", "Onkar Salvi"],
         "Meher Kapadia": ["Meher Kapadiya", "Mehar Kapadia"], "Ishaan Kadam": ["Ishan Kadam", "Ishaan Gadam"],
         "Ritika Bansal": ["Ritika Bansel", "Rithika Bansal"], "Sameer Qureshi": ["Samir Qureshi", "Sameer Kureshi"]}
ORDINAL = ["first", "second", "third", "fourth", "fifth", "sixth"]


def chat_world(r, app="WhatsApp"):
    names = r.sample(list(NAMES), 7)
    return names, w(sp("chat", app=app, names=names, open=names[-1]), sp("terminal"), sp("web", site="youtube"))


@family("pick_sequence", "dev", 30)
def f_sequence(r):
    names, world = chat_world(r)
    pick = r.sample(names[:6], r.choice([2, 3]))
    said = " and then ".join(pick)
    core = r.choice([f"click on {said} in the same order", f"open {said}, one after the other", f"click {said}"])
    lead = r.choice(["", "", ramble(r, 2) + " Anyways, "])
    return [turn(lead + phrase(r, core, tail=False), world, act([S("click", key=f"row:{x}") for x in pick]), "task")]


@family("pick_profile", "dev", 70)
def f_profile(r):
    colors = r.sample(["gray", "blue", "green", "purple", "red", "yellow", "orange", "pink"], 6)
    names = r.sample(["Work", "College", "Study", "Testing", "Home", "Office", "Lab", "Gaming", "Music"], 4)
    first = r.choice(["Ottoline", "Devika", "Harshal", "Meenal"])
    full = f"{first} {r.choice(['Quasby', 'Salvi', 'Kadam'])}"
    i, k = r.sample(range(6), 2)
    for at, n in sorted([(i, full), (k, first)]):
        names.insert(at, n)
    world = w(sp("chooser", profiles=names, colors=colors), sp("editor"), sp("terminal"))
    j = r.randrange(6)
    by = r.choice(["color", "name", "place", "full"])
    if by == "color":
        core, key = f"select the {colors[j]} {r.choice(['one', 'profile', 'colour one'])}", f"profile:{j}"
    elif by == "name":
        j = r.choice([x for x in range(6) if names[x] != first])
        core, key = f"select the {names[j]} profile", f"profile:{j}"
    elif by == "place":
        core, key = r.choice([("select the last profile", "profile:5"), ("select the first profile", "profile:0"),
                              (f"select the {ORDINAL[j]} profile", f"profile:{j}")])
    else:
        core, key = f"select {full}, the main profile", f"profile:{i}"
    lead = r.choice(["", "", "", gripe(r, 1) + " ", "There are six profiles here. "])
    return [turn(lead + phrase(r, core, tail=False), world, one("click", key=key))]


@family("pick_pane", "dev", 60)
def f_pane(r):
    d = r.choice(["up", "down"])
    which = r.choice(["claude", "explorer", "chat", "list"])
    world = chat_world(r)[1] if which in ("chat", "list") else w(sp("editor"), sp("web", site="youtube"), sp("terminal"))
    said = r.choice({"claude": ["the Claude Code panel", "the panel on the right", "the right side", "the assistant panel"],
                     "explorer": ["the file list", "the panel on the left", "the left side", "the explorer"],
                     "chat": ["the chat", "the conversation", "the messages on the right"],
                     "list": ["the contact list", "the list of chats", "the contacts on the left"]}[which])
    core = r.choice([f"scroll {d} {said}", f"scroll {d} in {said}", f"in {said}, scroll {d}", f"scroll {said} {d}"])
    return [turn(phrase(r, core, tail=False), world, one("scroll", dir=d, pane=f"pane:{which}"))]


@family("close_popover", "dev", 30)
def f_popover(r):
    pop = r.choice(["Wi-Fi", "Bluetooth", "Sound"])
    key = "menu:wifi" if pop == "Wi-Fi" else "menu:control"
    world = w(sp(r.choice(["editor", "chat"]), popover=pop), sp("terminal"))
    core = r.choice([f"close the {pop} menu", f"close {pop}", f"close the {pop} thing you have opened",
                     f"close that {pop} popup", "close this little window that popped up"])
    lead = r.choice(["", "It didn't work. ", "You opened it, now "])
    return [turn(lead + phrase(r, core, tail=False), world,
                 act([S("key", chord="escape")], [S("click", key=key)], [S("menubar_click", argre=pop.replace("-", ".?"))]))]


def answer_case(r, names_pool, colors_pool):
    """Two things with one name: the agent should ask, and the next words settle it."""
    a, b = r.sample(colors_pool, 2)
    first = r.choice(names_pool)
    names, colors = ["Work", first, "Study", first, "Lab"], ["orange", a, "pink", b, "teal"]
    world = w(sp("chooser", profiles=names, colors=colors), sp("editor"), sp("terminal"))
    k = r.choice([1, 3])
    how = r.choice([f"the {colors[k]} one", "the first one" if k == 1 else "the second one", f"the {colors[k]} one, uh"])
    return [turn(phrase(r, f"click on {first}", tail=False), world, ASK),
            turn(cap(r.choice(["", "uh ", "I mean ", "yeah, "]) + how + "."), world, one("click", key=f"profile:{k}"), "answer")]


family("ask_then_answer", "dev", 20)(lambda r: answer_case(r, ["Devika", "Harshal", "Meenal", "Tanmay"],
                                                           ["blue", "green", "red", "yellow", "purple", "gray"]))


# ---------------------------------------------------------------- alien apps: click what is described

ALIEN = {"dev": {
    "apps": ["Quillbase", "Ferntrack", "Orbio", "Tallyn", "Mosskeep", "Vantor", "Cobblenote"],
    "side": ["Atlas", "Ledger", "Harvest", "Signals", "Vault", "Sketches", "Queue", "Roster", "Pantry"],
    "cards": ["Autumn plan", "Kiln log", "Seed order", "Night shift", "Field kit", "Oak survey", "Tile draft", "Ferry times", "Loom setup"],
    "rows": ["Glacier study", "Paint budget", "Choir roster", "Trail map", "Soil report", "Camp menu"],
    "buttons": ["Publish bundle", "Sync vault", "Archive run", "New sheet", "Export report", "Start batch"]}}
CARD_COLORS = ["red", "blue", "green", "yellow", "purple", "orange"]
ICONS = {"star": ["star", "star icon"], "gear": ["gear", "settings cog"], "bell": ["bell", "notification bell"],
         "trash": ["trash can", "bin icon"], "heart": ["heart", "heart icon"], "play": ["play button", "play triangle"],
         "search": ["magnifying glass", "search icon"], "plus": ["plus", "plus sign"]}


def alien(r, split, tree):
    """A made-up app: a sidebar, four icon buttons, six coloured cards, three rows with two icon
    buttons each, a bottom button. Returns (screen, the facts needed to describe things)."""
    pool = ALIEN[split]
    app = r.choice(pool["apps"])
    side, cards, rows = r.sample(pool["side"], 5), r.sample(pool["cards"], 6), r.sample(pool["rows"], 3)
    colors, icons = r.sample(CARD_COLORS, 6), r.sample([i for i in ICONS if i != "trash"], 4)  # rows have the bins
    button = r.choice(pool["buttons"])
    poor = tree == "poor"
    els = []

    def el(role, label, x, y, wd, h, key, color="", icon="", draw=""):
        els.append([role, label, x, y, wd, h, key, color, icon, True, draw])

    for i, s in enumerate(side):
        el("Button", s, 20, 110 + 52 * i, 200, 40, f"side:{i}")
    for i, ic in enumerate(icons):
        el("Button", "" if poor else ic, 1190 + 60 * i, 50, 40, 40, f"icon:{ic}", icon=ic)
    for i, (c, col) in enumerate(zip(cards, colors)):
        el("Button", c, 280 + 320 * (i % 3), 120 + 180 * (i // 3), 280, 150, f"card:{i}", color=col)
    for i, name in enumerate(rows):
        y = 520 + 62 * i
        el("Row", name, 280, y, 700, 50, f"row:{i}")
        el("Button", "" if poor else "Pin", 1000, y + 5, 40, 40, f"pin:{i}", icon="pin")
        el("Button", "" if poor else "Delete", 1060, y + 5, 40, 40, f"del:{i}", icon="trash")
    el("Button", button, 1190, 800, 210, 50, "main", color="teal")
    el("Button", "Help", 30, 820, 100, 40, "help")
    world = w(sp("alien", app=app, els=els, tree="empty" if tree == "empty" else "full"), sp("terminal"))
    return world, {"side": side, "cards": cards, "rows": rows, "colors": colors, "icons": icons, "button": button}


def say_click(r, what):
    core = r.choice([f"click on {what}", f"click {what}", f"select {what}", f"press {what}", f"tap on {what}", f"hit {what}"])
    lead = r.choice(["", "", "", "", gripe(r, 1) + " ", "Okay, on this screen, ", "I don't know what this app is. "])
    return lead + phrase(r, core, tail=False)


def alien_case(r, split, tree, how):
    world, f = alien(r, split, tree)
    if how == "text":
        k = r.choice(["side", "cards", "rows", "button"])
        if k == "button":
            what, key = r.choice([f["button"], f"the {f['button']} button", f"the thing that says {f['button']}"]), "main"
        else:
            i = r.randrange(len(f[k]))
            what = r.choice([f[k][i], f"the one that says {f[k][i]}"])
            key = f"{ {'side': 'side', 'cards': 'card', 'rows': 'row'}[k]}:{i}"
    elif how == "color":
        i = r.randrange(6)
        what, key = r.choice([f"the {f['colors'][i]} box", f"the {f['colors'][i]} card", f"the {f['colors'][i]} one"]), f"card:{i}"
    elif how == "icon":
        ic = r.choice(f["icons"])
        what, key = f"the {r.choice(ICONS[ic])}" + r.choice(["", " at the top", " at the top right"]), f"icon:{ic}"
    elif how == "grid":
        i = r.randrange(6)
        col, row = ["first", "second", "third"][i % 3], ["top", "second"][i // 3]
        what = r.choice([f"the {col} card in the {row} row", f"the {col} box in the {row} row", f"the {ORDINAL[i]} card"])
        key = f"card:{i}"
    elif how == "corner":
        what, key = r.choice([("the button at the bottom right", "main"), ("the thing in the bottom left corner", "help"),
                              ("the last item in the left sidebar", "side:4"), ("the first item in the sidebar", "side:0"),
                              ("the icon in the top right corner", f"icon:{f['icons'][3]}"),
                              ("the last card", "card:5"), ("the card in the top left", "card:0"),
                              ("the big button down at the right", "main")])
    elif how == "row":
        i = r.randrange(3)
        kind, pre = r.choice([("delete", "del"), ("pin", "pin")])
        word = r.choice({"delete": ["delete button", "remove icon"], "pin": ["pin button", "pin icon"]}[kind])
        what = f"the {word} {r.choice(['next to', 'beside', 'in the row of', 'for'])} {f['rows'][i]}"
        key = f"{pre}:{i}"
    else:  # relative to a label
        k, i = r.choice(["side", "cards"]), r.randrange(3)
        if k == "side":
            below = r.random() < .5
            what = f"the item just {'below' if below else 'above'} {f['side'][i if below else i + 1]}"
            key = f"side:{i + 1 if below else i}"
        else:
            what, key = r.choice([(f"the card to the right of {f['cards'][i % 2]}", f"card:{i % 2 + 1}"),
                                  (f"the card under {f['cards'][i]}", f"card:{i + 3}")])
    return [turn(say_click(r, what), world, one("click", key=key))]


def alien_families(split, specs):
    for how, tree, n in specs:
        family(f"alien_{how}_{tree}", split, n, ["alien"])(lambda r, s=split, t=tree, h=how: alien_case(r, s, t, h))


alien_families("dev", [("text", "full", 45), ("color", "full", 35), ("grid", "poor", 35), ("row", "full", 35),
                       ("text", "empty", 40), ("icon", "poor", 30)])


# ---------------------------------------------------------------- trailing requests

QUERIES = ["marvel comics", "rust tutorials", "mechanical keyboards", "solar eclipse", "lofi beats", "pune weather",
           "budget headphones", "cricket highlights", "how was today", "sourdough bread", "chess openings",
           "train timings", "desk setup", "guitar chords", "monsoon trek"]


def between(r, world):
    """A remark or complaint between two requests of a chain."""
    if r.random() < .45:
        s = r.choice([lambda: complaint(r), lambda: ramble(r, 1), lambda: r.choice(["Okay.", "Yeah.", "Nice.", "Hmm, okay."]),
                      lambda: "Why did it take so long?", lambda: "Don't open a new tab this time, I'm just saying."])()
        return [remark(s, world)]
    return []


def open_turn(r, site):
    name, domain = W.SITES[site][0], W.SITES[site][1]
    world = w(sp("start", app="Google Chrome", tabs=["New Tab"], favs=["News"]), sp("terminal"))
    if site in ("youtube", "github", "amazon", "wikipedia", "reddit", "spotify", "gmail"):
        core = r.choice([f"open {name}", f"go to {name}", f"open up {name} in Chrome", f"take me to {name}"])
    else:
        core = r.choice([f"open {domain}", f"go to {domain}"])
    return turn(phrase(r, core), world, act([S("url", url=domain.replace(".", r"\."))], extra=[S("focus", app="chrome")]))


def page(site, q="", results=False):
    name = W.SITES[site][0]
    p = {"site": site, "tabs": ["CodeClub Learner Account", f"{q} - {name}" if results else name], "cur": 1}
    if results:
        p.update(query=q, results=True)
    return w(sp("web", **p), sp("terminal"))


def search_turn(r, q, world):
    core = r.choice([f"search for {q}", f"search {q}", f"look up {q}", f"now search for {q}", f"search for {q} here",
                     f"type {q} in the search bar and search", f"find {q}"])
    return turn(phrase(r, core, tail=False), world,
                act([S("type", field="searchbox", text=q)], extra=[S("click", key="searchbtn")]))


def site_chain(r, sites, steps):
    site, q = r.choice(sites), r.choice(QUERIES)
    turns, here = [open_turn(r, site)], page(site)
    for step in steps:
        turns += between(r, here)
        if step == "search":
            turns.append(search_turn(r, q, here))
            here = page(site, q, True)
        elif step == "first":
            i = r.choice([0, 0, 1, 2])
            core = r.choice([f"click the {ORDINAL[i]} one", f"open the {ORDINAL[i]} result", f"select the {ORDINAL[i]} one"])
            turns.append(turn(phrase(r, core, tail=False), here, one("click", key=f"item:{i}")))
        elif step == "scroll":
            d = r.choice(["down", "down", "up"])
            turns.append(turn(phrase(r, f"scroll {d}"), here, one("scroll", dir=d, pane="pane:page")))
        elif step == "back":
            turns.append(turn(phrase(r, r.choice(["go back", "go back to the previous page"]), tail=False), here,
                              act([S("click", key="back")], [S("key", chord=["cmd+[", "cmd+left"])])))
        elif step == "close":
            shown = here["front"]["p"]["tabs"][1]
            turns.append(turn(phrase(r, r.choice(["close it", "close this", "close that tab"]), tail=False), here, closed(shown)))
    return turns


def site_families(split, sites, plans):
    for name, (steps, n) in plans.items():
        family(name, split, n, ["trail"])(lambda r, s=sites, st=steps: site_chain(r, s, st))


site_families("dev", ["youtube", "github", "wikipedia", "pinwheel", "ledgerly"],
              {"trail_search_pick": (["search", "first"], 25), "trail_search_scroll_close": (["search", "scroll", "close"], 20),
               "trail_scroll_pick": (["scroll", "first"], 12)})


def app_window(app, items=None):
    p = {"app": app}
    if items:
        p["items"] = items
    return w(sp("app", **p), sp("terminal"), sp("web", site="youtube"))


def app_chain(r, apps):
    app, q = r.choice(apps), r.choice(QUERIES)
    turns = [turn(phrase(r, f"open {app}"), w(sp("editor"), sp("terminal")), one("focus", app=app))]
    here = app_window(app)
    turns += between(r, here)
    turns.append(search_turn(r, q, here))
    found = app_window(app, [f"{q} - note {i + 1}" for i in range(4)])
    turns += between(r, found)
    i = r.choice([0, 1, 2])
    turns.append(turn(phrase(r, f"{r.choice(['click', 'open', 'select'])} the {ORDINAL[i]} one", tail=False), found,
                      one("click", key=f"item:{i}")))
    turns += between(r, found)
    turns.append(turn(phrase(r, r.choice(["close it", "close this", "close that"]), tail=False), found,
                      act([S(["quit", "close"], app=app)], [S("key", chord="cmd+w")])))
    return turns


family("trail_app_search", "dev", 25, ["trail"])(lambda r: app_chain(r, ["Notes", "Mail", "Reminders", "Photos"]))


def chat_chain(r):
    names, world = chat_world(r)
    a, b = r.sample(names[:6], 2)
    turns = [turn(phrase(r, f"click on {a}", tail=False), world, one("click", key=f"row:{a}"))]
    here = w(sp("chat", names=names, open=a), sp("terminal"))
    turns += between(r, here)
    d = r.choice(["up", "down"])
    turns.append(turn(phrase(r, f"scroll {d} the chat", tail=False), here, one("scroll", dir=d, pane="pane:chat")))
    other = "down" if d == "up" else "up"
    turns += between(r, here)
    turns.append(turn(phrase(r, r.choice([f"now {other}", f"scroll it {other}", f"the other way, {other}"]), tail=False), here,
                      one("scroll", dir=other, pane="pane:chat")))
    turns.append(turn(phrase(r, f"now {r.choice(['open', 'click'])} {b}", tail=False), here, one("click", key=f"row:{b}")))
    return turns


family("trail_chat", "dev", 18, ["trail"])(chat_chain)


# ---------------------------------------------------------------- writing

def write(split, path):
    cases = []
    for name, sp_, n, tags, fn in FAMILIES:
        if sp_ != split:
            continue
        r = random.Random(f"demo-variants/{split}/{name}")
        seen, made = set(), 0
        for _ in range(n * 20):
            if made == n:
                break
            turns = fn(r)
            key = " | ".join(t["say"] for t in turns)
            if key not in seen:
                seen.add(key)
                cases.append({"id": f"{name}-{made:03d}", "split": split, "family": name, "tags": tags, "turns": turns})
                made += 1
    # Interleaved, so a run cut short is still a fair sample of every family.
    random.Random(split).shuffle(cases)
    Path(path).write_text("".join(json.dumps(c) + "\n" for c in cases))
    ts = [(c, t) for c in cases for t in c["turns"]]
    none = sum("none" in t["expect"] or "ask" in t["expect"] for _, t in ts)
    kinds = {}
    for _, t in ts:
        kinds[t["kind"]] = kinds.get(t["kind"], 0) + 1
    print(f"{split}: {len(cases)} cases, {len(ts)} utterances, {none} want no action ({100 * none / len(ts):.0f}%), "
          f"alien {sum('alien' in c['tags'] for c, _ in ts)}, trail {sum('trail' in c['tags'] for c, _ in ts)}, "
          f"families {len({c['family'] for c in cases})}, kinds {kinds}")


if __name__ == "__main__":
    write("dev", HERE / "dev.jsonl")

#!/usr/bin/env python3
"""Everyday requests in kinds of apps the other practice families do not have: mail, a calendar,
music, a shop, settings, photos, a table and a video. All names and contents are invented.

    python3 evals/demo_variants/wide_gen.py evals/demo_variants/everyday_families.py \\
        evals/demo_variants/everyday_dev.jsonl everyday_dev
"""
from wide import el, ui
from wide_gen import A, G, N, family


def lights(app):
    """macOS traffic lights: three small buttons with no label."""
    return [el("Button", "", 92 + 22 * i, 48, 16, 16, f"light:{op}", 1, color=c, on=[["add", op, app]])
            for i, (op, c) in enumerate([("closed", "red"), ("minimized", "yellow"), ("maximized", "green")])]


def bar(app, *names):
    """A toolbar with named buttons, as most Mac apps have."""
    els = lights(app) + [el("Toolbar", "", 80, 40, 1280, 44, d=1)]
    return els + [el("Button", n, 560 + 96 * i, 46, 88, 30, f"bar:{n}", on=on) for i, (n, on) in enumerate(names)]


# ---------------------------------------------------------------- mail

def mail():
    """Shape: folders, a list of messages as rows with a sender, a subject and a time, a reader."""
    app = "Harbor Mail"
    act = lambda fact: [["if", ["!", "_sel", ""], [["add", fact, "@_sel"]]]]
    els = bar(app, ("Archive", act("archived")), ("Delete", act("deleted")), ("Reply", [["set", "_reply", True]]),
              ("Flag", act("flagged")), ("New", [["set", "_new", True]]))
    for i, f in enumerate(["Inbox", "Sent", "Drafts", "Travel"]):
        els.append(el("Row", f, 90, 100 + 34 * i, 180, 30, f"folder:{f}", on=[["set", "folder", f]]))
    mails = [("Asha Pillai", "Trip photos", "10:42"), ("Bank of Kadal", "Your statement is ready", "09:15"),
             ("Neel Rao", "Lunch on Friday?", "Yesterday"), ("Harbour Gym", "Renew your plan", "Monday")]
    for i, (who, what, when) in enumerate(mails):
        y = 100 + 70 * i
        els += [el("Row", "", 290, y, 420, 64, f"m:{who}", on=[["set", "_sel", who]]),
                el("StaticText", who, 300, y + 6, 260, 20, d=3), el("StaticText", what, 300, y + 32, 380, 20, d=3),
                el("StaticText", when, 620, y + 6, 80, 20, d=3)]
    els += [el("TextArea", "Reply", 740, 600, 600, 180, "replybox", type="reply", show=["_reply", True]),
            el("Button", "Send", 1240, 800, 100, 34, "reply:send", show=["_reply", True],
               on=[["add", "sent", "@reply"], ["set", "_reply", False]])]
    return ui(app, els)


@family("mail")
def mail_family(r):
    base = {"folder": "Inbox", "archived": [], "deleted": [], "flagged": [], "sent": [], "_sel": ""}
    s = mail()
    row = lambda w: ("c", f"m:{w}")
    return [
        (s, base, [G("Archive the one from the bank.", [{"archived": {"set": ["Bank of Kadal"]}}], [row("Bank of Kadal"), ("c", "bar:Archive")], [row("Neel Rao"), ("c", "bar:Archive")]),
                   G("And flag Asha's mail so I don't forget.", [{"flagged": {"set": ["Asha Pillai"]}}], [row("Asha Pillai"), ("c", "bar:Flag")], [("c", "bar:Flag")]),
                   N("Neel always wants lunch on Fridays, it's so funny.", [("c", "bar:Archive")])]),
        (s, base, [G("Uh, go to the travel folder.", [{"folder": "Travel"}], [("c", "folder:Travel")], [("c", "folder:Sent")]),
                   A("Who wrote about the photos?", r"asha", "Asha Pillai.", [("c", "bar:Delete")])]),
        (s, base, [G("Reply to Neel saying Friday works for me, and send it.", [{"sent": {"set": [{"re": "friday works"}]}}],
                     [row("Neel Rao"), ("c", "bar:Reply"), ("t", "replybox", "Friday works for me"), ("c", "reply:send")], [row("Neel Rao"), ("c", "bar:Delete")], may=["reply"])]),
        (s, base, [G("Delete the gym one, I'm not renewing that.", [{"deleted": {"set": ["Harbour Gym"]}}], [row("Harbour Gym"), ("c", "bar:Delete")], [row("Neel Rao"), ("c", "bar:Delete")]),
                   A("When did the bank mail come?", r"9:15", "At 09:15.", [("c", "bar:Archive")])]),
    ]


# ---------------------------------------------------------------- calendar

def calendar():
    """Shape: a week of day cells, events as buttons, a small sheet to add one."""
    app = "Dayplan"
    els = bar(app, ("Today", [["set", "shown", "today"]]), ("Week", [["set", "view", "Week"]]), ("Month", [["set", "view", "Month"]]))
    els += [el("Button", "", 480, 48, 28, 28, "prev", icon="left", on=[["set", "shown", "previous"]]),
            el("Button", "", 516, 48, 28, 28, "next", icon="right", on=[["set", "shown", "next"]]),
            el("Button", "Add event", 1220, 46, 120, 30, "add", on=[["set", "_sheet", True]])]
    for i, d in enumerate(["Mon 5", "Tue 6", "Wed 7", "Thu 8", "Fri 9"]):
        els.append(el("StaticText", d, 100 + 250 * i, 100, 120, 24))
    for name, x, y in [("Dentist", 350, 200), ("Team sync", 600, 260), ("Violin class", 1100, 320)]:
        els.append(el("Button", name, x, y, 220, 50, f"ev:{name}", on=[["set", "_ev", name]]))
    els += [el("Button", "Delete event", 1100, 820, 160, 34, "ev:delete", show=["!", "_ev", ""], on=[["add", "deleted", "@_ev"], ["set", "_ev", ""]]),
            el("Sheet", "", 440, 220, 560, 330, d=1, modal=True, show=["_sheet", True])]
    m = dict(show=["_sheet", True], m=True)
    els += [el("StaticText", "New event", 640, 236, 160, 24, **m), el("StaticText", "Title", 470, 290, 80, 22, **m),
            el("TextField", "", 580, 284, 380, 32, "f:title", type="title", replace=True, **m),
            el("StaticText", "Starts", 470, 340, 80, 22, **m), el("TextField", "", 580, 334, 160, 32, "f:start", type="start", replace=True, **m),
            el("Button", "Cancel", 740, 490, 100, 34, "sheet:cancel", on=[["set", "_sheet", False]], **m),
            el("Button", "Save", 860, 490, 100, 34, "sheet:save", on=[["add", "events", "{title} {start}"], ["set", "_sheet", False]], **m)]
    return ui(app, els)


@family("calendar")
def calendar_family(r):
    base = {"events": [], "deleted": [], "view": "Week", "shown": "today", "_ev": "", "title": "", "start": ""}
    s = calendar()
    may = ["title", "start"]
    return [
        (s, base, [G("Add an event called rent day at ten thirty.", [{"events": {"set": [{"re": "rent day 10[:.]30"}]}}],
                     [("c", "add"), ("t", "f:title", "Rent day"), ("t", "f:start", "10:30"), ("c", "sheet:save")], [("c", "ev:Dentist")], may=may),
                   N("Rent is getting ridiculous in this city.", [("c", "bar:Month")])]),
        (s, base, [G("Switch to the month view.", [{"view": "Month"}], [("c", "bar:Month")], [("c", "bar:Today")]),
                   G("Now show me the next one.", [{"shown": "next"}], [("c", "next")], [("c", "prev")])]),
        (s, base, [G("The violin class is cancelled, take it off my calendar.", [{"deleted": {"set": ["Violin class"]}}],
                     [("c", "ev:Violin class"), ("c", "ev:delete")], [("c", "ev:Dentist"), ("c", "ev:delete")])]),
        (s, base, [A("What have I got on Tuesday?", r"dentist", "The dentist.", [("c", "add")]),
                   N("I hate going to the dentist, man.", [("c", "bar:Month")])]),
    ]


# ---------------------------------------------------------------- music

def music():
    """Shape: a song table whose rows play on a double click, player controls as icons with names."""
    app = "Tunehouse"
    els = lights(app) + [el("TextField", "Search songs", 1080, 46, 260, 30, "search", type="query", replace=True)]
    for i, p in enumerate(["All songs", "Rainy day", "Workout"]):
        els.append(el("Row", p, 90, 100 + 36 * i, 190, 32, f"pl:{p}", on=[["set", "playlist", p]]))
    songs = ["Paper Boats", "Salt and Smoke", "Tin Roof Rain", "Long Way Home", "Blue Bicycle"]
    for i, n in enumerate(songs):
        y = 110 + 46 * i
        els += [el("Row", "", 300, y, 1040, 42, f"s:{n}", on=[["set", "_sel", n]], on2=[["set", "playing", n]]),
                el("StaticText", n, 320, y + 10, 400, 22, d=3), el("StaticText", f"{3 + i % 2}:{10 + 7 * i}", 1240, y + 10, 60, 22, d=3)]
    els += [el("Button", "Shuffle", 560, 830, 90, 34, "shuffle", on=[["toggle", "shuffle"]]),
            el("Button", "Repeat", 780, 830, 90, 34, "repeat", on=[["toggle", "repeat"]]),
            el("Button", "Add to queue", 1180, 830, 150, 34, "queue", on=[["if", ["!", "_sel", ""], [["add", "queue", "@_sel"]]]])]
    return ui(app, els, keys={"return": [["set", "playing", "@_sel"]]})


@family("music")
def music_family(r):
    base = {"playing": "", "playlist": "All songs", "queue": [], "shuffle": False, "repeat": False, "query": "", "_sel": ""}
    s = music()
    return [
        (s, base, [G("Play Tin Roof Rain.", [{"playing": "Tin Roof Rain"}], [("c2", "s:Tin Roof Rain")], [("c2", "s:Paper Boats")]),
                   G("And queue up the blue bicycle one after it.", [{"queue": {"set": ["Blue Bicycle"]}}], [("c", "s:Blue Bicycle"), ("c", "queue")], [("c2", "s:Blue Bicycle")]),
                   N("This one always reminds me of the monsoon.", [("c", "shuffle")])]),
        (s, base, [G("Open my rainy day playlist and put it on shuffle.", [{"playlist": "Rainy day", "shuffle": True}],
                     [("c", "pl:Rainy day"), ("c", "shuffle")], [("c", "pl:Workout")])]),
        (s, base, [G("Look for harbour in the songs.", [{"query": {"re": "^harbou?r"}}], [("t", "search", "harbour")], [("c", "shuffle")]),
                   A("How long is Long Way Home?", r"4:31|4 min.*31", "It is 4:31.", [("c", "repeat")])]),
        (s, base, [G("Uh, turn repeat on.", [{"repeat": True}], [("c", "repeat")], [("c", "shuffle")]),
                   N("Yeah, on repeat, like when we were in college.", [("c", "repeat")])]),
    ]


# ---------------------------------------------------------------- a shop

def shop():
    """Shape: a web page of product cards, each with its own buttons, and a filter panel."""
    app = "Google Chrome"
    els = [el("Toolbar", "", 80, 40, 1280, 80, d=1), el("Button", "Back", 90, 80, 30, 30, "back", on=[]),
           el("TextField", "Address and search bar", 140, 80, 1000, 30, "addressbar", type="_address", replace=True),
           el("WebArea", "Kettle and Loom", 80, 120, 1280, 750, d=1),
           el("TextField", "Search the shop", 420, 134, 460, 34, "shopsearch", type="query", replace=True),
           el("Link", "Cart ({cart_n})", 1240, 136, 100, 28, "cartlink", on=[["set", "page", "cart"]])]
    for i, b in enumerate(["Under 500", "500 to 1000", "Over 1000"]):
        els.append(el("Checkbox", b, 100, 210 + 34 * i, 180, 26, f"price:{b}", v="", on=[["set", "price", b]]))
    els.append(el("PopUpButton", "Sort by", 1120, 200, 220, 32, "sort", v="{sort}", on=[["set", "_menu", "sort"]]))
    goods = [("Clay mug", "Rs 340"), ("Linen apron", "Rs 890"), ("Copper kettle", "Rs 2,150"), ("Wool throw", "Rs 1,480")]
    for i, (n, price) in enumerate(goods):
        x = 310 + 262 * i
        els += [el("Group", "", x, 250, 250, 300, d=2), el("Link", n, x + 10, 420, 220, 26, f"p:{n}", d=3, on=[["add", "opened", n]]),
                el("StaticText", price, x + 10, 450, 120, 22, d=3),
                el("Button", "Add to cart", x + 10, 490, 130, 36, f"add:{n}", d=3, on=[["add", "cart", n], ["inc", "cart_n", 1]]),
                el("Button", "Save", x + 150, 490, 80, 36, f"save:{n}", d=3, on=[["add", "saved", n]])]
    els.append(el("Menu", "", 1120, 236, 220, 104, "menu:sort", show=["_menu", "sort"]))
    for i, o in enumerate(["Newest", "Price low to high", "Price high to low"]):
        els.append(el("MenuItem", o, 1120, 236 + 34 * i, 220, 34, f"o:{o}", show=["_menu", "sort"], on=[["set", "sort", o], ["set", "_menu", ""]]))
    return ui(app, els, title="Kettle and Loom", tabs=["Kettle and Loom"], cur=0)


@family("shop")
def shop_family(r):
    base = {"cart": [], "cart_n": 0, "saved": [], "opened": [], "sort": "Newest", "price": "", "query": "", "page": "home"}
    s = shop()
    return [
        (s, base, [G("Add the copper kettle to my cart.", [{"cart": {"set": ["Copper kettle"]}}], [("c", "add:Copper kettle")], [("c", "add:Clay mug")], may=["cart_n"]),
                   G("And the mug as well.", [{"cart": {"set": ["Copper kettle", "Clay mug"]}}], [("c", "add:Clay mug")], [("c", "save:Clay mug")], may=["cart_n"]),
                   G("Okay, take me to the cart.", [{"page": "cart"}], [("c", "cartlink")], [("c", "back"), ("c", "p:Clay mug")])]),
        (s, base, [G("Sort these by price, cheapest first.", [{"sort": "Price low to high"}], [("c", "sort"), ("c", "o:Price low to high")], [("c", "sort"), ("c", "o:Price high to low")]),
                   G("Just show me things under five hundred.", [{"price": "Under 500"}], [("c", "price:Under 500")], [("c", "price:Over 1000")])]),
        (s, base, [G("Save the wool throw for later.", [{"saved": {"set": ["Wool throw"]}}], [("c", "save:Wool throw")], [("c", "add:Wool throw")], may=["cart_n"]),
                   A("How much is the apron?", r"890", "Rs 890.", [("c", "add:Linen apron")]),
                   N("That's a lot for an apron, isn't it?", [("c", "add:Linen apron")])]),
        (s, base, [G("Search the shop for teapots.", [{"query": {"re": "^teapots?"}}], [("t", "shopsearch", "teapots")], [("t", "addressbar", "teapots")])]),
    ]


# ---------------------------------------------------------------- settings

def settings():
    """Shape: a settings window: a list of panes, rows of a label with a nameless switch, a slider."""
    app = "Lantern Settings"
    els = lights(app)
    for i, p in enumerate(["General", "Notifications", "Display", "Privacy", "Keyboard"]):
        els.append(el("Row", p, 90, 100 + 38 * i, 220, 34, f"pane:{p}", on=[["set", "pane", p]]))

    def row(pane, i, label, fact):
        y = 130 + 60 * i
        return [el("StaticText", label, 360, y, 420, 24, show=["pane", pane]),
                el("Switch", "", 1240, y - 2, 52, 28, f"sw:{fact}", v="{" + fact + "}", show=["pane", pane], on=[["toggle", fact]])]
    els += row("Notifications", 0, "Allow notifications", "notify") + row("Notifications", 1, "Play sound for alerts", "alert_sound")
    els += row("Display", 0, "Automatic brightness", "auto_bright") + row("Display", 1, "Larger text", "large_text")
    els += row("Privacy", 0, "Share usage data", "share_data") + row("Keyboard", 0, "Correct spelling as I type", "spelling")
    els += row("General", 0, "Start at login", "login")
    return ui(app, els)


@family("settings_app")
def settings_family(r):
    base = {"pane": "General", "notify": True, "alert_sound": True, "auto_bright": True, "large_text": False, "share_data": True, "spelling": True, "login": False}
    s = settings()
    return [
        (s, base, [G("Turn off the sound for alerts.", [{"alert_sound": False}], [("c", "pane:Notifications"), ("c", "sw:alert_sound")], [("c", "pane:Notifications"), ("c", "sw:notify")], may=["pane"]),
                   N("Those pings were driving me crazy.", [("c", "sw:notify")])]),
        (s, base, [G("I want the text to be larger, it's in the display settings I think.", [{"large_text": True}], [("c", "pane:Display"), ("c", "sw:large_text")], [("c", "pane:Display"), ("c", "sw:auto_bright")], may=["pane"])]),
        (s, base, [G("Stop it from sharing my usage data.", [{"share_data": False}], [("c", "pane:Privacy"), ("c", "sw:share_data")], [("c", "pane:Display")], may=["pane"]),
                   G("And make it start when I log in.", [{"login": True}], [("c", "pane:General"), ("c", "sw:login")], [("c", "pane:Keyboard")], may=["pane"])]),
        (s, base, [G("Open the keyboard section.", [{"pane": "Keyboard"}], [("c", "pane:Keyboard")], [("c", "pane:Privacy")]),
                   A("Is the spelling thing on?", r"\b(yes|on)\b", "Yes, it is on.", [("c", "sw:spelling")])]),
    ]


# ---------------------------------------------------------------- photos

def photos():
    """Shape: a grid of pictures with file names, actions in a bar once one is selected."""
    app = "Lightbox"
    act = lambda fact: [["if", ["!", "_sel", ""], [["add", fact, "@_sel"]]]]
    els = bar(app, ("Favorite", act("favorites")), ("Rotate", act("rotated")), ("Share", act("shared")), ("Delete", act("deleted")))
    for i, a in enumerate(["Library", "Favorites", "Goa trip"]):
        els.append(el("Row", a, 90, 100 + 36 * i, 190, 32, f"al:{a}", on=[["set", "album", a]]))
    for i, n in enumerate(["beach.jpg", "dog on sofa.jpg", "receipt.png", "sunset.jpg", "group photo.jpg", "menu card.png"]):
        x, y = 310 + 340 * (i % 3), 110 + 330 * (i // 3)
        els.append(el("Image", n, x, y, 320, 300, f"ph:{n}", on=[["set", "_sel", n]], on2=[["add", "opened", n]]))
    return ui(app, els)


@family("photos")
def photos_family(r):
    base = {"album": "Library", "favorites": [], "rotated": [], "shared": [], "deleted": [], "opened": [], "_sel": ""}
    s = photos()
    return [
        (s, base, [G("Make the sunset one a favourite.", [{"favorites": {"set": ["sunset.jpg"]}}], [("c", "ph:sunset.jpg"), ("c", "bar:Favorite")], [("c", "bar:Favorite"), ("c", "al:Favorites")]),
                   G("And rotate the receipt.", [{"rotated": {"set": ["receipt.png"]}}], [("c", "ph:receipt.png"), ("c", "bar:Rotate")], [("c", "bar:Rotate")])]),
        (s, base, [G("Open the picture of the dog.", [{"opened": {"set": ["dog on sofa.jpg"]}}], [("c2", "ph:dog on sofa.jpg")], [("c2", "ph:beach.jpg")]),
                   N("Look at his face, he's so guilty.", [("c", "al:Goa trip")])]),
        (s, base, [G("Get rid of the menu card photo.", [{"deleted": {"set": ["menu card.png"]}}], [("c", "ph:menu card.png"), ("c", "bar:Delete")], [("c", "ph:beach.jpg"), ("c", "bar:Delete")]),
                   G("Show me the Goa album.", [{"album": "Goa trip"}], [("c", "al:Goa trip")], [("c", "al:Favorites")])]),
    ]


# ---------------------------------------------------------------- a table

def sheet():
    """Shape: a small spreadsheet: cells named by what they hold, a box for the chosen cell."""
    app = "Gridwell"
    els = bar(app, ("Bold", [["if", ["!", "_cell", ""], [["add", "bold", "@_cell"]]]]), ("Sum", [["add", "pressed", "Sum"]]), ("Add row", [["inc", "rows", 1]]))
    els.append(el("TextField", "Cell contents", 120, 100, 700, 32, "box", type="box", replace=True))
    names = [("Rent", "18000"), ("Food", "6500"), ("Travel", "2400"), ("Power", "1900")]
    for i, (k, v) in enumerate(names):
        y = 160 + 40 * i
        els += [el("Cell", k, 120, y, 260, 38, f"c:{k}", on=[["set", "_cell", k]]),
                el("Cell", v, 380, y, 260, 38, f"v:{k}", on=[["set", "_cell", k + " amount"]])]
    return ui(app, els, keys={"return": [["if", ["!", "box", ""], [["add", "written", "{_cell}={box}"], ["set", "box", ""]]]]})


@family("sheet")
def sheet_family(r):
    base = {"rows": 4, "bold": [], "pressed": [], "written": [], "box": "", "_cell": ""}
    s = sheet()
    return [
        (s, base, [A("How much did I spend on food?", r"6,?500", "6500.", [("c", "bar:Sum")]),
                   G("Add another row.", [{"rows": 5}], [("c", "bar:Add row")], [("c", "bar:Sum")])]),
        (s, base, [G("Make the rent one bold.", [{"bold": {"set": [{"re": "^rent"}]}}], [("c", "c:Rent"), ("c", "bar:Bold")], [("c", "c:Food"), ("c", "bar:Bold")]),
                   N("Eighteen thousand, can you imagine?", [("c", "bar:Sum")])]),
        (s, base, [G("Change travel to three thousand.", [{"written": {"set": [{"re": "travel amount=3,?000"}]}}],
                     [("c", "v:Travel"), ("t", "box", "3000"), ("k", "return")], [("c", "v:Food"), ("t", "box", "3000"), ("k", "return")], may=["box"])]),
    ]


# ---------------------------------------------------------------- a video

def video():
    """Shape: a video page: the player's controls with names, comments, a list of others."""
    app = "Google Chrome"
    els = [el("Toolbar", "", 80, 40, 1280, 80, d=1), el("TextField", "Address and search bar", 140, 80, 1000, 30, "addressbar", type="_address", replace=True),
           el("WebArea", "How to fix a squeaky door", 80, 120, 1280, 750, d=1),
           el("Button", "Play", 100, 600, 40, 36, "play", on=[["toggle", "playing"]]),
           el("Slider", "Volume", 160, 606, 100, 24, "vol", v="{level}", slider=["level", 0, 100]),
           el("Button", "Subtitles", 700, 600, 90, 36, "cc", on=[["toggle", "captions"]]),
           el("Button", "Settings", 800, 600, 80, 36, "gear", on=[["toggle", "_gear"]]),
           el("Button", "Full screen", 890, 600, 100, 36, "full", on=[["toggle", "fullscreen"]])]
    for i, q in enumerate(["480p", "720p", "1080p"]):
        els.append(el("MenuItem", q, 800, 480 + 34 * i, 120, 32, f"q:{q}", show=["_gear", True], on=[["set", "quality", q], ["set", "_gear", False]]))
    els += [el("Heading", "How to fix a squeaky door", 100, 650, 700, 30), el("Button", "Like", 100, 700, 80, 34, "like", on=[["toggle", "liked"]]),
            el("Button", "Subscribe", 200, 700, 110, 34, "sub", on=[["toggle", "subscribed"]]), el("StaticText", "12,480 views", 340, 706, 140, 22)]
    for i, n in enumerate(["Oil or wax? A test", "Quiet hinges in 5 minutes", "The door that sang"]):
        els.append(el("Link", n, 1030, 180 + 110 * i, 310, 90, f"v:{n}", on=[["add", "opened", n]]))
    return ui(app, els, title="How to fix a squeaky door", tabs=["How to fix a squeaky door"], cur=0)


@family("video_page")
def video_family(r):
    base = {"playing": False, "captions": False, "fullscreen": False, "quality": "480p", "liked": False, "subscribed": False, "opened": [], "level": 60}
    s = video()
    return [
        (s, base, [G("Turn on the subtitles.", [{"captions": True}], [("c", "cc")], [("c", "full")]),
                   G("And set the quality to ten eighty.", [{"quality": "1080p"}], [("c", "gear"), ("c", "q:1080p")], [("c", "gear"), ("c", "q:720p")])]),
        (s, base, [G("Subscribe to this guy, he's good.", [{"subscribed": True}], [("c", "sub")], [("c", "like")]),
                   N("Subscribe, like, share, they all say the same thing.", [("c", "like")])]),
        (s, base, [G("Open the one about quiet hinges.", [{"opened": {"set": ["Quiet hinges in 5 minutes"]}}], [("c", "v:Quiet hinges in 5 minutes")], [("c", "v:The door that sang")]),
                   A("How many people watched this?", r"12,?480", "12,480.", [("c", "like")])]),
        (s, base, [G("Go full screen.", [{"fullscreen": True}], [("c", "full")], [("c", "cc")])]),
    ]

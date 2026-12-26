"""Requests that need two steps or more on one screen: forms, settings, dialogs, timers. Made for the
question whether a look may name several steps at once.

Two halves with screens and phrasings of their own: the families whose name starts with "steps_a" are for
work, those with "steps_b" are only counted. The last families of each half are the awkward ones: a
correction in the middle, a part that is done already, a control that comes only after the first step, two
controls of one name, and a first step that changes what a second one would have done. All names and
contents are invented.
"""
from wide import el, ui
from wide_families import clock_screen, form, hms, lights
from wide_gen import G, N, family


def panel(app, fields, picks=(), boxes=(), buttons=(), title=None, sheet=None, plain=False, extra=()):
    """A window (or a sheet over one) of named fields, radio rows, checkboxes and buttons.
    fields: (fact, label), picks: (fact, label, options), boxes: (fact, label[, actions]), buttons:
    (label, actions). `plain`: the names of the fields stand beside them, as in many apps."""
    els, m = [], {}
    x, y = 300, 160
    if sheet:
        m = dict(show=["_open", True], m=True)
        els += [el("TextArea", "", 100, 120, 1240, 740, "body", type="body"),
                el("Sheet", sheet, 260, 120, 760, 90 + 48 * (len(fields) + len(picks) + len(boxes) + 1), "sheet", 1,
                   show=["_open", True], modal=True), el("StaticText", sheet, 300, 130, 400, 24, **m)]
    for k, label in fields:
        if plain:
            els += [el("StaticText", label, x, y + 6, 180, 22, **m), el("TextField", "", x + 200, y, 380, 32, f"f:{k}", type=k, replace=True, **m)]
        else:
            els.append(el("TextField", label, x + 200, y, 380, 32, f"f:{k}", type=k, replace=True, **m))
        y += 48
    for k, label, options in picks:
        els.append(el("StaticText", label, x, y + 6, 180, 22, **m))
        for i, o in enumerate(options):
            name, on = o if isinstance(o, tuple) else (o, [])
            els.append(el("RadioButton", name, x + 200 + 130 * i, y, 120, 28, f"o:{name}", on=[["set", k, name], *on], **m) if on else
                       el("RadioButton", name, x + 200 + 130 * i, y, 120, 28, f"o:{name}", on=[["set", k, name]], **m))
        y += 48
    for k, label, *on in boxes:
        els.append(el("Checkbox", label, x + 200, y, 380, 28, f"f:{k}", v="{%s}" % k, on=on[0] if on else [["toggle", k]], **m))
        y += 48
    for i, (label, on) in enumerate(buttons):
        els.append(el("Button", label, x + 200 + 150 * i, y + 4, 140, 34, f"b:{label}", on=on, **m))
    return ui(app, lights(app) + [el("Toolbar", "", 80, 40, 1280, 44, d=1)] + els + list(extra), title=title or app)


def T(k, v):
    return ("t", f"f:{k}", v)


def O(v):
    return ("c", f"o:{v}")


def B(k):
    return ("c", f"b:{k}")


def X(k):
    return ("c", f"f:{k}")


def like(v):
    return {"re": "^" + v.lower().replace(".", r"\.") + "$"}


def one(say, goal, ok, bad, **k):
    return [G(say, goal if isinstance(goal, list) else [goal], ok, bad, kind="task", **k)]


def alone(screen, base, turns):
    """Every request in a session of its own."""
    return [(screen, base, t) for t in turns]


# ---------------------------------------------------------------- the half for work

@family("steps_a_join")
def a_join(r):
    s = panel("Fernwood", [("name", "Full name"), ("city", "City"), ("phone", "Phone")], boxes=[("letters", "Send me letters")],
              buttons=[("Join", [["add", "done", "joined"]]), ("Clear", [["set", "name", ""], ["set", "city", ""], ["set", "phone", ""]])])
    base = {"name": "", "city": "", "phone": "", "letters": False, "done": []}
    j = B("Join")
    return alone(s, base, [
        one("Put Meera Pillai as the full name and Kochi as the city.", {"name": like("Meera Pillai"), "city": like("Kochi")},
            [T("name", "Meera Pillai"), T("city", "Kochi")], [T("name", "Meera Pillai"), T("city", "Kochi"), j]),
        one("Full name Arjun Dasgupta, then join.", {"name": like("Arjun Dasgupta"), "done": ["joined"]},
            [T("name", "Arjun Dasgupta"), j], [j]),
        one("Uh, fill in Leela Thomas, city Pune, and tick the letters thing.",
            {"name": like("Leela Thomas"), "city": like("Pune"), "letters": True},
            [T("name", "Leela Thomas"), T("city", "Pune"), X("letters")], [T("name", "Leela Thomas"), T("city", "Pune"), j]),
        one("My name is Tara Bose and I'm from Shillong, fill that in and join.",
            {"name": like("Tara Bose"), "city": like("Shillong"), "done": ["joined"]},
            [T("name", "Tara Bose"), T("city", "Shillong"), j], [T("name", "Tara Bose"), T("city", "Shillong")]),
        one("City is Mysore, phone is 5550142.", {"city": like("Mysore"), "phone": {"re": r"^555 ?0142$"}},
            [T("city", "Mysore"), T("phone", "5550142")], [T("city", "Mysore"), j]),
        one("Name Omar Sheikh and city Bhopal, but don't join yet.", {"name": like("Omar Sheikh"), "city": like("Bhopal")},
            [T("name", "Omar Sheikh"), T("city", "Bhopal")], [T("name", "Omar Sheikh"), T("city", "Bhopal"), j]),
    ])


@family("steps_a_kettle")
def a_kettle(r):
    s = panel("Brewbox", [("temp", "Temperature"), ("minutes", "Minutes")], picks=[("cup", "Strength", ["Soft", "Medium", "Strong"])],
              boxes=[("beep", "Beep when ready")], buttons=[("Apply", [["add", "done", "{temp}/{minutes}/{cup}"]]), ("Reset", [["set", "temp", "90"]])],
              plain=True)
    base = {"temp": "90", "minutes": "3", "cup": "Medium", "beep": False, "done": []}
    a = B("Apply")
    return alone(s, base, [
        one("Set the temperature to 80 and apply it.", {"temp": "80", "done": ["80/3/Medium"]}, [T("temp", "80"), a], [a]),
        one("Make it four minutes at 85 degrees and apply.", {"temp": "85", "minutes": "4", "done": ["85/4/Medium"]},
            [T("temp", "85"), T("minutes", "4"), a], [T("temp", "4"), T("minutes", "85"), a]),
        one("Choose strong and apply.", {"cup": "Strong", "done": ["90/3/Strong"]}, [O("Strong"), a], [O("Soft"), a]),
        one("Soft, two minutes, and beep when it's ready.", {"cup": "Soft", "minutes": "2", "beep": True},
            [O("Soft"), T("minutes", "2"), X("beep")], [O("Soft"), T("minutes", "2"), a]),
        one("Change minutes to 6 and temperature to 95, I'll apply it myself.", {"temp": "95", "minutes": "6"},
            [T("minutes", "6"), T("temp", "95")], [T("minutes", "6"), T("temp", "95"), a]),
    ])


@family("steps_a_invoice")
def a_invoice(r):
    s = panel("Ledgerbird", [("who", "Customer"), ("amount", "Amount"), ("due", "Due date")], sheet="New invoice",
              buttons=[("Cancel", [["set", "_open", False]]), ("Create", [["add", "done", "{who}/{amount}"], ["set", "_open", False]])])
    base = {"who": "", "amount": "", "due": "", "body": "", "done": [], "_open": True}
    c = B("Create")
    return alone(s, base, [
        one("Invoice for Pinewood Bakery, amount 450, and create it.",
            {"who": like("Pinewood Bakery"), "amount": {"re": "^450"}, "done": {"set": [{"re": "pinewood bakery/450"}]}},
            [T("who", "Pinewood Bakery"), T("amount", "450"), c], [T("who", "Pinewood Bakery"), c]),
        one("Customer is Blue Finch and the amount is 1200.", {"who": like("Blue Finch"), "amount": {"re": "^1,?200"}},
            [T("who", "Blue Finch"), T("amount", "1200")], [T("who", "Blue Finch"), T("amount", "1200"), c]),
        one("Type 300 in the amount and then press create.", {"amount": {"re": "^300"}, "done": {"set": [{"re": "/300"}]}},
            [T("amount", "300"), c], [T("who", "300"), c]),
        one("Put Harbor Print as customer, 75 as amount and Friday as the due date.",
            {"who": like("Harbor Print"), "amount": {"re": "^75"}, "due": like("Friday")},
            [T("who", "Harbor Print"), T("amount", "75"), T("due", "Friday")], [T("who", "Harbor Print"), T("due", "Friday")]),
    ])


@family("steps_a_contact")
def a_contact(r):
    s = panel("Rolodex Two", [("first", "First name"), ("last", "Last name"), ("mail", "Email")], title="New contact",
              buttons=[("Save", [["add", "done", "{first} {last}"]]), ("Discard", [["add", "done", "discarded"]])])
    base = {"first": "", "last": "", "mail": "", "done": []}
    v = B("Save")
    return alone(s, base, [
        one("First name Ilse, last name Brandt, and save.", {"first": like("Ilse"), "last": like("Brandt"), "done": ["Ilse Brandt"]},
            [T("first", "Ilse"), T("last", "Brandt"), v], [T("first", "Brandt"), T("last", "Ilse"), v]),
        one("Last name Okafor, email chidi at example dot org.", {"last": like("Okafor"), "mail": like("chidi@example.org")},
            [T("last", "Okafor"), T("mail", "chidi@example.org")], [T("last", "Okafor"), v]),
        one("Write Noor as the first name and save the contact.", {"first": like("Noor"), "done": {"set": [{"re": "^noor"}]}},
            [T("first", "Noor"), v], [v]),
        one("Email is lena at example dot com and first name is Lena, then save it.",
            {"mail": like("lena@example.com"), "first": like("Lena"), "done": {"set": [{"re": "^lena"}]}},
            [T("mail", "lena@example.com"), T("first", "Lena"), v], [T("first", "Lena"), v]),
    ])


@family("steps_a_timer")
def a_timer(r):
    base = {"_tab": "Timers", "timers": [], "alarms": [], "cities": [], "_h": "", "_m": "", "_s": "", "_name": ""}
    go = ("c", "start")
    m = lambda n: ("t", "timer:m", str(n))
    return alone(clock_screen(), base, [
        one("Ten minutes, and start it.", hms(0, 10), [m(10), go], [m(1), go]),
        one("Do one hour twenty minutes and start.", hms(1, 20), [("t", "timer:h", "1"), m(20), go], [m(20), go]),
        one("A fifteen minute timer called bread.", dict(hms(0, 15), timer_names={"set": [{"re": "bread"}]}),
            [m(15), ("t", "timer:name", "bread"), go], [m(15), go]),
        one("Forty five seconds please, start.", hms(0, 0, 45), [("t", "timer:s", "45"), go], [m(45), go]),
    ])


@family("steps_a_booking")
def a_booking(r):
    s = form("Boat trip", [("who", "Passenger"), ("seats", "Seats")], [("day", "Day", ["Friday", "Saturday", "Sunday"])],
             [("lunch", "Add lunch")], button="Book")
    base = {"who": "", "seats": "", "day": "Friday", "lunch": False, "submitted": [], "_menu": ""}
    send = ("c", "submit")
    day = lambda d: [("c", "f:day"), ("c", f"o:{d}")]
    return alone(s, base, [
        one("Passenger Anouk Visser, two seats, and book it.",
            {"who": like("Anouk Visser"), "seats": {"re": "^(2|two)$"}, "submitted": ["Boat trip"]},
            [T("who", "Anouk Visser"), T("seats", "2"), send], [T("who", "Anouk Visser"), send]),
        one("Pick Sunday and add lunch.", {"day": "Sunday", "lunch": True}, [*day("Sunday"), X("lunch")], [*day("Sunday"), send]),
        one("Three seats on Saturday, then book.", {"seats": {"re": "^(3|three)$"}, "day": "Saturday", "submitted": ["Boat trip"]},
            [T("seats", "3"), *day("Saturday"), send], [T("seats", "3"), send]),
        one("Fill in Paul Remy with 4 seats and lunch, don't book it yet.",
            {"who": like("Paul Remy"), "seats": {"re": "^(4|four)$"}, "lunch": True},
            [T("who", "Paul Remy"), T("seats", "4"), X("lunch")], [T("who", "Paul Remy"), T("seats", "4"), X("lunch"), send]),
    ])


@family("steps_a_rename")
def a_rename(r):
    s = panel("Shelf", [("new", "New name")], sheet="Rename folder", boxes=[("keep", "Keep a copy")],
              buttons=[("Cancel", [["set", "_open", False]]), ("Rename", [["add", "done", "{new}"], ["set", "_open", False]])])
    base = {"new": "Untitled", "keep": False, "body": "", "done": [], "_open": True}
    return alone(s, base, [
        one("Call it Autumn Photos and rename it.", {"new": like("Autumn Photos"), "done": {"set": [like("Autumn Photos")]}},
            [T("new", "Autumn Photos"), B("Rename")], [B("Rename")]),
        one("New name is Receipts, keep a copy, and rename.", {"new": like("Receipts"), "keep": True, "done": {"set": [like("Receipts")]}},
            [T("new", "Receipts"), X("keep"), B("Rename")], [T("new", "Receipts"), B("Rename")]),
        one("Type Old Drafts there and tick keep a copy, that's all.", {"new": like("Old Drafts"), "keep": True},
            [T("new", "Old Drafts"), X("keep")], [T("new", "Old Drafts"), X("keep"), B("Rename")]),
        [N("I never know what to call these folders.", [B("Rename")]),
         *one("Okay, make it Misc and hit rename.", {"new": like("Misc"), "done": {"set": [like("Misc")]}},
              [T("new", "Misc"), B("Rename")], [B("Cancel")])],
    ])


def alarm_sheet(app, title, days, save, name="Label"):
    """An alarm editor in which choosing days ticks "Repeat" by itself: a second click on it would undo it."""
    return panel(app, [("at", "Time"), ("label", name)], picks=[("days", "Days", [(d, [["set", "repeat", True]]) for d in days])],
                 boxes=[("repeat", "Repeat"), ("snooze", "Snooze")], sheet=title,
                 buttons=[("Cancel", [["set", "_open", False]]), (save, [["add", "done", "{at}/{label}/{days}/{repeat}"], ["set", "_open", False]])])


@family("steps_a_alarm")
def a_alarm(r):
    s = alarm_sheet("Rooster", "New alarm", ["Once", "Weekdays", "Weekends"], "Save")
    base = {"at": "", "label": "Alarm", "days": "Once", "repeat": False, "snooze": True, "body": "", "done": [], "_open": True}
    v = B("Save")
    return alone(s, base, [
        one("Set it for seven thirty, call it gym, and repeat it on weekdays.",
            [{"at": {"re": r"0?7[:.]30"}, "label": like("gym"), "days": "Weekdays", "repeat": True},
             {"at": {"re": r"0?7[:.]30"}, "label": like("gym"), "days": "Weekdays", "repeat": True, "done": {"set": [{"re": "gym/weekdays/true"}]}}],
            [T("at", "7:30"), T("label", "gym"), O("Weekdays"), v], [T("at", "7:30"), T("label", "gym"), O("Weekdays"), X("repeat"), v]),
        one("Weekends at nine, make it repeat, no snooze, and save.",
            {"at": {"re": r"0?9"}, "days": "Weekends", "repeat": True, "snooze": False, "done": {"set": [{"re": "weekends/true"}]}},
            [T("at", "9:00"), O("Weekends"), X("snooze"), v], [T("at", "9:00"), O("Weekends"), X("repeat"), X("snooze"), v]),
        one("Six o'clock, no wait, six fifteen, label it run, and save it.",
            {"at": {"re": r"0?6[:.]15"}, "label": like("run"), "done": {"set": [{"re": r"6[:.]15.*run"}]}},
            [T("at", "6:15"), T("label", "run"), v], [T("at", "6:00"), T("label", "run"), v]),
    ])


@family("steps_a_wizard")
def a_wizard(r):
    """Next stays where it is and means something else on each page; the last page has Finish."""
    page = lambda n: ["_page", n]
    els = [el("StaticText", "Step 1: who", 300, 110, 300, 24, show=page(1)), el("TextField", "Your name", 500, 160, 380, 32, "f:who", type="who", replace=True, show=page(1)),
           el("StaticText", "Step 2: where", 300, 110, 300, 24, show=page(2)), el("TextField", "Village", 500, 160, 380, 32, "f:place", type="place", replace=True, show=page(2)),
           el("StaticText", "Step 3: check", 300, 110, 300, 24, show=page(3)), el("StaticText", "{who}, {place}", 300, 170, 400, 24, show=page(3)),
           el("Button", "Next", 650, 400, 140, 34, "n1", show=page(1), on=[["set", "_page", 2]]),
           el("Button", "Next", 650, 400, 140, 34, "n2", show=page(2), on=[["set", "_page", 3], ["if", ["place", ""], [["add", "done", "skipped village"]]]]),
           el("Button", "Finish", 650, 400, 140, 34, "fin", show=page(3), on=[["add", "done", "{who}/{place}"]])]
    s = ui("Hamlet", lights("Hamlet") + els, title="Set up Hamlet")
    base = {"who": "", "place": "", "done": [], "_page": 1}
    w, p, n1, n2, fin = (lambda v: T("who", v)), (lambda v: T("place", v)), ("c", "n1"), ("c", "n2"), ("c", "fin")
    return alone(s, base, [
        one("Name Greta Lind, village Birkholm, and finish the setup.",
            {"who": like("Greta Lind"), "place": like("Birkholm"), "done": {"set": [{"re": "greta lind/birkholm"}]}},
            [w("Greta Lind"), n1, p("Birkholm"), n2, fin], [w("Greta Lind"), n1, n2, fin]),
        one("Enter Hugo as my name and go to the next step.", {"who": like("Hugo")}, [w("Hugo"), n1], [w("Hugo"), n1, n2]),
    ])


@family("steps_a_twins")
def a_twins(r):
    """Two addresses with the same names of fields."""
    els = [el("Heading", "Home address", 200, 120, 300, 26), el("TextField", "Street", 200, 160, 300, 32, "f:hs", type="home_street", replace=True),
           el("TextField", "Town", 200, 210, 300, 32, "f:ht", type="home_town", replace=True),
           el("Heading", "Work address", 760, 120, 300, 26), el("TextField", "Street", 760, 160, 300, 32, "f:ws", type="work_street", replace=True),
           el("TextField", "Town", 760, 210, 300, 32, "f:wt", type="work_town", replace=True),
           el("Button", "Save", 200, 300, 120, 34, "save", on=[["add", "done", "saved"]])]
    s = ui("Addressbook", lights("Addressbook") + els)
    base = {"home_street": "", "home_town": "", "work_street": "", "work_town": "", "done": []}
    return alone(s, base, [
        one("Home street is Elm Lane, home town is Dunmere, and save.", {"home_street": like("Elm Lane"), "home_town": like("Dunmere"), "done": ["saved"]},
            [T("hs", "Elm Lane"), T("ht", "Dunmere"), ("c", "save")], [T("ws", "Elm Lane"), T("wt", "Dunmere"), ("c", "save")]),
        one("For work put Quay Road in the street and Osterby in the town.", {"work_street": like("Quay Road"), "work_town": like("Osterby")},
            [T("ws", "Quay Road"), T("wt", "Osterby")], [T("hs", "Quay Road"), T("ht", "Osterby")]),
    ])


@family("steps_a_done")
def a_done(r):
    """A part is done already, and a control that comes only after the first step."""
    more = [el("TextField", "Coupon code", 500, 420, 300, 32, "f:code", type="code", replace=True, show=["coupon", True]),
            el("Button", "Use code", 820, 420, 120, 32, "use", show=["coupon", True], on=[["add", "done", "code {code}"]])]
    s = panel("Basket", [("name", "Name"), ("note", "Note")], boxes=[("gift", "Wrap as a gift"), ("coupon", "I have a coupon")],
              buttons=[("Order", [["add", "done", "ordered"]])], extra=more)
    base = {"name": "Ines Falk", "note": "", "gift": True, "coupon": False, "code": "", "done": []}
    return alone(s, base, [
        one("Wrap it as a gift, note happy birthday, and order.", {"gift": True, "note": like("happy birthday"), "done": ["ordered"]},
            [T("note", "happy birthday"), B("Order")], [X("gift"), T("note", "happy birthday"), B("Order")]),
        one("I have a coupon, the code is PLUM20, use it.", {"coupon": True, "code": like("plum ?20"), "done": {"set": [{"re": "code plum ?20"}]}},
            [X("coupon"), T("code", "PLUM20"), ("c", "use")], [X("coupon"), B("Order")]),
        one("Name Ines Falk, note leave it at the door, no actually ring the bell.", {"note": {"re": "^ring the bell"}},
            [T("note", "ring the bell")], [T("note", "leave it at the door")]),
    ])


# ---------------------------------------------------------------- the half that is only counted

@family("steps_b_library")
def b_library(r):
    s = form("Library card", [("reader", "Reader"), ("street", "Street"), ("born", "Year of birth")],
             [("branch", "Branch", ["North", "Harbour", "Old Town"])], [("news", "Monthly news")], button="Request card")
    base = {"reader": "", "street": "", "born": "", "branch": "North", "news": False, "submitted": [], "_menu": ""}
    send = ("c", "submit")
    br = lambda d: [("c", "f:branch"), ("c", f"o:{d}")]
    return alone(s, base, [
        one("The reader is Sunita Rane and she lives on Lime Street.", {"reader": like("Sunita Rane"), "street": like("Lime Street")},
            [T("reader", "Sunita Rane"), T("street", "Lime Street")], [T("reader", "Sunita Rane"), T("street", "Lime Street"), send]),
        one("Enter Jonas Weber, born 1988, and request the card.",
            {"reader": like("Jonas Weber"), "born": "1988", "submitted": ["Library card"]},
            [T("reader", "Jonas Weber"), T("born", "1988"), send], [T("reader", "Jonas Weber"), send]),
        one("Harbour branch please, and tick the monthly news.", {"branch": "Harbour", "news": True},
            [*br("Harbour"), X("news")], [*br("Harbour"), send]),
        one("Year of birth 1975 and the Old Town branch, then send the request.",
            {"born": "1975", "branch": "Old Town", "submitted": ["Library card"]},
            [T("born", "1975"), *br("Old Town"), send], [T("born", "1975"), send]),
        one("Reader Mina Park, street Canal Road, year 2001.",
            {"reader": like("Mina Park"), "street": like("Canal Road"), "born": "2001"},
            [T("reader", "Mina Park"), T("street", "Canal Road"), T("born", "2001")], [T("reader", "Mina Park"), send]),
    ])


@family("steps_b_greenhouse")
def b_greenhouse(r):
    s = panel("Glasshouse", [("humid", "Humidity"), ("hours", "Light hours")], picks=[("fan", "Fan", ["Off", "Slow", "Fast"])],
              boxes=[("night", "Night mode")], buttons=[("Revert", [["set", "humid", "50"]]), ("Set", [["add", "done", "{humid}/{hours}/{fan}"]])])
    base = {"humid": "50", "hours": "8", "fan": "Off", "night": False, "done": []}
    a = B("Set")
    return alone(s, base, [
        one("Humidity 65, then hit set.", {"humid": {"re": "^65"}, "done": {"set": [{"re": "^65"}]}}, [T("humid", "65"), a], [a]),
        one("Twelve hours of light and the fan on slow.", {"hours": {"re": "^(12|twelve)$"}, "fan": "Slow"},
            [T("hours", "12"), O("Slow")], [T("hours", "12"), O("Slow"), a]),
        one("Turn the fan to fast and set it.", {"fan": "Fast", "done": ["50/8/Fast"]}, [O("Fast"), a], [O("Slow"), a]),
        one("I want 40 humidity, 10 light hours, and press set.", {"humid": {"re": "^40"}, "hours": "10", "done": {"set": [{"re": "^40.?/10"}]}},
            [T("humid", "40"), T("hours", "10"), a], [T("humid", "10"), T("hours", "40"), a]),
        one("Night mode on, fan off, humidity 55, nothing else.", {"night": True, "humid": {"re": "^55"}},
            [X("night"), T("humid", "55")], [X("night"), T("humid", "55"), a]),
    ])


@family("steps_b_task")
def b_task(r):
    s = panel("Plan Heron", [("what", "Task"), ("owner", "Owner")], picks=[("prio", "Priority", ["Low", "Normal", "High"])], sheet="Add a task",
              plain=True, buttons=[("Not now", [["set", "_open", False]]), ("Add", [["add", "done", "{what}/{owner}/{prio}"], ["set", "_open", False]])])
    base = {"what": "", "owner": "", "prio": "Normal", "body": "", "done": [], "_open": True}
    a = B("Add")
    return alone(s, base, [
        one("Task is water the ferns, owner is Priyam, add it.",
            {"what": like("water the ferns"), "owner": like("Priyam"), "done": {"set": [{"re": "water the ferns/priyam"}]}},
            [T("what", "water the ferns"), T("owner", "Priyam"), a], [T("what", "water the ferns"), a]),
        one("High priority, and the owner is Kabir.", {"prio": "High", "owner": like("Kabir")},
            [O("High"), T("owner", "Kabir")], [O("High"), T("owner", "Kabir"), a]),
        one("Write book the hall as the task and add it with high priority.",
            {"what": like("book the hall"), "prio": "High", "done": {"set": [{"re": "book the hall/.*/high"}]}},
            [T("what", "book the hall"), O("High"), a], [T("what", "book the hall"), a]),
        one("Put buy stamps in there and press add.", {"what": like("buy stamps"), "done": {"set": [{"re": "buy stamps"}]}},
            [T("what", "buy stamps"), a], [B("Not now")]),
    ])


@family("steps_b_guest")
def b_guest(r):
    s = panel("Tablecloth", [("guest", "Guest"), ("table", "Table number")], boxes=[("veg", "Vegetarian")], title="Seating",
              buttons=[("Add guest", [["add", "done", "{guest}@{table}"]])], plain=True)
    base = {"guest": "", "table": "", "veg": False, "done": []}
    a = B("Add guest")
    return alone(s, base, [
        one("Seat Rohini Nair at table 7 and add her.",
            {"guest": like("Rohini Nair"), "table": "7", "done": {"set": [{"re": "rohini nair@7"}]}},
            [T("guest", "Rohini Nair"), T("table", "7"), a], [T("guest", "Rohini Nair"), a]),
        one("Guest is Felix Moreau, he's vegetarian, add him.", {"guest": like("Felix Moreau"), "veg": True, "done": {"set": [{"re": "felix moreau"}]}},
            [T("guest", "Felix Moreau"), X("veg"), a], [T("guest", "Felix Moreau"), a]),
        one("Table number 3, vegetarian.", {"table": "3", "veg": True}, [T("table", "3"), X("veg")], [T("table", "3"), a]),
        one("Type Salma Idris and table 12 but wait with adding.", {"guest": like("Salma Idris"), "table": "12"},
            [T("guest", "Salma Idris"), T("table", "12")], [T("guest", "Salma Idris"), T("table", "12"), a]),
    ])


@family("steps_b_print")
def b_print(r):
    s = panel("Tidewriter", [("copies", "Copies"), ("pages", "Pages")], boxes=[("both", "Both sides"), ("gray", "Black and white")], sheet="Print",
              buttons=[("Cancel", [["set", "_open", False]]), ("Print", [["add", "done", "{copies}/{pages}"], ["set", "_open", False]])])
    base = {"copies": "1", "pages": "All", "both": False, "gray": False, "body": "", "done": [], "_open": True}
    p = B("Print")
    return alone(s, base, [
        one("Three copies, both sides, and print.", {"copies": {"re": "^(3|three)$"}, "both": True, "done": {"set": [{"re": "^(3|three)/"}]}},
            [T("copies", "3"), X("both"), p], [T("copies", "3"), p]),
        one("Print two copies in black and white.", {"copies": {"re": "^(2|two)$"}, "gray": True, "done": {"set": [{"re": "^(2|two)/"}]}},
            [T("copies", "2"), X("gray"), p], [p]),
        one("Change pages to 4-6 and make it both sides, I'll print later.", {"pages": {"re": r"4 ?(-|to) ?6"}, "both": True},
            [T("pages", "4-6"), X("both")], [T("pages", "4-6"), X("both"), p]),
        one("Pages 2-5 and print it.", {"pages": {"re": r"2 ?(-|to) ?5"}, "done": {"set": [{"re": r"2 ?(-|to) ?5"}]}},
            [T("pages", "2-5"), p], [p]),
    ])


@family("steps_b_clock")
def b_clock(r):
    base = {"_tab": "Alarms", "timers": [], "alarms": [], "cities": [], "_h": "", "_m": "", "_s": "", "_name": "", "_newalarm": True, "_at": ""}
    at, save = (lambda t: ("t", "alarm:time", t)), ("c", "alarm:save")
    tm = dict(base, _tab="Timers", _newalarm=False)
    go, m = ("c", "start"), (lambda n: ("t", "timer:m", str(n)))
    s = clock_screen()
    return [(s, base, one("Six fifteen, and save it.", {"alarms": {"set": [{"re": r"0?6[:.]15"}]}}, [at("06:15"), save], [at("07:15"), save])),
            (s, base, one("Put 5:40 as the time and save.", {"alarms": {"set": [{"re": r"0?5[:.]40"}]}}, [at("5:40"), save], [save])),
            (s, tm, one("Eight minutes, name it eggs, go.", dict(hms(0, 8), timer_names={"set": [{"re": "eggs"}]}),
                        [m(8), ("t", "timer:name", "eggs"), go], [m(8), go])),
            (s, tm, one("Two hours and start it.", hms(2, 0), [("t", "timer:h", "2"), go], [m(2), go]))]


@family("steps_b_profile")
def b_profile(r):
    s = panel("Mosaic Notes", [("shown", "Display name"), ("status", "Status")], picks=[("theme", "Theme", ["Light", "Sepia", "Dusk"])], title="Profile",
              buttons=[("Update", [["add", "done", "{shown}/{status}/{theme}"]]), ("Sign out", [["add", "done", "signed out"]])])
    base = {"shown": "guest41", "status": "", "theme": "Light", "done": []}
    u = B("Update")
    return alone(s, base, [
        one("Change the display name to Marigold and update.", {"shown": like("Marigold"), "done": {"set": [{"re": "^marigold/"}]}},
            [T("shown", "Marigold"), u], [u]),
        one("Status is on holiday, theme sepia, and update it.",
            {"status": like("on holiday"), "theme": "Sepia", "done": {"set": [{"re": "on holiday/sepia"}]}},
            [T("status", "on holiday"), O("Sepia"), u], [T("status", "on holiday"), u]),
        one("Dusk theme and write reading in the status.", {"theme": "Dusk", "status": like("reading")},
            [O("Dusk"), T("status", "reading")], [O("Dusk"), T("status", "reading"), u]),
        one("Name Bluebell, status busy, theme dusk, then update.",
            {"shown": like("Bluebell"), "status": like("busy"), "theme": "Dusk", "done": {"set": [{"re": "bluebell/busy/dusk"}]}},
            [T("shown", "Bluebell"), T("status", "busy"), O("Dusk"), u], [T("shown", "Bluebell"), u]),
    ])


@family("steps_b_reminder")
def b_reminder(r):
    s = alarm_sheet("Nudge", "Reminder", ["Today", "Daily", "Weekly"], "Done", name="Text")
    base = {"at": "", "label": "", "days": "Today", "repeat": False, "snooze": False, "body": "", "done": [], "_open": True}
    v = B("Done")
    return alone(s, base, [
        one("Remind me at eight fifteen to take the pills, daily, with repeat on, then done.",
            {"at": {"re": r"0?8[:.]15"}, "label": {"re": "take (the|my) pills"}, "days": "Daily", "repeat": True, "done": {"set": [{"re": "daily/true"}]}},
            [T("at", "8:15"), T("label", "take the pills"), O("Daily"), v], [T("at", "8:15"), T("label", "take the pills"), O("Daily"), X("repeat"), v]),
        one("Text pay the rent, uh sorry, pay the electrician, weekly.", {"label": {"re": "^pay the electrician"}, "days": "Weekly", "repeat": True},
            [T("label", "pay the electrician"), O("Weekly")], [T("label", "pay the rent"), O("Weekly")]),
        one("Weekly and repeating at ten, press done.",
            {"days": "Weekly", "repeat": True, "at": {"re": "^10"}, "done": {"set": [{"re": "weekly/true"}]}},
            [O("Weekly"), T("at", "10:00"), v], [O("Weekly"), X("repeat"), T("at", "10:00"), v]),
    ])


@family("steps_b_pages")
def b_pages(r):
    """Continue stays where it is while the page changes under it."""
    page = lambda n: ["_page", n]
    els = [el("StaticText", "Parcel, 1 of 2", 300, 110, 300, 24, show=page(1)), el("TextField", "Send to", 500, 160, 380, 32, "f:to", type="to", replace=True, show=page(1)),
           el("StaticText", "Parcel, 2 of 2", 300, 110, 300, 24, show=page(2)), el("TextField", "Weight in kg", 500, 160, 380, 32, "f:kg", type="kg", replace=True, show=page(2)),
           el("Button", "Continue", 650, 400, 140, 34, "n1", show=page(1), on=[["set", "_page", 2]]),
           el("Button", "Continue", 650, 400, 140, 34, "n2", show=page(2), on=[["add", "done", "{to}/{kg}"], ["set", "_page", 3]]),
           el("StaticText", "Your parcel is on its way.", 300, 170, 400, 24, show=page(3))]
    s = ui("Pigeonhole", lights("Pigeonhole") + els)
    base = {"to": "", "kg": "", "done": [], "_page": 1}
    n1, n2 = ("c", "n1"), ("c", "n2")
    return alone(s, base, [
        one("Send it to Bela Kovacs, it weighs 3 kilos, and send it off.", {"to": like("Bela Kovacs"), "kg": {"re": "^3"}, "done": {"set": [{"re": "bela kovacs/3"}]}},
            [T("to", "Bela Kovacs"), n1, T("kg", "3"), n2], [T("to", "Bela Kovacs"), n1, n2]),
        one("Write Dora Klein as the receiver and continue.", {"to": like("Dora Klein")}, [T("to", "Dora Klein"), n1], [T("to", "Dora Klein"), n1, n2]),
    ])


@family("steps_b_both")
def b_both(r):
    """Two parts of one screen with the same names, one of them filled in already."""
    els = [el("Heading", "Outward", 200, 120, 300, 26), el("TextField", "From", 200, 160, 300, 32, "f:of", type="out_from", replace=True),
           el("TextField", "Date", 200, 210, 300, 32, "f:od", type="out_date", replace=True),
           el("Heading", "Return", 760, 120, 300, 26), el("TextField", "From", 760, 160, 300, 32, "f:rf", type="back_from", replace=True),
           el("TextField", "Date", 760, 210, 300, 32, "f:rd", type="back_date", replace=True),
           el("Checkbox", "Window seat", 200, 260, 300, 28, "f:win", v="{win}", on=[["toggle", "win"]]),
           el("Button", "Search trips", 200, 320, 140, 34, "go", on=[["add", "done", "searched"]])]
    s = ui("Railcart", lights("Railcart") + els)
    base = {"out_from": "Tarn", "out_date": "", "back_from": "", "back_date": "", "win": True, "done": []}
    return alone(s, base, [
        one("Outward date 4 May, return date 9 May, and search.", {"out_date": {"re": "4.*may|may.*4"}, "back_date": {"re": "9.*may|may.*9"}, "done": ["searched"]},
            [T("od", "4 May"), T("rd", "9 May"), ("c", "go")], [T("od", "9 May"), T("rd", "4 May"), ("c", "go")]),
        one("Outward from Tarn, return from Velde, window seat.", {"back_from": like("Velde")}, [T("rf", "Velde")], [T("rf", "Velde"), X("win")]),
        one("The return is from Lomm, no sorry, from Esk, then search.", {"back_from": like("Esk"), "done": ["searched"]},
            [T("rf", "Esk"), ("c", "go")], [T("rf", "Lomm"), ("c", "go")]),
    ])

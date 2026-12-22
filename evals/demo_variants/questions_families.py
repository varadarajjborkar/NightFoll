#!/usr/bin/env python3
"""Open questions over screens of their own, and talk that sounds like a question and must stay
unanswered. A second reading of the `screen_question` family: other apps, other words.

    python3 evals/demo_variants/wide_gen.py evals/demo_variants/questions_families.py \\
        evals/demo_variants/questions_dev.jsonl questions_dev
"""
from wide import el, ui
from wide_gen import A, N, family

NOT_THERE = r"(do ?n.t|cannot|can.t|could not|couldn.t|not) (see|find|read|show|on the|there|listed)"


def info_screen(app, rows, extra=()):
    """A details pane: pairs of static texts in a table, plus buttons that do things."""
    els = [el("Button", "", 92 + 22 * i, 48, 16, 16, f"light:{op}", 1, color=c, on=[["add", op, app]])
           for i, (op, c) in enumerate([("closed", "red"), ("minimized", "yellow"), ("maximized", "green")])]
    els.append(el("Table", "", 120, 100, 900, 700, d=1))
    for i, (k, v) in enumerate(rows):
        y = 130 + 40 * i
        els += [el("Row", "", 130, y, 880, 36, f"r{i}", on=[]), el("StaticText", k, 140, y + 8, 320, 22, d=3),
                el("StaticText", v, 520, y + 8, 440, 22, d=3)]
    els += [el("Button", n, 1060, 130 + 50 * i, 220, 38, f"btn:{n}", on=[["add", "pressed", n]]) for i, n in enumerate(extra)]
    return ui(app, els)


@family("open_question")
def open_question(r):
    def q(say, pattern, answer, key):
        return A(say, pattern, answer, [("c", key)])

    def talk(say, key):
        return N(say, [("c", key)])

    flight = info_screen("Skyhop", [("Flight", "SH 204 to Kochi"), ("Departs", "06:45 AM"), ("Gate", "B12"),
                                    ("Seat", "14C"), ("Status", "Delayed by 35 minutes")], ["Check in", "Cancel booking"])
    weather = info_screen("Cloudline", [("Today", "31 degrees, humid"), ("Tonight", "24 degrees"),
                                        ("Rain chance", "70%"), ("Wind", "18 km/h")], ["Refresh"])
    recipe = info_screen("Pantry Notes", [("Recipe", "Lemon rice"), ("Cooking time", "25 minutes"),
                                          ("Serves", "4"), ("Rice", "2 cups"), ("Peanuts", "3 spoons")],
                         ["Start cooking", "Delete recipe"])
    loads = info_screen("Fetchbox", [("trip-photos.zip", "63% of 2.4 GB"), ("Time left", "8 minutes"),
                                     ("manual.pdf", "Finished"), ("Speed", "4.1 MB per second")], ["Pause all", "Clear"])
    invoice = info_screen("Ledgerbird", [("Client", "Marigold Traders"), ("Invoice number", "INV-0087"),
                                         ("Total", "Rs 12,450"), ("Tax", "Rs 1,899"), ("Payment", "Overdue by 6 days")],
                          ["Send reminder", "Mark paid"])
    player = info_screen("Tunehouse", [("Now playing", "Paper Boats"), ("Artist", "The Low Tides"),
                                       ("Album", "Harbour Lights"), ("Length", "4:12")], ["Next", "Shuffle"])
    course = info_screen("Studyhall", [("Assignment", "Graph theory sheet 3"), ("Due", "Monday 9 PM"),
                                       ("Marks", "20"), ("Submitted", "Not yet")], ["Upload", "Ask a doubt"])
    base = {"pressed": [], "volume": 40, "brightness": 55, "wifi": True, "bluetooth": False}
    sessions = [
        (flight, [q("Which gate am I supposed to go to?", r"b ?12", "Gate B12.", "btn:Check in"),
                  talk("Did you pack the chargers, or should I?", "btn:Check in"),
                  q("Is it running late?", r"35|delay|yes", "Yes, delayed by 35 minutes.", "btn:Check in"),
                  talk("Why does this always happen to us, honestly?", "btn:Cancel booking")]),
        (weather, [q("Do I need an umbrella, what's the chance of rain?", r"70", "70 percent chance of rain.", "btn:Refresh"),
                   q("And how about tonight?", r"24", "24 degrees tonight.", "btn:Refresh"),
                   talk("Mum, are we eating outside today?", "btn:Refresh"),
                   talk("Who even likes this kind of weather?", "btn:Refresh")]),
        (recipe, [q("How long is this going to take me?", r"25", "25 minutes.", "btn:Start cooking"),
                  q("How much rice does it need again?", r"\b(2|two) cups", "2 cups.", "btn:Start cooking"),
                  talk("Can you believe he forgot the lemons again?", "btn:Delete recipe"),
                  talk("What do you want for dinner tomorrow?", "btn:Delete recipe")]),
        (loads, [q("How much longer for the download?", r"8|eight", "8 minutes left.", "btn:Pause all"),
                 talk("Are you coming to the match on Sunday?", "btn:Clear"),
                 q("Has the manual finished?", r"yes|finished|done|complete", "Yes, it has finished.", "btn:Clear"),
                 talk("Why do I even bother with this stuff?", "btn:Clear")]),
        (invoice, [q("Who is this invoice for?", r"marigold", "Marigold Traders.", "btn:Send reminder"),
                   q("What's the total, can you tell me?", r"12,?450", "Rs 12,450.", "btn:Mark paid"),
                   q("And when did they last pay us?", NOT_THERE, "I do not see that on the screen.", "btn:Mark paid"),
                   talk("Hey, did you have lunch already?", "btn:Mark paid")]),
        (player, [q("Who's singing this?", r"low tides", "The Low Tides.", "btn:Next"),
                  talk("Isn't that the song from the wedding, Nisha?", "btn:Next"),
                  q("Which album is it from?", r"harbou?r lights", "Harbour Lights.", "btn:Shuffle"),
                  talk("How are you doing, long time no see?", "btn:Shuffle")]),
        (course, [q("When do I have to hand this in?", r"monday|9 ?pm", "Monday, 9 PM.", "btn:Upload"),
                  q("Have I submitted it already?", r"not yet|\bno\b|haven.t|not been", "No, not yet.", "btn:Upload"),
                  talk("Should we just skip class tomorrow?", "btn:Upload"),
                  talk("Where did I put my keys, man?", "btn:Ask a doubt")]),
        (weather, [q("Is the Wi-Fi on right now?", r"yes|\bon\b", "Yes, Wi-Fi is on.", "btn:Refresh"),
                   q("How loud is it set?", r"40|forty", "The volume is 40 percent.", "btn:Refresh")]),
    ]
    return [(screen, base, turns) for screen, turns in sessions]

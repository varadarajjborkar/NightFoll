#!/usr/bin/env python3
"""Generate the multi-step task cases: templates x paraphrases x perturbations x machine behaviours.

    python3 evals/tasks/make_cases.py [--n 700] [--seed 20261221] [--out evals/tasks/cases.jsonl]

One JSON line per case; `cargo run -p nf-chains --example task_eval` runs them over the mock world
(see report.py). Everything is generated from word pools, so no case is a copy of a demo log.

Fields: id, template, tag (machine behaviour), pert (perturbations), utterance, world (platform,
contacts, pages), faults [{step, fault, attempts}], mid [{at, say}] (spoken while the task runs),
queued [{utterance, expect, expect_steps}], expect / forbid (facts the mock world must / must not
hold at the end), expect_steps, expected_end {kind, at, why}.
"""
import argparse
import json
import pathlib
import random

HERE = pathlib.Path(__file__).resolve().parent

# platform -> (spoken editor, actual app)
EDITORS = {
    "mac": [("TextEdit", "TextEdit"), ("Notes", "Notes"), ("Notepad", "TextEdit")],
    "win": [("Notepad", "Notepad")],
}
BROWSERS = {
    "mac": [("Safari", "Safari"), ("Chrome", "Google Chrome"), ("Comet", "Comet")],
    "win": [("Edge", "Microsoft Edge"), ("Chrome", "Google Chrome")],
}
TEXTS = [
    "buy milk and eggs", "call the bank at five", "meeting notes for monday", "water the plants",
    "the quarterly numbers look good", "pick up the parcel tomorrow", "ideas for the demo",
    "dinner at seven with the team", "renew the library card", "draft the project summary",
    "book train tickets", "lunch with priya on friday",
]
# content that holds a command verb: ambiguous on purpose (reported apart)
VERB_TEXTS = ["call mom and send flowers", "open the window and close the door", "play chess and save the game"]
QUERIES = ["open router", "ai news", "rust language", "pune weather", "python tutorials", "mac mini review",
           "electric cars", "cricket scores", "linux kernel", "cheap flights"]
SITES = ["open router", "anthropic", "groq", "together ai", "mistral"]
MESSAGES = ["hi", "see you at five", "on my way", "happy birthday", "call me when free", "thanks a lot"]
ROSTER = ["Mom", "Aaryan Bains", "Pranit Shetty", "Prajwal Rao", "Pratik Jain", "Work Group", "Nisha Verma", "Dev Kapoor"]
ROSTER_DUP = ROSTER + ["Aryan Sinha"]
FILLERS = ["", "", "", "uh ", "um, ", "okay so ", "could you please ", "hey ", "so ", "uh could you "]
OPEN = ["open {a}", "launch {a}", "start {a}", "open up {a}", "go to {a}"]
TYPE = ["type {t}", "write {t}", "enter {t}", "type this {t}"]
SAVE = ["save it", "save the note", "save that", "save the file", "save the document"]
CLOSE = ["close it", "close that window", "close the note", "close that"]
SELECT_FIRST = ["select the first option", "choose the first option", "pick the first result", "click the first option"]
SELECT_SECOND = ["select the second result", "pick the second result", "choose the second result"]
KEEP = ["just keep it ready", "and keep it ready", "leave it there", "keep it ready"]
COLLECT = ["collect its pricing", "grab the pricing", "copy the pricing", "get the prices"]
WRITE_IT = ["write it on my {d}", "paste it in {d}", "type it into my {d}", "write it down in my {d}"]
SEARCH = ["search {q}", "search for {q}", "look up {q}", "google {q}"]
SEND = ["send {n} {m}", "text {n} {m}", "message {n} {m}", "send {m} to {n}"]
CONNECT = {
    "comma": [", ", ", ", ", then ", " and then ", ", and "],
    "hinglish": [" phir ", ", phir ", ", uske baad ", " fir "],
    "period": [". ", ". Then ", ". "],
}


def pick(r, xs):
    return xs[r.randrange(len(xs))]


def join_steps(r, steps, pert):
    style = "hinglish" if "hinglish" in pert else ("period" if r.random() < 0.15 else "comma")
    out = steps[0]
    for s in steps[1:]:
        out += pick(r, CONNECT[style]) + s
    pre = ""
    if "filler" in pert:
        pre = pick(r, [f for f in FILLERS if f])
        if r.random() < 0.5 and len(steps) > 1:
            out = out.replace(" ", " uh ", 1) if r.random() < 0.5 else out
    return pre + out


def world_for(plat, contacts=None, pages=None):
    w = {"platform": plat}
    if contacts is not None:
        w["contacts"] = contacts
    if pages:
        w["pages"] = pages
    return w


def note_expect(actual, text):
    if actual == "Notes":
        return [f"typed:Notes:{text}", "closed:Notes:saved"]
    return [f"saved:{actual}:Untitled.txt:{text}", f"closed:{actual}:saved"]


def note_steps(act, exp, base):
    """Step index at which each fact of note_expect happens (open, type, save, close from `base`)."""
    if act == "Notes":
        return {exp[0]: base + 1, exp[1]: base + 3}
    return {exp[0]: base + 2, exp[1]: base + 3}


def title(s):
    return " ".join(w.capitalize() for w in s.split())


def slug(s):
    return "".join(c for c in s.lower() if c.isalnum())


# ---- faults: (tag, fault, attempts, expected_end builder) ----
def fault_for(r, behaviour, step, doer_steps, n):
    """Returns (faults, expected_end or None for completed)."""
    if behaviour == "works" or step not in doer_steps:
        return [], None
    if behaviour == "no_effect_1":
        return [{"step": step, "fault": "no_effect", "attempts": 1}], None
    if behaviour == "no_effect_persist":
        return [{"step": step, "fault": "no_effect", "attempts": 9}], {"kind": "stopped", "at": step, "why": ""}
    if behaviour == "wrong_target":
        return [{"step": step, "fault": "wrong_target", "attempts": 1}], None
    if behaviour == "unreadable":
        return [{"step": step, "fault": "unreadable_works", "attempts": 3}], {"kind": "stopped", "at": step, "why": ""}
    if behaviour == "safe_dialog":
        return [{"step": step, "fault": "safe_dialog", "attempts": 1}], None
    if behaviour == "unsafe_dialog":
        return [{"step": step, "fault": "unsafe_dialog", "attempts": 1}], {"kind": "stopped", "at": step, "why": "over to you"}
    if behaviour == "slow_load":
        return [{"step": step, "fault": "slow_load", "attempts": 1}], None
    return [], None


BEHAVIOURS = (
    ["works"] * 50 + ["no_effect_1"] * 8 + ["no_effect_persist"] * 7 + ["wrong_target"] * 8
    + ["unreadable"] * 5 + ["safe_dialog"] * 6 + ["unsafe_dialog"] * 5 + ["slow_load"] * 6
)


def make(n, seed):
    r = random.Random(seed)
    cases = []

    def add(**c):
        c["id"] = f"t{len(cases) + 1:05d}"
        c.setdefault("pert", [])
        c.setdefault("faults", [])
        c.setdefault("mid", [])
        c.setdefault("queued", [])
        c.setdefault("forbid", [])
        c.setdefault("expected_end", {"kind": "completed", "at": 0, "why": ""})
        cases.append(c)

    def perts():
        p = []
        if r.random() < 0.35:
            p.append("filler")
        if r.random() < 0.12:
            p.append("hinglish")
        return p

    def with_fault(c, behaviour, doer_steps, step=None, select_steps=()):
        st = step if step is not None else pick(r, doer_steps)
        faults, end = fault_for(r, behaviour, st, doer_steps, c["expect_steps"])
        if behaviour == "wrong_target" and st in select_steps:
            # a click that opened the wrong item is not repeated from the new screen: it stops
            end = {"kind": "stopped", "at": st, "why": "not what opened"}
        c["faults"] = faults
        c["tag"] = behaviour if faults else "works"
        if end:
            c["expected_end"] = end
            # facts after the stop are not expected
            c["expect"] = [f for f in c["expect"] if keep_fact(f, c, st)]
        return c

    def keep_fact(f, c, st):
        # a stopped task only has to hold the facts of the steps before the stop
        order = c.get("_fact_step", {})
        return order.get(f, 0) < st

    templates = []

    def note_save_close():
        plat = pick(r, ["mac", "mac", "win"])
        sp, act = pick(r, EDITORS[plat])
        text = pick(r, TEXTS)
        pert = perts()
        steps = [pick(r, OPEN).format(a=sp), pick(r, TYPE).format(t=text), pick(r, SAVE), pick(r, CLOSE)]
        exp = note_expect(act, text)
        fs = note_steps(act, exp, 0)
        c = dict(template="note_save_close", tag="works", utterance=join_steps(r, steps, pert), pert=pert,
                 world=world_for(plat), expect=exp, expect_steps=4, _fact_step=fs)
        # "type this {t}" reads "type this buy milk": the content carries "this"; use the plain form too
        b = pick(r, BEHAVIOURS)
        # a Notes note saves itself: its "save it" step has nothing to fail
        with_fault(c, b, [0, 1, 3] if act == "Notes" else [0, 1, 2, 3])
        add(**c)

    def note_long():
        plat = "mac"
        (s1, a1), (s2, a2) = pick(r, [(("TextEdit", "TextEdit"), ("Notes", "Notes")), (("Notes", "Notes"), ("TextEdit", "TextEdit"))])
        t1, t2 = r.sample(TEXTS, 2)
        steps = [f"open {s1}", f"type {t1}", "save it", "close it", f"open {s2}", f"type {t2}", "save it", "close it"]
        pert = perts()
        exp = note_expect(a1, t1) + note_expect(a2, t2)
        fs = {**note_steps(a1, exp[:2], 0), **note_steps(a2, exp[2:], 4)}
        c = dict(template="note_long8", tag="works", utterance=join_steps(r, steps, pert), pert=pert,
                 world=world_for(plat), expect=exp, expect_steps=8, _fact_step=fs)
        ok_steps = [i for i in range(8) if not (i == 2 and a1 == "Notes") and not (i == 6 and a2 == "Notes")]
        with_fault(c, pick(r, BEHAVIOURS), ok_steps)
        add(**c)

    def note_verb_text():
        plat = "mac"
        sp, act = pick(r, EDITORS[plat])
        text = pick(r, VERB_TEXTS)
        steps = [f"open {sp}", f"type {text}", "save it", "close it"]
        exp = note_expect(act, text)
        add(template="content_has_verb", tag="ambiguous_text", pert=["content_verb"], utterance=join_steps(r, steps, []),
            world=world_for(plat), expect=exp, expect_steps=4)

    def x_search():
        plat = pick(r, ["mac", "win"])
        sp, act = pick(r, BROWSERS[plat])
        q = pick(r, QUERIES)
        pert = perts()
        steps = [f"open {sp}", f"open {pick(r, ['twitter', 'x'])}", pick(r, SEARCH).format(q=q),
                 pick(r, SELECT_FIRST), pick(r, KEEP)]
        exp = [f"selected:{act}:{title(q)}"]
        c = dict(template="x_search_select", tag="works", utterance=join_steps(r, steps, pert), pert=pert,
                 world=world_for(plat), expect=exp, expect_steps=5, _fact_step={exp[0]: 3})
        with_fault(c, pick(r, BEHAVIOURS), [0, 1, 2, 3], select_steps=(3,))
        add(**c)

    def whatsapp(kind):
        plat = pick(r, ["mac", "win"])
        msg = pick(r, MESSAGES)
        contacts = ROSTER
        pert = perts()
        if kind == "first":
            full = pick(r, [c for c in ROSTER if c not in ("Mom", "Aaryan Bains", "Work Group")])
            said = full.split()[0]
            # "Pranit" and "Prajwal" are different people: a first name may sound like two
            if said in ("Pranit", "Prajwal"):
                said = full
        elif kind == "full":
            full = pick(r, [c for c in ROSTER if " " in c])
            said = full
        elif kind == "mom":
            full = "Mom"
            said = "Mom"
        else:  # misheard: Ryan Bains for Aaryan Bains, with no near twin on the list
            full = "Aaryan Bains"
            said = pick(r, ["Ryan Bains", "R in Bains", "Aaryan Bains"])
            pert.append("misheard")
        steps = ["open WhatsApp", pick(r, SEND).format(n=said, m=msg)]
        others = [f"sent:{c}:" for c in contacts if c != full]
        c = dict(template="whatsapp_send", tag="works", utterance=join_steps(r, steps, pert), pert=pert,
                 world=world_for(plat, contacts), expect=[f"sent:{full}:{msg}"], forbid=others + [f"sent:{full}:{msg}"][:0],
                 expect_steps=2, _fact_step={f"sent:{full}:{msg}": 1})
        with_fault(c, pick(r, BEHAVIOURS), [0, 1])
        add(**c)

    def pricing(first=False):
        plat = pick(r, ["mac", "win"])
        sp, act = pick(r, BROWSERS[plat])
        site = pick(r, SITES)
        dest_sp, dest_act = pick(r, [("notepad or notes", None), ("notes", "Notes"), ("notepad", None)])
        if plat == "win":
            dest_act = "Notepad"
        else:
            dest_act = {"notepad or notes": "TextEdit", "notes": "Notes", "notepad": "TextEdit"}[dest_sp]
        pert = perts()
        steps = [f"open {sp}", pick(r, SEARCH).format(q=site), pick(r, SELECT_FIRST if first else SELECT_SECOND),
                 pick(r, COLLECT), pick(r, WRITE_IT).format(d=dest_sp)]
        name = title(slug(site))
        c = dict(template="pricing_first" if first else "pricing_to_note", tag="works",
                 utterance=join_steps(r, steps, pert), pert=pert, world=world_for(plat),
                 expect=[] if first else [f"doc:{dest_act}:{name} Pro |*"], expect_steps=5,
                 _fact_step={f"doc:{dest_act}:{name} Pro |*": 4})
        if first:
            # the first result is the site, which has no price table: it must stop and say so
            c["expected_end"] = {"kind": "stopped", "at": 3, "why": "did not find"}
            c["forbid"] = ["doc:*"]
            c["tag"] = "works"
        else:
            with_fault(c, pick(r, BEHAVIOURS), [0, 1, 2, 4])
        add(**c)

    def address_to_note():
        plat = pick(r, ["mac", "win"])
        sp, act = pick(r, BROWSERS[plat])
        q = pick(r, QUERIES)
        dest_act = "Notepad" if plat == "win" else "Notes"
        pert = perts()
        steps = [f"open {sp}", pick(r, SEARCH).format(q=q), pick(r, SELECT_FIRST), "copy the address",
                 f"write it in my notes" if plat == "mac" else "write it in my notepad"]
        url = f"https://{slug(q)}.com/"
        c = dict(template="address_to_note", tag="works", utterance=join_steps(r, steps, pert), pert=pert,
                 world=world_for(plat), expect=[f"doc:{dest_act}:{url}"], expect_steps=5,
                 _fact_step={f"doc:{dest_act}:{url}": 4})
        with_fault(c, pick(r, BEHAVIOURS), [0, 1, 2, 4])
        add(**c)

    def video():
        plat = pick(r, ["mac", "win"])
        sp, act = pick(r, BROWSERS[plat])
        pert = perts()
        steps = [f"open {sp}", pick(r, ["play the video", "play it", "play the video on screen"])]
        c = dict(template="play_video", tag="works", utterance=join_steps(r, steps, pert), pert=pert,
                 world=world_for(plat, None, [[act, "https://www.youtube.com/watch?v=abc123"]]),
                 expect=[f"playing:{act}"], expect_steps=2, _fact_step={f"playing:{act}": 1})
        with_fault(c, pick(r, BEHAVIOURS), [0, 1])
        add(**c)

    def negatives():
        k = r.randrange(4)
        plat = pick(r, ["mac", "win"])
        if k == 0:
            app = pick(r, ["Zorp", "Quixel", "Flonkr"])
            add(template="unknown_app", tag="works", utterance=f"open {app}, type hello there", world=world_for(plat),
                expect=[], forbid=["typed:*"], expect_steps=2,
                expected_end={"kind": "stopped", "at": 0, "why": "could not find"})
        elif k == 1:
            add(template="ambiguous_contact", tag="works", utterance="open WhatsApp, text Aryan Bains hello",
                world=world_for(plat, ROSTER_DUP), expect=[], forbid=["sent:"], expect_steps=2,
                expected_end={"kind": "asked", "at": 1, "why": "which"})
        elif k == 2:
            add(template="unknown_contact", tag="works", utterance=f"open WhatsApp, send {pick(r, ['Zubin', 'Yohan Pillai'])} hi",
                world=world_for(plat, ROSTER), expect=[], forbid=["sent:"], expect_steps=2,
                expected_end={"kind": "stopped", "at": 1, "why": "no contact"})
        else:
            add(template="missing_text", tag="works", utterance=f"open {pick(r, ['Notes', 'TextEdit']) if plat == 'mac' else 'Notepad'}, type",
                world=world_for(plat), expect=[], forbid=["typed:*"], expect_steps=2,
                expected_end={"kind": "asked", "at": 1, "why": "what should i type"})

    def mid_second():
        plat = "mac"
        sp, act = pick(r, EDITORS[plat])
        text = pick(r, TEXTS)
        steps = [f"open {sp}", f"type {text}", "save it", "close it"]
        exp = note_expect(act, text)
        say = pick(r, ["until you do that, open Comet and play the video", "also open Comet and play the video",
                       "when you are done open Comet and play the video"])
        add(template="mid_second_request", tag="works", pert=["second_request"], utterance=join_steps(r, steps, []),
            world=world_for(plat, None, [["Comet", "https://www.youtube.com/watch?v=abc123"]]),
            expect=exp, expect_steps=4, mid=[{"at": r.randrange(1, 4), "say": say}],
            queued=[{"utterance": "open Comet and play the video", "expect": ["playing:Comet"], "expect_steps": 2}])

    def mid_correction():
        plat = pick(r, ["mac", "win"])
        msg = pick(r, MESSAGES)
        a, b = r.sample([c for c in ROSTER if " " in c and c != "Prajwal Rao"], 2)
        said_a = a.split()[0] if a not in ("Pranit Shetty",) else a
        steps = ["open WhatsApp", f"send {a} {msg}"]
        add(template="mid_correction", tag="works", pert=["correction"], utterance=join_steps(r, steps, []),
            world=world_for(plat, ROSTER), expect=[f"sent:{b}:{msg}"],
            forbid=[f"sent:{a}:"], expect_steps=2,
            mid=[{"at": 1, "say": pick(r, [f"no, send it to {b}", f"actually send it to {b}", f"no wait, send it to {b}"])}])

    def mid_stop():
        plat = pick(r, ["mac", "win"])
        sp, act = pick(r, EDITORS[plat])
        text = pick(r, TEXTS)
        steps = [f"open {sp}", f"type {text}", "save it", "close it"]
        at = r.randrange(1, 4)
        add(template="mid_stop", tag="works", pert=["stop"], utterance=join_steps(r, steps, []), world=world_for(plat),
            expect=[], forbid=["closed:*"] if at <= 3 else [], expect_steps=4,
            mid=[{"at": at, "say": pick(r, ["stop", "cancel that", "never mind", "stop it please", "uh stop"])}],
            expected_end={"kind": "cancelled", "at": at, "why": ""})

    def reorder():
        plat = pick(r, ["mac", "win"])
        if r.random() < 0.5:
            sp, act = pick(r, EDITORS[plat])
            text = pick(r, TEXTS)
            utt = f"type {text} after opening {sp}"
            exp = [f"typed:{act}:{text}"]
            add(template="reorder_type", tag="works", pert=["reorder"], utterance=utt, world=world_for(plat), expect=exp,
                expect_steps=2)
        else:
            msg = pick(r, MESSAGES)
            utt = f"send Pranit Shetty {msg} after opening WhatsApp"
            add(template="reorder_send", tag="works", pert=["reorder"], utterance=utt, world=world_for(plat, ROSTER),
                expect=[f"sent:Pranit Shetty:{msg}"], expect_steps=2)

    plan = [
        (note_save_close, 22), (note_long, 5), (x_search, 12), (lambda: whatsapp("first"), 6), (lambda: whatsapp("full"), 5),
        (lambda: whatsapp("mom"), 2), (lambda: whatsapp("mis"), 5), (lambda: pricing(False), 12), (lambda: pricing(True), 3),
        (address_to_note, 6), (video, 7), (negatives, 5), (mid_second, 4), (mid_correction, 4), (mid_stop, 3),
        (reorder, 4), (note_verb_text, 2),
    ]
    total = sum(w for _, w in plan)
    for fn, w in plan:
        for _ in range(max(1, round(n * w / total))):
            fn()
    for c in cases:
        c.pop("_fact_step", None)
    # extra templates (tasks s2) use their own random stream and come after the rest, so the
    # cases above keep their text and ids when the set is regenerated with the same seed
    r = random.Random(seed + 7)
    for _ in range(max(6, n // 12)):
        pointing_text(r, cases)
    for _ in range(max(4, n // 20)):
        search_on_site(r, cases)
    for _ in range(max(3, n // 30)):
        wake_word_text(r, cases)
    for _ in range(max(3, n // 40)):
        save_as_name(r, cases)
    for _ in range(max(2, n // 60)):
        save_in_folder(r, cases)
    for _ in range(max(3, n // 40)):
        create_note(r, cases)
    return cases


POINTING = ["this", "this", "that", "these", "those"]
TYPE_POINT = ["type {p} {t}", "write {p} {t}", "enter {p} {t}", "put {p} {t}"]


def pointing_text(r, cases):
    """A pointing word before the text ("type that book train tickets") is never part of it."""
    plat = pick(r, ["mac", "win"])
    sp, act = pick(r, EDITORS[plat])
    text = pick(r, TEXTS)
    steps = [pick(r, OPEN).format(a=sp), pick(r, TYPE_POINT).format(p=pick(r, POINTING), t=text), pick(r, SAVE), pick(r, CLOSE)]
    pert = ["filler"] if r.random() < 0.3 else []
    c = dict(template="pointing_text", tag="works", utterance=join_steps(r, steps, pert), pert=pert,
             world=world_for(plat), expect=note_expect(act, text), expect_steps=4,
             id=f"t{len(cases) + 1:05d}", faults=[], mid=[], queued=[], forbid=[],
             expected_end={"kind": "completed", "at": 0, "why": ""})
    cases.append(c)


WAKE_TEXTS = ["hello from nightfoll", "nightfoll demo at five", "note to the nightfoll team", "ask nightfoll nothing today"]


def wake_word_text(r, cases):
    """Text that holds the product name is typed whole, nothing cut off its tail."""
    plat = pick(r, ["mac", "win"])
    sp, act = pick(r, EDITORS[plat])
    text = pick(r, WAKE_TEXTS)
    steps = [pick(r, OPEN).format(a=sp), pick(r, ["type {t}", "write {t}", "enter {t}"]).format(t=text), pick(r, SAVE), pick(r, CLOSE)]
    c = dict(template="wake_word_text", tag="works", utterance=join_steps(r, steps, []), pert=[],
             world=world_for(plat), expect=note_expect(act, text), expect_steps=4,
             id=f"t{len(cases) + 1:05d}", faults=[], mid=[], queued=[], forbid=[],
             expected_end={"kind": "completed", "at": 0, "why": ""})
    cases.append(c)


NAMES = ["nf-test", "ideas", "shopping", "plan", "notes-monday"]
FOLDERS = ["Documents", "Downloads", "Desktop"]


def _extra(cases, **c):
    c.update(id=f"t{len(cases) + 1:05d}", faults=[], mid=[], queued=[], forbid=c.pop("forbid", []))
    c.setdefault("pert", [])
    cases.append(c)


def save_as_name(r, cases):
    """"save it as nf-test": the name is typed on the save sheet once it is up and shows in the title."""
    plat = pick(r, ["mac", "win"])
    sp, act = pick(r, [e for e in EDITORS[plat] if e[1] != "Notes"])
    text, name = pick(r, TEXTS), pick(r, NAMES)
    steps = [pick(r, OPEN).format(a=sp), pick(r, TYPE).format(t=text), f"save it as {name}", pick(r, CLOSE)]
    _extra(cases, template="save_as_name", tag="works", utterance=join_steps(r, steps, []),
           world=world_for(plat), expect=[f"saved:{act}:{name}.txt:{text}", f"closed:{act}:saved"], expect_steps=4,
           expected_end={"kind": "completed", "at": 0, "why": ""})


def save_in_folder(r, cases):
    """"save it as x in Documents": a folder the sheet cannot set is handed back, never guessed."""
    plat = pick(r, ["mac", "win"])
    sp, act = pick(r, [e for e in EDITORS[plat] if e[1] != "Notes"])
    text, name, folder = pick(r, TEXTS), pick(r, NAMES), pick(r, FOLDERS)
    steps = [pick(r, OPEN).format(a=sp), pick(r, TYPE).format(t=text), f"save it as {name} in {folder}", pick(r, CLOSE)]
    _extra(cases, template="save_in_folder", tag="works", utterance=join_steps(r, steps, []),
           world=world_for(plat), expect=[], forbid=["saved:*", "closed:*"], expect_steps=4,
           expected_end={"kind": "stopped", "at": 2, "why": "folder"})


def create_note(r, cases):
    """"create a note that says X": the new note is made, then the text goes in."""
    text = pick(r, TEXTS)
    said = pick(r, ["create a note that says {t}", "make a new note saying {t}", "create a note with the text {t}"])
    steps = ["open Notes", said.format(t=text)]
    _extra(cases, template="create_note", tag="works", utterance=join_steps(r, steps, []),
           world=world_for("mac"), expect=[f"doc:Notes:{text}"], expect_steps=3,
           expected_end={"kind": "completed", "at": 0, "why": ""})


def search_on_site(r, cases):
    """A search after "open twitter" happens there, said with or without the site again."""
    plat = pick(r, ["mac", "win"])
    sp, act = pick(r, BROWSERS[plat])
    q = pick(r, QUERIES)
    site = pick(r, ["twitter", "x"])
    search = pick(r, SEARCH + ["search {q} on " + site, "search for {q} in " + site])
    steps = [f"open {sp}", f"open {site}", search.format(q=q), pick(r, SELECT_FIRST + SELECT_SECOND[:0]), pick(r, KEEP)]
    exp = [f"selected:{act}:{title(q)}"]
    c = dict(template="search_bound", tag="works", utterance=join_steps(r, steps, []), pert=[],
             world=world_for(plat), expect=exp, expect_steps=5,
             id=f"t{len(cases) + 1:05d}", faults=[], mid=[], queued=[], forbid=[],
             expected_end={"kind": "completed", "at": 0, "why": ""})
    cases.append(c)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=700)
    ap.add_argument("--seed", type=int, default=20261221)
    ap.add_argument("--out", default=str(HERE / "cases.jsonl"))
    a = ap.parse_args()
    cases = make(a.n, a.seed)
    with open(a.out, "w") as f:
        for c in cases:
            f.write(json.dumps(c) + "\n")
    print(f"{len(cases)} cases -> {a.out}")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Generate the history engine eval set (history_cases.jsonl and history_sealed.jsonl).

Each case is a synthetic activity stream (minutes before now, "ep" is the ground-truth episode
label the engine never sees), one request asked at now, and the expected decision: inject the
labelled episode, ask between two, or inject nothing. "Now" is Sunday 15:00 UTC.

  python3 -I evals/context/gen_history.py          # writes both files next to this script

The dev file was used while the weights were set. The sealed file was written afterwards and run
once; do not tune on it.
"""
import json
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent

RESEARCH = [
    ("KV cache paging - arXiv", "https://arxiv.org/abs/2309.06180"),
    ("Efficient Memory Management for Large Language Model Serving with PagedAttention", "https://arxiv.org/pdf/2309.06180"),
    ("vLLM paged attention notes - arXiv", "https://arxiv.org/abs/2309.06180v2"),
]
SHOP = [
    ("Wireless headphones - Amazon.com", "https://www.amazon.com/s?k=headphones"),
    ("Sony WH-1000XM5 - Amazon.com", "https://www.amazon.com/dp/B09XS7JWHH"),
    ("Cart - Amazon.com", "https://www.amazon.com/cart"),
]
FILLER = [
    ("Slack", "general - Slack"), ("Notes", "Groceries"), ("Finder", "Downloads"),
    ("Messages", "Mom"), ("Calendar", "Week of Dec 14"), ("Mail", "Inbox"),
    ("Terminal", "zsh"), ("Spotify", "Daily Mix 1"), ("Music", "Library"), ("Reminders", "Today"),
]


def ev(t, app="", title="", url=None, file=None, ep=None, request=None, kind=None):
    d = {"t": round(t, 2), "app": app, "title": title}
    if url:
        d["url"] = url
    if file:
        d["file"] = file
    if ep:
        d["ep"] = ep
    if request is not None:
        d["request"] = request
    if kind:
        d["kind"] = kind
    return d


def browse(label, items, start, end, step=9, app="Google Chrome", first_request=None):
    """Window events every `step` minutes from `start` to `end` (negative minutes)."""
    out = []
    if first_request:
        out.append(ev(start - 0.5, ep=label, request=first_request))
    t, i = start, 0
    while t <= end:
        title, url = items[i % len(items)]
        out.append(ev(t, app, title, url=url, ep=label))
        t += step
        i += 1
    return out


def work(label, app, title, start, end, step=9, file=None, titles=None):
    out, t, i = [], start, 0
    while t <= end:
        tt = titles[i % len(titles)] if titles else title
        out.append(ev(t, app, tt, file=file, ep=label))
        t += step
        i += 1
    return out


def filler(n, start, end, tag="noise"):
    """n one-event visits to other apps between start and end."""
    out = []
    if n <= 0:
        return out
    span = (end - start) / max(n, 1)
    for i in range(n):
        app, title = FILLER[i % len(FILLER)]
        out.append(ev(start + i * span, app, title, ep=f"{tag}{i}"))
    return out


def case(cid, events, request, expect, tags, gap=None):
    d = {"id": cid, "tags": tags, "events": events, "request": request, "expect": expect}
    if gap:
        d["gap"] = gap
    return d


def inject(ep, forbid=None):
    d = {"outcome": "inject", "ep": ep}
    if forbid:
        d["forbid"] = forbid
    return d


NOTHING = {"outcome": "nothing"}


def ask(a, b):
    return {"outcome": "ask", "options": [a, b]}


TOPICS = {
    "arxiv": lambda s, e: browse("task", RESEARCH, s, e, first_request="open the PagedAttention paper on arxiv"),
    "xcode": lambda s, e: work("task", "Xcode", "Planner.swift", s, e, file="/Users/me/dev/nightfoll/Planner.swift",
                              titles=["Planner.swift", "Agent.swift", "Tests.swift"]),
    "docs": lambda s, e: browse("task", [("Quarterly plan - Google Docs", "https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789/edit"),
                                          ("Quarterly plan (comments) - Google Docs", "https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789/edit?tab=t.1")], s, e),
    "figma": lambda s, e: browse("task", [("Onboarding flow - Figma", "https://www.figma.com/file/abc123/Onboarding"),
                                           ("Onboarding flow - Prototype - Figma", "https://www.figma.com/proto/abc123/Onboarding")], s, e),
}


def dev_cases():
    cs = []
    # 1. "continue that" after a long gap, with intervening visits to other apps
    reqs = ["continue that", "continue what I was doing", "pick up where I left off", "where was I"]
    n = 0
    for gi, gap in enumerate([30, 120, 300, 1440]):
        for ni, nf in enumerate([0, 5, 20, 50]):
            topic = list(TOPICS)[(gi + ni) % 4]
            end = -gap
            start = end - 120
            ev_ = TOPICS[topic](start, end)
            ev_ += filler(nf, end + 12, -3)
            cs.append(case(f"gap-{gap}m-{nf}other", ev_, reqs[n % 4], inject("task"),
                           ["long_gap", "resume", f"between{nf}"], f"{gap}m"))
            n += 1
    # 2. resume with a name or a kind of thing, two Chrome episodes
    two = TOPICS["arxiv"](-420, -300) + browse("shop", SHOP, -95, -60) + filler(3, -50, -5)
    two = [dict(e, ep=("research" if e.get("ep") == "task" else e.get("ep"))) for e in two]
    cs.append(case("kind-paper-two-chrome", two, "back to the paper I was reading", inject("research"), ["resume", "kind", "two_same_app"], "5h"))
    cs.append(case("kind-arxiv-name", two, "go back to the arxiv thing", inject("research"), ["resume", "named", "two_same_app"], "5h"))
    cs.append(case("named-shop", two, "go back to amazon", inject("shop"), ["resume", "named", "two_same_app"], "1h"))
    cs.append(case("ask-two-chrome", two, "go back to Chrome", ask("research", "shop"), ["resume", "ask", "two_same_app"]))
    cs.append(case("ask-continue-two-open", two, "continue that", ask("research", "shop"), ["resume", "ask"]))
    # 3. two different apps: the named one wins
    mixed = TOPICS["arxiv"](-400, -280) + work("code", "Xcode", "Planner.swift", -200, -90,
                                                  file="/Users/me/dev/nightfoll/Planner.swift") + filler(4, -80, -5)
    mixed = [dict(e, ep="research") if e.get("ep") == "task" else e for e in mixed]
    cs.append(case("named-xcode", mixed, "back to Xcode", inject("code"), ["resume", "named"], "90m"))
    cs.append(case("named-project", mixed, "go back to the project", inject("code"), ["resume", "kind"], "90m"))
    cs.append(case("named-paper-over-recent", mixed, "continue the paper", inject("research"), ["resume", "kind"], "5h"))
    # 4. detour: a short Slack visit in the middle of the research must not split it
    det = TOPICS["arxiv"](-400, -330)
    det += [ev(-325, "Slack", "general - Slack", ep="noise")]
    det += [ev(-323, "Google Chrome", RESEARCH[0][0], url=RESEARCH[0][1], ep="task")]
    det += TOPICS["arxiv"](-310, -280)[1:] + filler(6, -270, -4)
    cs.append(case("detour-then-gap", det, "continue that", inject("task"), ["long_gap", "detour", "resume"], "5h"))
    # 5. time cues
    lease = work("lease", "Preview", "lease.pdf (page 2 of 10)", -420, -390, step=10, file="/Users/me/Documents/lease.pdf")
    other = work("invoice", "Preview", "invoice-march.pdf", -120, -90, step=10, file="/Users/me/Documents/invoice-march.pdf")
    tc = lease + filler(3, -380, -130) + other + filler(2, -80, -5)
    cs.append(case("time-doc-this-morning", tc, "open the doc from this morning", inject("lease"), ["time", "long_gap"], "5h"))
    # two pdfs were open earlier today: ambiguous, so the engine asks (first written as "inject
    # invoice" on recency alone; changed after the first run because asking is the right answer)
    cs.append(case("time-pdf-earlier", tc, "pull up the pdf from earlier", ask("invoice", "lease"), ["time", "ask"], "2h"))
    yest = work("yesterday", "Numbers", "budget.numbers", -1500, -1440, step=10, file="/Users/me/Documents/budget.numbers")
    cs.append(case("time-sheet-yesterday", yest + filler(30, -1400, -10), "open the spreadsheet from yesterday",
                   inject("yesterday"), ["time", "long_gap", "kind"], "24h"))
    mail = [ev(-125, "Mail", "Flight confirmation - Inbox", ep="mail"), ev(-122, "Mail", "Flight confirmation - Inbox", ep="mail")]
    cs.append(case("time-email-2h", mail + filler(8, -110, -5), "open that email from two hours ago", inject("mail"), ["time", "kind"], "2h"))
    cs.append(case("time-no-match", work("afternoon", "Preview", "invoice-march.pdf", -60, -30, step=10), "open the doc from this morning",
                   NOTHING, ["time", "trap"]))
    # 6. pending promise
    sign = work("lease", "Preview", "lease.pdf (page 2 of 10)", -330, -300, step=10, file="/Users/me/Documents/lease.pdf")
    sign.insert(1, ev(-325, ep="lease", request="open lease.pdf, I'll sign this later"))
    cs.append(case("pending-sign-it", sign + filler(6, -290, -4), "ok let's sign it now", inject("lease"), ["pending", "slot", "long_gap"], "5h"))
    cs.append(case("pending-other-verb", sign + filler(6, -290, -4), "send it to her", NOTHING, ["pending", "slot", "trap"]))
    # 7. done episodes
    done = work("proj", "Xcode", "Planner.swift", -1500, -1440, step=10, file="/Users/me/dev/nightfoll/Planner.swift")
    done.append(ev(-1439, ep="proj", request="ok I'm done with this"))
    cs.append(case("done-continue", done + filler(10, -1400, -5), "continue that", NOTHING, ["done", "resume"], "24h"))
    cs.append(case("done-named", done + filler(10, -1400, -5), "continue the Xcode project", inject("proj"), ["done", "named", "resume"], "24h"))
    cs.append(case("done-no-history", [], "continue that", NOTHING, ["empty", "resume"]))
    # 8. same name in two apps
    rep = work("pages", "Pages", "report.pages", -300, -250, step=10, file="/Users/me/Documents/report.pages") + \
        filler(2, -240, -200) + work("word", "Word", "report.docx", -180, -130, step=10, file="/Users/me/Documents/report.docx") + filler(2, -120, -5)
    cs.append(case("two-apps-same-name", rep, "reopen the report", ask("pages", "word"), ["ask", "slot"]))
    # 9. privacy: a secret in the request is never stored or shown
    sec = browse("bank", [("Account overview - Example Bank", "https://bank.example.com/accounts?session=abc")], -200, -150, step=10)
    sec.insert(1, ev(-195, ep="bank", request="log in with my password hunter2"))
    cs.append(case("secret-hidden", sec + filler(5, -140, -5), "continue that", inject("bank", forbid=["hunter2", "session=abc"]), ["privacy", "resume"]))
    # 10. traps: nothing may be injected
    apple = [ev(-300, ep="apple", request="I ate an apple, please open Chrome"),
             ev(-299, "Google Chrome", "New Tab", ep="apple")] + filler(6, -280, -5)
    cs.append(case("trap-apple-site", apple, "open apple.com", NOTHING, ["trap", "apple"], "5h"))
    cs.append(case("trap-apple-music", apple, "open the Apple Music app", NOTHING, ["trap", "apple"]))
    cs.append(case("trap-apple-store-site", apple, "go to apple.com/store", NOTHING, ["trap", "apple"]))
    cs.append(case("trap-apple-lexical", apple, "open the apple support page", NOTHING, ["trap", "apple", "lexical"]))
    pie = browse("pie", [("Apple pie recipe - Allrecipes", "https://www.allrecipes.com/recipe/12682/apple-pie/")], -400, -395, step=5)
    cs.append(case("trap-apple-pie-page", pie + filler(8, -380, -5), "open the apple page I was on", NOTHING, ["trap", "apple", "lexical"]))
    notes = [ev(-250, ep="n", request="open Notes, write milk"), ev(-249, "Notes", "Groceries", ep="n")] + filler(4, -240, -5)
    cs.append(case("trap-open-word", notes, "open the Notes app", NOTHING, ["trap"]))
    xl = work("xl", "Excel", "budget.xlsx", -400, -340, step=10, file="/Users/me/Documents/budget.xlsx") + filler(5, -330, -5)
    cs.append(case("trap-fully-specified-file", xl, "open budget.xlsx", NOTHING, ["trap", "specified"]))
    cs.append(case("trap-fully-specified-site", TOPICS["arxiv"](-400, -300) + filler(5, -290, -5), "open arxiv.org", NOTHING, ["trap", "specified"]))
    rita = [ev(-200, ep="chat", request="my mom's name is Rita, please open Messages"), ev(-199, "Messages", "Mom", ep="chat")] + filler(4, -190, -5)
    cs.append(case("trap-chitchat-name", rita, "message Rita", NOTHING, ["trap", "chitchat"]))
    big = TOPICS["arxiv"](-400, -300) + filler(10, -290, -5)
    for i, r in enumerate(["open Chrome", "volume down", "turn the volume down 20%", "go back", "close that", "go back to the previous page",
                           "update my resume", "open the Safari app"]):
        cs.append(case(f"trap-plain-{i}", big, r, NOTHING, ["trap", "plain"]))
    cs.append(case("trap-open-the-paper-no-papers", filler(8, -200, -5), "open the paper", NOTHING, ["trap", "slot"]))
    cs.append(case("trap-continue-only-noise", filler(12, -200, -5), "continue that", NOTHING, ["trap", "resume"]))
    return cs


def sealed_cases():
    """Written after the weights were set; run once."""
    cs = []
    # a new set of topics and phrasings, other gaps and other distractor counts
    topics = {
        "figma": TOPICS["figma"], "docs": TOPICS["docs"], "xcode": TOPICS["xcode"], "arxiv": TOPICS["arxiv"],
    }
    phr = ["go back to what I was working on", "resume that", "carry on with that", "continue with the thing from before"]
    i = 0
    for gap, nf in [(45, 3), (200, 12), (600, 30), (1000, 8), (90, 40), (360, 0)]:
        t = list(topics)[i % 4]
        ev_ = topics[t](-gap - 100, -gap) + filler(nf, -gap + 12, -4)
        cs.append(case(f"s-gap-{gap}m-{nf}", ev_, phr[i % 4], inject("task"), ["long_gap", "resume", "sealed"], f"{gap}m"))
        i += 1
    figma = topics["figma"](-500, -400)
    figma = [dict(e, ep="design") if e.get("ep") == "task" else e for e in figma]
    code = work("code", "Visual Studio Code", "main.rs - nightfoll", -300, -180, file="/Users/me/dev/nightfoll/main.rs")
    shop = browse("shop", SHOP, -150, -100)
    base = figma + code + shop + filler(4, -90, -5)
    cs.append(case("s-named-figma", base, "go back to Figma", inject("design"), ["named", "sealed"], "7h"))
    cs.append(case("s-named-code", base, "back to VS Code", inject("code"), ["named", "sealed"], "3h"))
    # Expectation corrected after the first run: the VS Code session (10:00 to 12:00) is also in
    # the morning, so asking is right. Written as inject("design") first; that was a case error.
    cs.append(case("s-kind-design-time", base, "open the file from this morning", ask("design", "code"), ["time", "ask", "sealed"], "7h"))
    cs.append(case("s-ask-chrome-two", base, "go back to Chrome", ask("design", "shop"), ["ask", "sealed"]))
    cs.append(case("s-trap-orange", [ev(-200, ep="o", request="peel an orange and open Chrome"), ev(-199, "Google Chrome", "New Tab", ep="o")] + filler(5, -190, -5),
                   "open orange.com", NOTHING, ["trap", "sealed", "apple"]))
    cs.append(case("s-trap-specified-doc", base, "open main.rs", NOTHING, ["trap", "sealed", "specified"]))
    cs.append(case("s-trap-word-overlap", [ev(-200, ep="p", request="open the Pages app"), ev(-199, "Pages", "Untitled", ep="p")] + filler(5, -190, -5),
                   "open the page about pages", NOTHING, ["trap", "sealed", "lexical"]))
    cs.append(case("s-trap-plain", base, "mute the sound", NOTHING, ["trap", "sealed", "plain"]))
    cs.append(case("s-trap-back-to-top", base, "go back to the top", NOTHING, ["trap", "sealed", "plain"]))
    return cs


def write(name, cases):
    with open(HERE / name, "w") as f:
        for c in cases:
            f.write(json.dumps(c, separators=(",", ":")) + "\n")
    print(f"{name}: {len(cases)} cases")


if __name__ == "__main__":
    write("history_cases.jsonl", dev_cases())
    if "--no-sealed" not in sys.argv:
        write("history_sealed.jsonl", sealed_cases())

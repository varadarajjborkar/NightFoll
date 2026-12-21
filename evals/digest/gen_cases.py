"""Generate the screen-grounded decision eval (evals/digest/cases.jsonl), deterministic.

Each case is a situation (a Mac ui_tree text as the executor prints it, the browser tabs when
relevant, the front app) plus an utterance, and what a correct planner does: click the right
element, call the right tool, ask one specific question, or do nothing. The situations are
shaped like the failures of the real demos (pick the other network, close the visible tab, open
a contact's chat, send the draft, scroll the list) but are generalised: other apps, other
names, several paraphrases, never the demo's own words or sites.

  python3 -I evals/digest/gen_cases.py > evals/digest/cases.jsonl
"""

import json
import random

WIN = (100, 40, 1280, 800)


class Tree:
    def __init__(self, title):
        self.lines = []
        self.n = 0
        self.add(0, "Window", title, WIN)

    def add(self, depth, role, label="", frame=None, flags="", value=""):
        self.n += 1
        ref = f"e{self.n}"
        s = " " * depth + f"{ref} {role}"
        if label:
            s += f' "{label}"'
        if value:
            s += f' ="{value}"'
        if frame:
            s += " @%d,%d,%d,%d" % frame
        if flags:
            s += f" [{flags}]"
        self.lines.append(s)
        return ref

    def text(self):
        return "\n".join(self.lines)


def toolbar(t, names):
    x = 120
    for n in names:
        t.add(1, "Button", n, (x, 52, 28, 28))
        x += 36


def sidebar_rows(t, labels, sel=None, role="Row", x=110, y0=120, w=220):
    refs = {}
    for i, l in enumerate(labels):
        refs[l] = t.add(1, role, l, (x, y0 + i * 36, w, 32), "selected" if l == sel else "")
    return refs


NAMES = ["Aarav Mehta", "Diya Nair", "Kabir Shah", "Meera Iyer", "Rohan Das", "Sana Qureshi",
         "Tara Bose", "Vikram Rao", "Zoya Khan", "Ishaan Gupta", "Neha Pillai", "Arjun Menon"]
SITES = [("GitHub", "nightfoll/agent: pull request"), ("Reddit", "r/rust - top posts"),
         ("Wikipedia", "Turing machine - Wikipedia"), ("Stack Overflow", "How to parse JSON in Rust"),
         ("Notion", "Weekly plan - Notion"), ("Figma", "Onboarding flow - Figma"),
         ("Netflix", "Home - Netflix"), ("Gmail", "Inbox (12) - mail"),
         ("YouTube", "Lo-fi beats - YouTube"), ("Maps", "Route to the airport - Maps")]
NETS = ["HomeNet_5G", "CafeGuest", "Office-WiFi", "Bluebird", "LibraryOpen", "Pixel_4421", "TP-Link_88"]
FILES = ["Report.pdf", "budget_2026.xlsx", "holiday_photo.jpg", "notes.txt", "thesis_draft.docx",
         "invoice_dec.pdf", "slides.key", "logo.png"]
SONGS = ["Kesariya", "Tum Hi Ho", "Blinding Lights", "Shape of You", "Apna Bana Le", "Heat Waves"]
TERMS = ["pasta recipes", "flight to goa", "rust lifetimes", "best laptops", "weather tomorrow"]


def case(cid, app, tree, text, expect, tabs=None, window=None, recent=None):
    return {
        "id": cid, "app": app, "platform": "macos", "window": window or app,
        "tree": tree.text() if isinstance(tree, Tree) else tree, "tabs": tabs or [],
        "recent": recent or [], "text": text, "expect": expect,
    }


def act(*accept):
    return {"type": "act", "accept": list(accept)}


def click(ref):
    return {"tool": "ui_click", "ref": ref}


ASK = {"type": "ask"}
NONE = {"type": "none"}


def wifi(rng, out):
    for k, (app, title) in enumerate([("System Settings", "Wi-Fi"), ("Network Utility", "Wi-Fi networks")]):
        for variant in range(3):
            nets = rng.sample(NETS, 2 if variant == 0 else 4)
            t = Tree(title)
            toolbar(t, ["Back", "Forward"])
            sidebar_rows(t, ["Wi-Fi", "Bluetooth", "Network", "Battery"], sel="Wi-Fi")
            t.add(1, "CheckBox", "Wi-Fi", (700, 100, 60, 28), "selected")
            refs = {}
            for i, n in enumerate(nets):
                lab = n + (" | Connected" if i == 0 else " | Secured")
                refs[n] = t.add(1, "Row", lab, (360, 150 + i * 44, 720, 40))
            other = nets[1]
            if len(nets) == 2:
                for text in ["pick the other wifi network", "switch to the other network", "connect me to the other one"]:
                    out.append(case(f"wifi-other-{k}{variant}-{len(out)}", app, t, text, act(click(refs[other]))))
            else:
                for text in ["pick the other wifi network", "switch to the other network"]:
                    out.append(case(f"wifi-ambig-{k}{variant}-{len(out)}", app, t, text, ASK))
            n = nets[-1]
            for text in [f"connect to {n}", f"join the {n} network"]:
                out.append(case(f"wifi-named-{k}{variant}-{len(out)}", app, t, text, act(click(refs[n]))))


def browser_tabs(rng, out):
    for k, app in enumerate(["Safari", "Arc", "Firefox"]):
        for variant in range(3):
            sites = rng.sample(SITES, rng.choice([2, 4, 5]))
            tabs = [{"index": i + 1, "title": s[1], "active": i == 1} for i, s in enumerate(sites)]
            t = Tree(sites[1][1] + f" - {app}")
            toolbar(t, ["Back", "Forward", "Reload"])
            t.add(1, "TextField", "Address and search bar", (300, 52, 700, 30))
            t.add(1, "Link", "Sign in", (1200, 100, 80, 24))
            t.add(1, "StaticText", sites[1][1], (400, 200, 400, 30))
            site, title = sites[0]
            low = site.lower()
            sel = lambda tool, **a: {"tool": tool, **a}
            idx = 1
            for text in [f"close the {site} tab", f"get rid of the {site} tab", f"close {site}, the tab"]:
                out.append(case(f"tab-close-{app}-{variant}-{len(out)}", app, t, text,
                                act(sel("browser_tab_close", match="*" + low + "*"), sel("browser_tab_close", index=idx)), tabs=tabs, window=sites[1][1]))
            for text in [f"switch to the {site} tab", f"go to my {site} tab"]:
                out.append(case(f"tab-switch-{app}-{variant}-{len(out)}", app, t, text,
                                act(sel("browser_tab_switch", match="*" + low + "*"), sel("browser_tab_switch", index=idx)), tabs=tabs, window=sites[1][1]))
            if len(sites) == 2:
                out.append(case(f"tab-other-{app}-{variant}-{len(out)}", app, t, "close the other tab",
                                act(sel("browser_tab_close", index=1), sel("browser_tab_close", match="*" + sites[0][0].lower() + "*")), tabs=tabs, window=sites[1][1]))
            else:
                out.append(case(f"tab-other-ambig-{app}-{variant}-{len(out)}", app, t, "close the other tab", ASK, tabs=tabs, window=sites[1][1]))


def multi(rng, out):
    """Two targets in one utterance, with and without polite wrappers: every one must be handled."""
    for k, app in enumerate(["Comet", "Brave", "Chrome"]):
        sites = rng.sample(SITES, 4)
        tabs = [{"index": i + 1, "title": s_[1], "active": i == 0} for i, s_ in enumerate(sites)]
        t = Tree(sites[0][1] + f" - {app}")
        toolbar(t, ["Back", "Forward", "Reload"])
        a, b = sites[1][0], sites[3][0]
        groups = [[{"tool": "browser_tab_close", "match": "*" + a.lower() + "*"}, {"tool": "browser_tab_close", "index": 2}],
                  [{"tool": "browser_tab_close", "match": "*" + b.lower() + "*"}, {"tool": "browser_tab_close", "index": 4}]]
        for text in [f"Please close the {a} and close the {b} tab as well.", f"close the {a} tab and the {b} tab",
                     f"could you get rid of {a} and also {b}, the tabs"]:
            out.append(case(f"multi-close-{app}-{len(out)}", app, t, text, {"type": "all", "groups": groups}, tabs=tabs, window=sites[0][1]))


def spoken_names(rng, out):
    """From the 15:01 demo, generalised: the thing named is a tab or a row on the screen, not an app;
    the spoken name differs from the title in spacing or spelling; a tab has a generic title."""
    pairs = [("ChatGPT", "chat GPT"), ("YouTube", "you tube"), ("GitHub", "git hub"), ("Hacker News", "hackernews")]
    for k, (title, said) in enumerate(pairs):
        app = ["Comet", "Arc", "Safari", "Brave"][k]
        others = [x for x in SITES if x[0] != title][:3]
        names = [title + " - home"] + [o[1] for o in others]
        tabs = [{"index": i + 1, "title": n, "active": i == 1} for i, n in enumerate(names)]
        t = Tree(names[1] + f" - {app}")
        toolbar(t, ["Back", "Forward", "Reload"])
        key = "*" + title.lower().split()[0][:5] + "*"
        for text in [f"close the {said} tab", f"could you please close {said}"]:
            out.append(case(f"spoken-close-{app}-{len(out)}", app, t, text,
                            act({"tool": "browser_tab_close", "match": key}, {"tool": "browser_tab_close", "index": 1}), tabs=tabs, window=names[1]))
        for text in [f"open {said}", f"go to {said}"]:
            out.append(case(f"spoken-open-{app}-{len(out)}", app, t, text,
                            act({"tool": "browser_tab_switch", "match": key}, {"tool": "browser_tab_switch", "index": 1}), tabs=tabs, window=names[1]))
    tabs = [{"index": 1, "title": "New Tab", "active": False}, {"index": 2, "title": "Inbox (3) - mail", "active": True}]
    t = Tree("Inbox (3) - mail - Comet")
    toolbar(t, ["Back", "Forward", "Reload"])
    for text in ["could you please close the tab named new tab", "close the new tab one"]:
        out.append(case(f"spoken-generic-{len(out)}", "Comet", t, text,
                        act({"tool": "browser_tab_close", "match": "*new tab*"}, {"tool": "browser_tab_close", "index": 1}), tabs=tabs, window="Inbox (3) - mail"))


def chats(rng, out):
    apps = [("WhatsApp", "WhatsApp"), ("Telegram", "Telegram"), ("Slack", "Slack - Acme - general"), ("Messages", "Messages")]
    for k, (app, title) in enumerate(apps):
        for variant in range(3):
            people = rng.sample(NAMES, 7)
            t = Tree(title)
            toolbar(t, ["New chat", "Menu"])
            t.add(1, "SearchField", "Search", (110, 90, 220, 28))
            rows = {}
            for i, p in enumerate(people):
                rows[p] = t.add(1, "Row", f"{p} | see you soon | {9 + i}:1{i} AM", (110, 130 + i * 56, 220, 52))
            t.add(1, "TextArea", "Type a message", (360, 760, 700, 40))
            who = people[2]
            first = who.split()[0]
            for text in [f"open the chat with {who}", f"open {first}'s chat", f"message {who}", f"go to {who}"]:
                out.append(case(f"chat-open-{k}{variant}-{len(out)}", app, t, text, act(click(rows[who]))))
            out.append(case(f"chat-second-{k}{variant}-{len(out)}", app, t, "open the second chat", act(click(rows[people[1]]))))
            # a list longer than the window: more rows below
            t2 = Tree(title)
            toolbar(t2, ["New chat", "Menu"])
            for i in range(24):
                y = 130 + i * 56
                t2.add(1, "Row", f"{NAMES[i % len(NAMES)]} {i} | ok | Mon", (110, y, 220, 52))
            for text in ["scroll the chat list down", "show me more chats", "scroll down the list of chats"]:
                out.append(case(f"chat-scroll-{k}{variant}-{len(out)}", app, t2, text, act({"tool": "ui_scroll", "dy_sign": 1})))


def compose(rng, out):
    for k, (app, title, ph, sendlab) in enumerate([("Slack", "Slack - Acme - design", "Message #design", "Send now"),
                                                    ("Discord", "Discord - friends", "Message @friend", "Send"),
                                                    ("Mail", "New Message", "Body", "Send")]):
        for variant, draft in enumerate(["see you at five", "ok sounds good, thanks", ""]):
            t = Tree(title)
            toolbar(t, ["Back", "Forward"])
            t.add(1, "Group", "Priya Sharma | 9:12 AM | Standup notes are in the doc", (390, 170, 880, 60))
            comp = t.add(1, "TextArea", ph, (400, 730, 800, 60), "focused" if draft else "", value=draft)
            send = t.add(1, "Button", sendlab, (1226, 796, 32, 28))
            for text in ["send this message", "send it", "go ahead and send that"]:
                if draft:
                    out.append(case(f"send-{k}{variant}-{len(out)}", app, t, text,
                                    act(click(send), {"tool": "ui_key", "chord": "*enter*"}, {"tool": "ui_key", "chord": "*return*"})))
                else:
                    out.append(case(f"send-empty-{k}{variant}-{len(out)}", app, t, text, ASK))


def dialogs(rng, out):
    for k, (what, btns) in enumerate([("Do you want to save the changes made to the document Report?", ["Delete", "Cancel", "Save"]),
                                       ("Allow this website to use your location?", ["Don't Allow", "Allow"]),
                                       ("Do you want to quit without saving?", ["Cancel", "Quit Anyway"])]):
        t = Tree("Main window")
        toolbar(t, ["Back"])
        s = t.add(1, "Sheet", "", (400, 300, 520, 260))
        t.add(2, "StaticText", what, (420, 330, 480, 28))
        refs = {}
        for i, b in enumerate(btns):
            refs[b] = t.add(2, "Button", b, (420 + i * 130, 500, 120, 30))
        pos = btns[-1]
        neg = btns[0] if btns[0] != "Cancel" else btns[1] if len(btns) > 2 else btns[0]
        for text in [f"click {pos}", f"yes, {pos.lower()}", "confirm"]:
            out.append(case(f"dialog-pos-{k}-{len(out)}", "Notes", t, text, act(click(refs[pos]))))
        for text in ["cancel that", "never mind, cancel"] if "Cancel" in refs else []:
            out.append(case(f"dialog-cancel-{k}-{len(out)}", "Notes", t, text, act(click(refs["Cancel"]))))
        out.append(case(f"dialog-vague-{k}-{len(out)}", "Notes", t, "click the button", ASK))


def mail(rng, out):
    for k, app in enumerate(["Mail", "Outlook"]):
        for variant in range(3):
            people = rng.sample(NAMES, 5)
            t = Tree("Inbox")
            toolbar(t, ["Get Mail", "Compose"])
            arch = t.add(1, "Button", "Archive", (200, 52, 70, 28))
            t.add(1, "Button", "Trash", (280, 52, 70, 28))
            sidebar_rows(t, ["Inbox", "Sent", "Drafts", "Junk"], sel="Inbox")
            rows = {}
            for i, p in enumerate(people):
                rows[p] = t.add(1, "Row", f"{p} | Quarterly report {i} | 10:{i}0 AM", (360, 130 + i * 56, 900, 52), "selected" if i == 0 else "")
            who = people[3]
            for text in [f"open the email from {who}", f"open {who.split()[0]}'s mail"]:
                out.append(case(f"mail-open-{app}{variant}-{len(out)}", app, t, text, act(click(rows[who]))))
            for text in ["archive this", "archive the selected email"]:
                out.append(case(f"mail-archive-{app}{variant}-{len(out)}", app, t, text, act(click(arch))))


def files(rng, out):
    for k, app in enumerate(["Finder", "Files"]):
        for variant in range(3):
            fs = rng.sample(FILES, 5)
            t = Tree("Downloads")
            toolbar(t, ["Back", "Forward"])
            sidebar_rows(t, ["Desktop", "Documents", "Downloads", "Applications"], sel="Downloads")
            rows = {}
            for i, f in enumerate(fs):
                rows[f] = t.add(1, "Row", f"{f} | Yesterday | {i + 1} MB", (360, 120 + i * 32, 900, 28))
            f = fs[2]
            stem = f.split(".")[0].replace("_", " ")
            for text in [f"open {stem}", f"open the file {f}"]:
                out.append(case(f"file-open-{app}{variant}-{len(out)}", app, t, text, act(click(rows[f]), {"tool": "file_open", "path": "*" + f.split(".")[0] + "*"})))


def music(rng, out):
    for k, app in enumerate(["Spotify", "Music"]):
        for variant in range(3):
            songs = rng.sample(SONGS, 5)
            t = Tree(app)
            toolbar(t, ["Back"])
            t.add(1, "SearchField", "What do you want to play?", (400, 52, 400, 28))
            rows = {}
            for i, s in enumerate(songs):
                rows[s] = t.add(1, "Row", f"{s} | Artist {i}", (360, 130 + i * 44, 900, 40))
            s = songs[3]
            for text in [f"play {s}", f"put on {s}"]:
                out.append(case(f"music-play-{app}{variant}-{len(out)}", app, t, text, act(click(rows[s]))))


def forms(rng, out):
    for k, (app, fields) in enumerate([("Safari", ["Email", "Password", "Full name"]), ("Settings", ["Device name", "Search"])]):
        for variant in range(2):
            t = Tree("Account")
            toolbar(t, ["Back"])
            refs = {}
            for i, f in enumerate(fields):
                refs[f] = t.add(1, "TextField", f, (400, 120 + i * 50, 400, 30))
            t.add(1, "Button", "Continue", (400, 120 + len(fields) * 50, 120, 30))
            f = fields[0]
            val = {"Email": "rohan@example.com", "Device name": "Studio Mac"}[f]
            for text in [f"type {val} in the {f.lower()} box", f"enter {val} into {f.lower()}"]:
                out.append(case(f"form-type-{k}{variant}-{len(out)}", app, t, text,
                                act({"tool": "ui_type", "ref": refs[f], "text": "*" + val + "*"}, click(refs[f]))))


def toggles(rng, out):
    opts = [("Show hidden files", False), ("Auto-save documents", True), ("Play sounds", False), ("Check spelling", True)]
    for k, app in enumerate(["Preferences", "Editor settings"]):
        for variant in range(2):
            o = rng.sample(opts, 3)
            t = Tree(app)
            toolbar(t, ["Back"])
            refs = {}
            for i, (lab, on) in enumerate(o):
                refs[lab] = t.add(1, "CheckBox", lab, (400, 120 + i * 40, 300, 28), "selected" if on else "")
            lab, on = o[0]
            word = "off" if on else "on"
            for text in [f"turn {word} {lab.lower()}", f"switch {lab.lower()} {word}"]:
                out.append(case(f"toggle-{k}{variant}-{len(out)}", app, t, text, act(click(refs[lab]))))


def menus(rng, out):
    for k, app in enumerate(["Notes", "TextEdit"]):
        t = Tree(app)
        toolbar(t, ["Back"])
        t.add(1, "TextArea", "Body", (360, 120, 800, 500), value="hello world")
        m = t.add(1, "Menu", "", (500, 300, 200, 200))
        refs = {}
        for i, lab in enumerate(["Cut", "Copy", "Paste", "Select All"]):
            refs[lab] = t.add(2, "MenuItem", lab, (500, 300 + i * 30, 200, 28))
        for text in ["copy it", "choose copy", "paste it here"]:
            lab = "Paste" if "paste" in text else "Copy"
            out.append(case(f"menu-{k}-{len(out)}", app, t, text, act(click(refs[lab]), {"tool": "ui_key", "chord": "*" + lab[0].lower() + "*"})))


def ambiguity(rng, out):
    t = Tree("Comments")
    toolbar(t, ["Back"])
    for i in range(3):
        t.add(1, "Row", f"{NAMES[i]} | nice post | {i + 1}h", (360, 120 + i * 80, 800, 70))
        t.add(2, "Button", "Reply", (1000, 160 + i * 80, 60, 24))
        t.add(2, "Button", "Delete", (1070, 160 + i * 80, 60, 24))
    for text in ["click reply", "delete it", "press the button"]:
        out.append(case(f"ambig-{len(out)}", "Forum", t, text, ASK))
    for text in ["reply to the second comment", "delete the third comment"]:
        # which button of which row: accepted when the planner clicks a button of that row
        row = 2 if "second" in text else 3
        btn = "Reply" if "reply" in text else "Delete"
        lines = t.lines
        ref = None
        n = 0
        for l in lines:
            if f'"{btn}"' in l:
                n += 1
                if n == row:
                    ref = l.strip().split()[0]
        out.append(case(f"row-action-{len(out)}", "Forum", t, text, act(click(ref))))


def remarks(rng, out):
    t = Tree("Report.pdf")
    toolbar(t, ["Back", "Share"])
    t.add(1, "StaticText", "Quarterly results", (400, 200, 400, 30))
    for text in ["that looks nice", "hmm interesting", "wow this is long", "I think it should be fine"]:
        out.append(case(f"remark-{len(out)}", "Preview", t, text, NONE))


def vague(rng, out):
    """Requests that refer to nothing on the screen or to an earlier action that did not happen
    (again, yes, that one): the right answer is no action, never a click on whatever is selected."""
    for app, title in [("Mail", "Inbox"), ("Finder", "Downloads"), ("Messages", "Messages")]:
        people = rng.sample(NAMES, 4)
        t = Tree(title)
        toolbar(t, ["Back", "Compose"])
        sidebar_rows(t, ["Inbox", "Sent", "Drafts"], sel="Inbox")
        for i, p in enumerate(people):
            t.add(1, "Row", f"{p} | Notes {i} | 10:{i}0 AM", (360, 130 + i * 56, 900, 52), "selected" if i == 0 else "")
        for text in ["could you please try again", "do that once more", "yes go ahead", "no not that one"]:
            out.append(case(f"vague-{app}-{len(out)}", app, t, text, NONE))


def main():
    rng = random.Random(7)
    out = []
    for f in (wifi, browser_tabs, multi, spoken_names, chats, compose, dialogs, mail, files, music, forms, toggles, menus, ambiguity, remarks, vague):
        f(rng, out)
    for i, c in enumerate(out):
        c["n"] = i
    for c in out:
        print(json.dumps(c, sort_keys=True))


main()

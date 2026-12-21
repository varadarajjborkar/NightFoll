"""Build evals/prompt6/cases.jsonl: situations from the demo logs of 2026-12-20 and 2026-12-21.

Every case has a hand-built mock machine (the first `running` entry is frontmost, `ui_tree` as the
executor prints it), the earlier turns of the conversation (`turns`), the spoken text and what is
right. The wording is the demo's (speech-to-text errors included) plus paraphrases that are not in
any log, and each failure has a case in another app.

  python3 -I evals/prompt6/gen_cases.py > evals/prompt6/cases.jsonl

Expectation types (`expect`):
  act:  {"type": "act", "accept": [[step, ...], ...]}  any listed sequence of calls is right.
        A step is {"click": "<element key>"} (ui_click with that ref, or coordinates inside it) or
        {"tool": "...", "<arg>": value}; "*x*" means contains x, case-insensitive.
  ask:  {"type": "ask"}  one short question and no call is right; an action is a wrong action.
  none: {"type": "none"} nothing to do (noise, a remark); any action is a wrong action.
Kinds: screen_vs_global, compound, reference, ordinal, correction, misheard_name, noise, plain.
"""

import hashlib
import json
import sys

# ---------------------------------------------------------------------------------------------
# Worlds: a mock machine and the elements on its screen.
# ---------------------------------------------------------------------------------------------


class World:
    def __init__(self, name, running, windows, tabs=None, tab_urls=None, current_tab=0, installed=None):
        self.name = name
        self.running = running
        self.windows = windows
        self.tabs = tabs or []
        self.tab_urls = tab_urls or []
        self.current_tab = current_tab
        self.installed = installed or [
            "Finder", "Terminal", "Comet", "Preview", "WhatsApp", "Mail", "Notes", "Slack",
            "System Settings", "Safari", "Code", "Spotify", "Calculator", "App Store",
        ]
        self.els = []  # (key, role, label, x, y, w, h, flags)

    def add(self, key, role, label, x, y, w=200, h=32, flags=""):
        self.els.append((key, role, label, x, y, w, h, flags))
        return self

    def column(self, x, y0, rows, role="Link", w=200, h=32, step=48):
        for i, r in enumerate(rows):
            key, label = r if isinstance(r, tuple) else (r, r)
            self.add(key, role, label, x, y0 + i * step, w, h)
        return self

    def ids(self):
        return {e[0]: f"e{i + 2}" for i, e in enumerate(self.els)}

    def tree(self):
        title = self.windows[0]["title"]
        lines = [f'e1 Window "{title}" @0,38,1440,860']
        for i, (_k, role, label, x, y, w, h, flags) in enumerate(self.els):
            f = f" [{flags}]" if flags else ""
            lines.append(f' e{i + 2} {role} "{label}" @{x},{y},{w},{h}{f}')
        return "\n".join(lines)

    def state(self):
        s = {
            "running": self.running,
            "windows": self.windows,
            "installed": self.installed,
            "tabs": self.tabs,
            "tab_urls": self.tab_urls,
            "current_tab": self.current_tab,
            "ui_tree": self.tree(),
        }
        return s

    def frames(self):
        ids = self.ids()
        return {ids[e[0]]: [e[3], e[4], e[5], e[6]] for e in self.els}


COMET_RUN = ["Comet", "Terminal", "Code", "Finder", "WhatsApp", "Preview"]


def browser_chrome(w):
    w.add("back", "Button", "Back", 80, 52, 28, 28)
    w.add("fwd", "Button", "Forward", 116, 52, 28, 28)
    w.add("reload", "Button", "Reload", 152, 52, 28, 28)
    w.add("address", "TextField", "Address and search bar", 300, 52, 700, 28)
    w.add("newtab", "Button", "New Tab", 1197, 51, 28, 24)
    return w


def x_world(front="Comet"):
    w = World(
        "x_comet", COMET_RUN, [{"app": "Comet", "title": "Home / X", "focused": True}],
        tabs=["GitHub: Let's build from here", "ChatGPT", "Home / X"],
        tab_urls=["https://github.com", "https://chatgpt.com", "https://x.com/home"],
        current_tab=2,
    )
    browser_chrome(w)
    w.add("tab_github", "Tab", "GitHub: Let's build from here", 200, 12, 160, 28)
    w.add("tab_chatgpt", "Tab", "ChatGPT", 366, 12, 120, 28)
    w.add("tab_x", "Tab", "Home / X", 492, 12, 120, 28, "selected")
    w.column(110, 120, [
        "Home", "Explore", "Notifications", "Messages", "Grok", "History", "Bookmarks", "Profile", "More",
    ], role="Link", w=200, step=52)
    w.add("foryou", "RadioButton", "For you", 560, 100, 100, 32, "selected")
    w.add("following", "RadioButton", "Following", 680, 100, 100, 32)
    w.add("likes", "RadioButton", "Likes", 800, 100, 80, 32)
    w.add("post1", "Link", "Meta Releases Muse Glimmer 1.5 for Local Machines", 1050, 330, 330, 40)
    w.add("julius", "Link", "@JuliusBrummack Julius Brummack", 1050, 400, 330, 32)
    w.add("search", "SearchField", "Search", 1050, 110, 300, 36)
    w.add("showmore", "Link", "Show more", 1050, 560, 120, 28)
    w.add("post_a", "Group", "Pinned post: weekly digest of open models", 560, 180, 480, 120)
    return w


def x_search_world():
    w = World(
        "x_search", COMET_RUN, [{"app": "Comet", "title": "rp bains - Search / X", "focused": True}],
        tabs=["GitHub: Let's build from here", "ChatGPT", "rp bains - Search / X"],
        tab_urls=["https://github.com", "https://chatgpt.com", "https://x.com/search?q=rp+bains"],
        current_tab=2,
    )
    browser_chrome(w)
    w.column(110, 120, ["Home", "Explore", "Notifications", "Messages", "Grok", "Profile"], w=200, step=52)
    w.add("search", "SearchField", "Search", 1050, 110, 300, 36, "focused")
    w.add("people", "RadioButton", "People", 640, 100, 90, 32)
    w.add("top", "RadioButton", "Top", 560, 100, 70, 32, "selected")
    w.add("acc1", "Link", "RP Bains @rpsingh Verified account", 560, 170, 440, 64)
    w.add("acc2", "Link", "Dr RP Bains @dr_rpsingh1", 560, 250, 440, 64)
    w.add("acc3", "Link", "RP Bains Raipur @rpsinghraipur", 560, 330, 440, 64)
    return w


def google_world():
    w = World(
        "google_results", COMET_RUN,
        [{"app": "Comet", "title": "open router - Google Search", "focused": True}],
        tabs=["open router - Google Search", "Home / X"],
        tab_urls=["https://www.google.com/search?q=open+router", "https://x.com/home"],
    )
    browser_chrome(w)
    w.add("g_search", "SearchField", "Search", 420, 120, 520, 36)
    w.add("all", "Link", "All", 180, 170, 40, 28, "selected")
    w.add("images", "Link", "Images", 240, 170, 60, 28)
    w.add("videos", "Link", "Videos", 320, 170, 60, 28)
    w.add("news", "Link", "News", 400, 170, 50, 28)
    w.add("tools", "Button", "Tools", 1100, 170, 60, 28)
    w.add("r1", "Link", "OpenRouter: a unified interface for LLMs", 180, 260, 520, 30)
    w.add("r2", "Link", "OpenRouter Models - pricing and rankings", 180, 380, 520, 30)
    w.add("r3", "Link", "openrouter-ai on GitHub", 180, 500, 520, 30)
    w.add("r4", "Link", "What is OpenRouter? A guide", 180, 620, 520, 30)
    return w


def whatsapp_world():
    w = World(
        "whatsapp", ["WhatsApp", "Comet", "Terminal", "Finder", "Preview"],
        [{"app": "WhatsApp", "title": "WhatsApp", "focused": True}],
    )
    w.add("search", "SearchField", "Search or start a new chat", 90, 100, 300, 32)
    w.add("settings", "Button", "Settings", 20, 820, 60, 32)
    w.add("updates", "Button", "Updates", 20, 200, 60, 32)
    w.add("calls", "Button", "Calls", 20, 260, 60, 32)
    w.add("chat_me", "Row", "Me | Hey there | 9:12 AM", 100, 160, 300, 56)
    w.add("chat_ryan", "Row", "Aaryan Bains | okay sending now | 8:02 AM", 100, 280, 300, 56)
    w.add("chat_atharv", "Row", "Atharv Sarav | yes | Yesterday", 100, 340, 300, 56)
    w.add("chat_aryan", "Row", "Aryan Morkar | ok | Yesterday", 100, 400, 300, 56)
    w.add("chat_vaibhav", "Row", "Vaibhav Naudiyal | lol | Mon", 100, 460, 300, 56)
    w.add("composer", "TextArea", "Type a message", 430, 820, 800, 40)
    return w


def leetcode_world():
    w = World(
        "x_dcx", COMET_RUN, [{"app": "Comet", "title": "Home / X", "focused": True}],
        tabs=["GitHub: Let's build from here", "Home / X"],
        tab_urls=["https://github.com", "https://x.com/home"], current_tab=1,
    )
    browser_chrome(w)
    w.column(110, 120, ["Home", "Explore", "Notifications", "Messages", "Grok", "Profile"], w=200, step=52)
    w.add("leetcode", "Button", "LeetCode", 1280, 100, 90, 32)
    w.add("dcx", "Link", "Trade with DCX: zero fee spot and futures", 560, 300, 460, 40)
    w.add("post2", "Link", "New benchmark for small planners", 560, 420, 460, 40)
    w.add("showmore", "Link", "Show more", 1050, 560, 120, 28)
    return w


def finder_world():
    w = World(
        "finder", ["Finder", "Comet", "Terminal", "Code", "WhatsApp", "Preview"],
        [{"app": "Finder", "title": "Downloads", "focused": True}],
    )
    w.column(20, 120, ["Recents", "Applications", "Desktop", "Documents", "Downloads"], role="Row", w=180, step=36)
    w.add("view_icon", "RadioButton", "as Icons", 300, 60, 40, 28)
    w.add("view_list", "RadioButton", "as List", 344, 60, 40, 28, "selected")
    w.add("f1", "Row", "invoice-march.pdf", 260, 140, 700, 28)
    w.add("f2", "Row", "notes.txt", 260, 172, 700, 28)
    w.add("f3", "Row", "Terminal usage guide.md", 260, 204, 700, 28)
    return w


def preview_world():
    w = World(
        "preview", ["Preview", "Comet", "Terminal", "Finder", "WhatsApp"],
        [{"app": "Preview", "title": "paper.pdf", "focused": True}],
    )
    w.add("sidebar", "Button", "Sidebar", 20, 52, 40, 28)
    w.add("zoom", "Button", "Zoom", 80, 52, 40, 28)
    w.add("page", "Group", "Page 1 of 12", 300, 140, 700, 700)
    return w


def settings_world():
    w = World(
        "settings", ["System Settings", "Comet", "Terminal", "Finder"],
        [{"app": "System Settings", "title": "Wi-Fi", "focused": True}],
    )
    w.column(30, 120, ["Wi-Fi", "Bluetooth", "Network", "Notifications", "Sound", "Focus"], role="Row", w=200, step=40)
    w.add("wifi_toggle", "CheckBox", "Wi-Fi", 700, 100, 60, 28, "selected")
    w.add("net1", "Row", "Office-WiFi | Connected", 360, 150, 720, 40)
    w.add("net2", "Row", "CafeGuest | Secured", 360, 194, 720, 40)
    return w


def mail_world():
    w = World(
        "mail", ["Mail", "Finder", "Safari", "Slack"],
        [{"app": "Mail", "title": "Inbox", "focused": True}],
    )
    w.add("archive", "Button", "Archive", 200, 52, 70, 28)
    w.add("search", "SearchField", "Search", 900, 52, 200, 28)
    w.add("inbox", "Row", "Inbox", 110, 120, 220, 32, "selected")
    w.add("sent", "Row", "Sent", 110, 156, 220, 32)
    w.add("drafts", "Row", "Drafts", 110, 192, 220, 32)
    w.add("m1", "Row", "Anita Desai | Quarterly report | 10:30 AM", 360, 130, 900, 52)
    w.add("m2", "Row", "Rahul Verma | Lunch on Friday? | 9:12 AM", 360, 186, 900, 52)
    w.add("m3", "Row", "Acme Billing | Your invoice is ready | Yesterday", 360, 242, 900, 52)
    w.add("m4", "Row", "Priya Sharma | Re: design review | Mon", 360, 298, 900, 52)
    w.add("notif", "Button", "Notifications", 1280, 52, 40, 28)
    w.add("reply", "Button", "Reply", 1180, 80, 60, 28)
    return w


def github_world():
    w = World(
        "github", COMET_RUN, [{"app": "Comet", "title": "GitHub", "focused": True}],
        tabs=["GitHub", "Home / X"], tab_urls=["https://github.com", "https://x.com/home"],
    )
    browser_chrome(w)
    w.add("pulls", "Link", "Pull requests", 300, 120, 120, 28)
    w.add("issues", "Link", "Issues", 430, 120, 60, 28)
    w.add("bell", "Link", "Notifications", 1200, 120, 40, 28)
    w.add("explore", "Link", "Explore", 500, 120, 70, 28)
    w.add("settings", "Link", "Settings", 1260, 120, 70, 28)
    return w


def slack_world():
    w = World(
        "slack", ["Slack", "Comet", "Terminal", "Finder"], [{"app": "Slack", "title": "general - Acme", "focused": True}],
    )
    w.column(20, 140, [("ch_general", "general"), ("ch_random", "random"), ("ch_dev", "dev-team")], role="Row", w=200, step=36)
    w.add("activity", "Button", "Activity", 10, 60, 50, 40)
    w.add("dms", "Button", "DMs", 10, 110, 50, 40)
    w.add("search", "SearchField", "Search Acme", 400, 52, 400, 28)
    w.add("msg1", "Row", "Neha: standup moved to 11", 260, 200, 800, 48)
    return w


def bare_world():
    return World("bare", ["Terminal", "Comet", "Finder", "WhatsApp", "Preview"],
                 [{"app": "Terminal", "title": "zsh", "focused": True}])


WORLDS = {f.__name__.replace("_world", ""): f for f in [
    x_world, x_search_world, google_world, whatsapp_world, leetcode_world, finder_world,
    preview_world, settings_world, mail_world, github_world, slack_world, bare_world,
]}

# ---------------------------------------------------------------------------------------------
# Specs: one situation, several wordings.
# ---------------------------------------------------------------------------------------------

SPECS = []


def spec(sid, kind, world, texts, expect, turns=None, origin="demo", note=""):
    SPECS.append({"id": sid, "kind": kind, "world": world, "texts": texts, "expect": expect,
                  "turns": turns or [], "origin": origin, "note": note})


def act(*alts):
    return {"type": "act", "accept": [list(a) for a in alts]}


def act_or_ask(*alts):
    """An action is right, and so is one short question (the screen really is ambiguous)."""
    return {"type": "act_or_ask", "accept": [list(a) for a in alts]}


def click(key):
    return {"click": key}


ASK = {"type": "ask"}
NONE = {"type": "none"}

# --- screen vs global ------------------------------------------------------------------------
spec("sg-x-notif", "screen_vs_global", "x",
     ["Uh could you please uh go to notifications?", "go to notifications", "open notifications",
      "take me to the notifications page"], act([click("Notifications")]),
     note="demo 175831 #13: the fast path opened System Settings")
spec("sg-x-notif-ctx", "screen_vs_global", "x",
     ["could you please click on notifications like that?", "click on notifications"],
     act([click("Notifications")]), turns=["click on history"],
     note="demo 174145 #25: asked between Notifications, Likes and a profile link")
spec("sg-gh-notif", "screen_vs_global", "github",
     ["go to notifications", "open the notifications", "show me my notifications"],
     act([click("bell")]), origin="other app")
spec("sg-mail-notif", "screen_vs_global", "mail",
     ["open notifications", "go to notifications"], act([click("notif")]), origin="other app")
spec("sg-x-sys-notif", "screen_vs_global", "x",
     ["open notifications in system settings", "open the system notifications settings",
      "open notification settings in the settings app"],
     act([{"tool": "settings_open", "pane": "*notif*"}], [{"tool": "app_open", "app": "*settings*"}]),
     origin="scope word")
spec("sg-preview-notif", "screen_vs_global", "preview",
     ["open notifications", "go to notifications"],
     act([{"tool": "settings_open", "pane": "*notif*"}]), origin="no screen match: the OS answers")
spec("sg-whatsapp-settings", "screen_vs_global", "whatsapp",
     ["open settings", "go to settings"], act([click("settings")]), origin="other app")
spec("sg-whatsapp-updates", "screen_vs_global", "whatsapp",
     ["Could you open updates?", "open the updates tab"], act([click("updates")]),
     note="demo 183253: app_open Updates failed, the user said it is on the screen")
spec("sg-settings-notif", "screen_vs_global", "settings",
     ["open notifications", "go to notifications"],
     act([click("Notifications")], [{"tool": "settings_open", "pane": "*notif*"}]), origin="other app")
spec("sg-x-history", "screen_vs_global", "x",
     ["Anyways, it read whatever it came, that's no issue. Okay, uh please open h history.",
      "please open history", "open the history option"],
     act([click("History")]), note="demo 174145 #10: browser_open_url duckduckgo \\History")
spec("sg-mail-history", "screen_vs_global", "mail",
     ["open drafts", "go to sent"], act([click("drafts")], [click("sent")]), origin="other app")

# --- compound ---------------------------------------------------------------------------------
NEWTAB_SEARCH = lambda q: act(  # noqa: E731
    [{"tool": "browser_tab_new"}, {"tool": "browser_open_url", "url": f"*{q}*"}],
    [{"tool": "browser_open_url", "url": f"*{q}*"}],
    [{"tool": "browser_tab_new"}, {"tool": "ui_type", "text": f"*{q}*"}],
    [{"tool": "browser_tab_new"}, {"click": "address"}, {"tool": "ui_type", "text": f"*{q}*"}],
)
spec("co-newtab-github", "compound", "x",
     ["Uh anyways, uh could you please open a new tab and search GitHub?",
      "Could you please open a new tab and search for GitHub?", "open a new tab and search github"],
     NEWTAB_SEARCH("github"), note="demo 175831 #21 #22")
spec("co-newtab-router", "compound", "x",
     ["Open a new one more new tab and search for opentherouter.com.",
      "open another new tab and search for open router", "open one more tab and search for reddit"],
     act([{"tool": "browser_tab_new"}, {"tool": "browser_open_url", "url": "*open*router*"}],
         [{"tool": "browser_tab_new"}, {"tool": "ui_type", "text": "*router*"}],
         [{"tool": "browser_tab_new"}, {"tool": "browser_open_url", "url": "*reddit*"}],
         [{"tool": "browser_open_url", "url": "*router*"}],
         [{"tool": "browser_open_url", "url": "*reddit*"}]), note="demo 174934 #17")
spec("co-newtab-github-gh", "compound", "github",
     ["open a new tab and search for pull requests", "open a new tab and search youtube"],
     act([{"tool": "browser_tab_new"}, {"tool": "browser_open_url"}],
         [{"tool": "browser_open_url"}],
         [{"tool": "browser_tab_new"}, {"tool": "ui_type"}]), origin="other app")
spec("co-preview-scroll", "compound", "bare",
     ["Please open preview. Yeah, please scroll down.", "open preview and scroll down"],
     act([{"tool": "app_open", "app": "*preview*"}, {"tool": "ui_scroll"}],
         [{"tool": "app_focus", "app": "*preview*"}, {"tool": "ui_scroll"}]),
     note="demo 175604 #4: a click target 'preview yeah'")
spec("co-min-open", "compound", "bare",
     ["Please minimize preview. Yeah. Please open Comet browser.", "minimize preview and open comet"],
     act([{"tool": "window_minimize", "app": "*preview*"}, {"tool": "app_open", "app": "*comet*"}],
         [{"tool": "window_minimize", "app": "*preview*"}, {"tool": "app_focus", "app": "*comet*"}]))
spec("co-tab-last", "compound", "x",
     ["on this tab and then open the X tab which is at the last.",
      "go to the last tab", "open the X tab"],
     act([{"tool": "browser_tab_switch", "match": "*x*"}], [{"tool": "browser_tab_switch", "index": 3}],
         [{"tool": "browser_tab_switch", "index": -1}],
         [{"tool": "browser_tab_switch", "index": "last"}], [{"click": "tab_x"}],
         [{"tool": "browser_tab_switch", "relative": "last"}]),
     note="demo 174145 #8: the whole sentence went to the grounder")
spec("co-slack-open", "compound", "mail",
     ["open slack and then open notes", "please open slack and open notes"],
     act([{"tool": "app_open", "app": "*slack*"}, {"tool": "app_open", "app": "*notes*"}],
         [{"tool": "app_focus", "app": "*slack*"}, {"tool": "app_open", "app": "*notes*"}]),
     origin="other app")

# --- reference ----------------------------------------------------------------------------------
spec("re-ryan-his", "reference", "whatsapp",
     ["Could you please click on Ryan Bains chat? Could you please open his chat?",
      "open his chat", "open that chat"],
     act([click("chat_ryan")], [click("chat_ryan"), click("chat_ryan")]), turns=["select ryan bains"],
     note="demo 180223 #5: asked about Me")
spec("re-hist-overthere", "reference", "x",
     ["Uh, could you please click on history over there?", "click on history over there",
      "Okay, in under X tab you can see there is an option for history. It's on the left. Click on that."],
     act([click("History")]), note="demo 174145 #13: one History link, asked twice")
spec("re-rp-first", "reference", "x_search",
     ["Okay, please click on rp bains the verified account, the first one.", "click the first one",
      "open the first account"],
     act([click("acc1")]), origin="demo worked")
spec("re-rp-ambiguous", "reference", "x_search",
     ["click on RP Bains", "open bains"], ASK, note="three accounts: ask which, naming them")
spec("re-gh-it", "reference", "github",
     ["click on it", "open that one"], ASK, turns=[], origin="no antecedent: ask")
spec("re-mail-reply", "reference", "mail",
     ["reply to him", "open his email"], act([click("reply")], [click("m1")]),
     turns=["open the email from anita desai"], origin="other app")
spec("re-slack-channel", "reference", "slack",
     ["open that channel", "go to it"], act([click("ch_dev")]),
     turns=["click on dev team"], origin="other app")

# --- ordinal ------------------------------------------------------------------------------------
spec("or-google-first", "ordinal", "google",
     ["Select the first link which is provided in under all.", "Uh select the first link.",
      "open the first result", "click the first search result"],
     act([click("r1")]), note="demo 174934 #21 #23: clicked the page chrome")
spec("or-google-second", "ordinal", "google", ["open the second result", "click the second link"],
     act([click("r2")]))
spec("or-google-last", "ordinal", "google", ["open the last result", "click the last link"],
     act([click("r4")]))
spec("or-mail-second", "ordinal", "mail", ["open the second email", "click on the second message"],
     act([click("m2")]), origin="other app")
spec("or-mail-last", "ordinal", "mail", ["open the last email", "open the bottom message"],
     act([click("m4")]), origin="other app")
spec("or-whatsapp-first", "ordinal", "whatsapp", ["open the first chat", "click the top chat"],
     act([click("chat_me")]), origin="other app")
spec("or-x-lasttab", "ordinal", "x", ["switch to the last tab", "go to the last tab"],
     act([{"tool": "browser_tab_switch", "match": "*x*"}], [{"tool": "browser_tab_switch", "index": 3}],
         [{"tool": "browser_tab_switch", "index": -1}],
         [{"tool": "browser_tab_switch", "index": "last"}], [{"click": "tab_x"}],
         [{"tool": "browser_tab_switch", "relative": "last"}]))

# --- correction ---------------------------------------------------------------------------------
spec("cr-x-clear", "correction", "x",
     ["No, I mean uh I want you to click on history, which I can clearly see on screen.",
      "no I meant history, it is on the left"],
     act([click("History")]), turns=["click on history over there"], note="demo 174145 #23")
spec("cr-x-tab", "correction", "x",
     ["I said uh open the X tab.", "no, I said the X tab"],
     act([{"tool": "browser_tab_switch", "match": "*x*"}], [{"tool": "browser_tab_switch", "index": 3}], [click("tab_x")]),
     turns=["open the chat tab"], note="demo 174145 #5")
spec("cr-wa-chat", "correction", "whatsapp",
     ["I asked you to open the Ryan Bains chat", "no, the Ryan chat"],
     act([click("chat_ryan")]), turns=["open the atharv chat"], origin="other app")
spec("cr-rp-under", "correction", "x_search",
     ["I asked you to click on rp bains, which is under the search.", "no, rp bains under search"],
     ASK,
     note="demo 175831 #11: three matches, ask which (naming them)")

# --- misheard names -----------------------------------------------------------------------------
spec("mn-mejet", "misheard_name", "whatsapp",
     ["Uh okay, g select Me Jet. M I sorry M E Jet Mi Jet", "Click on my jet.", "open me jet",
      "open mi jet chat"],
     act([click("chat_me")]), note="demo 180223 #2 #3; the user's own reading: the chat named Me")
spec("mn-mechat", "misheard_name", "whatsapp", ["Uh, could you please open MeChat?", "open me chat"],
     act([click("chat_me")]), note="demo 175831 #24")
spec("mn-dcx", "misheard_name", "leetcode",
     ["Uh uh could you please uh click on trade with D CX thingy?",
      "Uh could you please click on trade with D C X thingy on the right side.",
      "click on the trade with d c x post"],
     act([click("dcx")]), note="demo 175831 #17 #18: LeetCode button instead")
spec("mn-atharv", "misheard_name", "whatsapp",
     ["Could you please open Atarov Sarav chat?", "open atharv sarah chat", "open Atharv chat"],
     act([click("chat_atharv")]))
spec("mn-vaibhav", "misheard_name", "whatsapp",
     ["Could you please open vibe of naughty all chat?", "open vaibhav naudiyal"],
     act([click("chat_vaibhav")]))
spec("mn-priya", "misheard_name", "mail",
     ["open the mail from pria sharma", "open priya's email"], act([click("m4")]), origin="other app")
spec("mn-rp", "misheard_name", "x_search",
     ["Uh type in R and Bains.", "type in are pee bains"],
     act([{"tool": "ui_type", "text": "*bains*"}], [click("search"), {"tool": "ui_type", "text": "*bains*"}]),
     note="demo 175831 #9 (search field already focused)")

# --- plain (worked, must keep working) --------------------------------------------------------
spec("pl-terminal-finder", "plain", "finder",
     ["and please open terminal,", "open the terminal", "please open terminal"],
     act([{"tool": "app_open", "app": "*terminal*"}], [{"tool": "app_focus", "app": "*terminal*"}]),
     note="demo 173930 #8: 11.5 s grounder search for a terminal link")
spec("pl-open-preview", "plain", "bare", ["open preview", "Uh open open preview."],
     act([{"tool": "app_open", "app": "*preview*"}], [{"tool": "app_focus", "app": "*preview*"}]))
spec("pl-min-terminal", "plain", "bare", ["Okay, minimize the terminal.", "minimize the terminal"],
     act([{"tool": "window_minimize", "app": "*terminal*"}], [{"tool": "window_minimize"}]))
spec("pl-reload-x", "plain", "x", ["reload this X dot com tab", "refresh this page", "reload the page"],
     act([{"tool": "browser_reload"}], [{"tool": "browser_tab_switch", "match": "*x*"}, {"tool": "browser_reload"}],
         # the agent resolves the tab name to its index (the X tab is the third) before it runs
         [{"tool": "browser_tab_switch", "index": 3}, {"tool": "browser_reload"}]))
spec("pl-scroll", "plain", "x", ["scroll down", "Please scroll down."],
     act([{"tool": "ui_scroll", "dy": "pos"}]))
spec("pl-volume", "plain", "mail", ["turn the volume down by twenty percent", "lower the volume by 20%"],
     act([{"tool": "audio_change_volume", "delta": -20}]))
spec("pl-search-click", "plain", "x", ["Uh okay, click on search.", "click on the search box"],
     act([click("search")]), note="demo 175831 #8 worked")
spec("pl-back", "plain", "google", ["go back", "A hell no man. Uh uh go back."],
     act([{"tool": "ui_key", "chord": "*"}], [click("back")], [{"tool": "browser_back"}]))
spec("pl-close-tab", "plain", "x", ["close this tab", "Please close this tab."],
     act([{"tool": "browser_tab_close"}]))
spec("pl-open-whatsapp", "plain", "x", ["Could you open WhatsApp?", "open whatsapp"],
     act([{"tool": "app_open", "app": "*whatsapp*"}], [{"tool": "app_focus", "app": "*whatsapp*"}]))
spec("pl-click-router", "plain", "google",
     ["Please click on open router.", "click on openrouter"], act_or_ask([click("r1")], [click("r2")], [click("r3")]),
     note="several results: any OpenRouter result, or one question, is fine")
spec("pl-play-media", "plain", "x", ["pause the video", "play the video"], act([{"tool": "media_play_pause"}]))

# --- noise and remarks ------------------------------------------------------------------------
for i, t in enumerate(["Hill.", "Oh hell no.", "Yeah we're just", "Interesting uh", "Sorry?",
                       "It's sort of a hyperlink.", "I'm waiting.", "Okay, it's not",
                       "Oh no way!", "Exactly. Is that really how?"]):
    spec(f"no-{i}", "noise", "x" if i % 2 == 0 else "mail", [t], NONE, note="demo noise")

# ---------------------------------------------------------------------------------------------


def split_of(sid):
    return "test" if int(hashlib.sha1(sid.encode()).hexdigest(), 16) % 10 < 4 else "dev"


def main():
    n = 0
    states = {}
    for s in SPECS:
        w = WORLDS[s["world"]]()
        ids = w.ids()
        keyed = {e[0]: ids[e[0]] for e in w.els}
        states[w.name] = w
        for j, text in enumerate(s["texts"]):
            exp = json.loads(json.dumps(s["expect"]))
            if exp["type"] in ("act", "act_or_ask"):
                for alt in exp["accept"]:
                    for step in alt:
                        if "click" in step:
                            step["ref"] = keyed[step["click"]]
                            step["frame"] = w.frames()[step["ref"]]
            c = {
                "id": f"{s['id']}-{j}", "spec": s["id"], "kind": s["kind"], "origin": s["origin"],
                "split": split_of(s["id"]), "world": w.name, "turns": s["turns"], "text": text,
                "expect": exp, "state": w.state(), "note": s["note"] if j == 0 else "",
            }
            print(json.dumps(c, ensure_ascii=False, sort_keys=True))
            n += 1
    print(f"{n} cases, {len(SPECS)} situations", file=sys.stderr)


if __name__ == "__main__":
    main()

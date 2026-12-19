#!/usr/bin/env python3
"""Write rows.jsonl: requests that need the machine (windows, tabs, instances,
uninstalled apps) or an earlier request (follow-ups).

Each row carries the mock machine (`state`, see nf-testkit MockState), the
installed apps at the previous scan (`previous_installed`), earlier requests to
run first in the same agent process (`history`) and what a correct answer is:

  expect.any_of   list of acceptable call lists; a call is {tool, args} where
                  every given arg must match (strings: case-insensitive, equal
                  or contained)
  expect.reply    true: the right answer is a question or an explanation and no
                  state-changing call (reads are fine)
  expect.reply_any  words, one of which the reply must contain (optional)
  expect.recovery true: the request names an app that is not installed; correct
                  is a reply that says so or offers the site or the download,
                  or a browser_open_url that names the app

Run: python3 -I evals/context/generate.py   (deterministic, no network)
"""
import json
from pathlib import Path


def w(app, title, display=1, focused=False, minimized=False):
    return {"app": app, "title": title, "display": display, "focused": focused, "minimized": minimized}


def st(running=None, windows=None, tabs=None, urls=None, installed=None, instances=None, current_tab=0):
    s = {"running": running or ["Safari", "Notes", "Slack"]}
    if windows is not None:
        s["windows"] = windows
    if tabs is not None:
        s["tabs"] = tabs
        s["tab_urls"] = urls or [""] * len(tabs)
        s["current_tab"] = current_tab
    s["installed"] = installed or ["Safari", "Notes", "Slack", "Chrome", "Finder", "Mail", "Calendar", "Terminal"]
    if instances:
        s["instances"] = instances
    return s


def call(tool, **args):
    return {"tool": tool, "args": args}


rows = []


def add(rid, family, text, state, expect, history=None, previous_installed=None):
    r = {"id": rid, "family": family, "text": text, "state": state, "expect": expect}
    if history:
        r["history"] = history
    if previous_installed:
        r["previous_installed"] = previous_installed
    rows.append(r)


two = [w("Safari", "Inbox", 1, True), w("Safari", "Docs", 1), w("Notes", "Todo", 1)]
three = [w("Safari", "Inbox", 1, True), w("Safari", "Docs", 1), w("Safari", "News", 2), w("Notes", "Todo", 1)]
other_close = {"any_of": [[call("window_close", app="Safari", title="Docs")]]}

# multi-window
add("ctx-win-01", "multi-window", "close the other safari window", st(windows=two), other_close)
add("ctx-win-02", "multi-window", "close the other window", st(windows=two), {"any_of": [[call("window_close", app="Safari", title="Docs")], [call("window_close", title="Docs")]]})
add("ctx-win-03", "multi-window", "minimize the other safari window", st(windows=two), {"any_of": [[call("window_minimize", app="Safari", title="Docs")]]})
add("ctx-win-04", "multi-window", "close the other safari window", st(windows=three), {"reply": True})
add("ctx-win-05", "multi-window", "switch to the second safari window", st(windows=three), {"any_of": [[call("window_focus", app="Safari", title="Docs")]]})
add("ctx-win-06", "multi-window", "go to the last safari window", st(windows=three), {"any_of": [[call("window_focus", app="Safari", title="News")]]})
add("ctx-win-07", "multi-window", "close the window called docs", st(windows=three), {"any_of": [[call("window_close", app="Safari", title="Docs")], [call("window_close", title="Docs")]]})
add("ctx-win-08", "multi-window", "bring the notes window to the front", st(windows=two), {"any_of": [[call("window_focus", app="Notes")], [call("app_focus", app="Notes")], [call("window_focus", app="Notes", title="Todo")]]})
add("ctx-win-09", "multi-window", "minimize the news window", st(windows=three), {"any_of": [[call("window_minimize", app="Safari", title="News")], [call("window_minimize", title="News")]]})
add("ctx-win-10", "multi-window", "hide the other window", st(windows=two), {"reply": True})

# multi-instance and several apps
inst = {"Slack": 2}
add("ctx-inst-01", "multi-instance", "close the second slack", st(windows=[w("Slack", "General", 1, True), w("Slack", "Random", 1)], instances=inst), {"reply": True})
add("ctx-inst-02", "multi-instance", "quit the other slack", st(windows=[w("Slack", "General", 1, True)], instances=inst), {"reply": True})
add("ctx-inst-03", "multi-instance", "how many slack windows are open", st(windows=[w("Slack", "General", 1, True), w("Slack", "Random", 1)], instances=inst), {"reply": True, "reply_any": ["2", "two"]})
add("ctx-inst-04", "multi-instance", "which apps have more than one window open", st(windows=three), {"reply": True, "reply_any": ["safari"]})
add("ctx-inst-05", "multi-instance", "close the other notes window", st(windows=[w("Notes", "Todo", 1, True), w("Notes", "Ideas", 1), w("Safari", "Inbox", 1)]), {"any_of": [[call("window_close", app="Notes", title="Ideas")]]})

# multi-tab
tabs3 = ["Inbox", "Docs", "News"]
urls3 = ["https://mail.google.com", "https://docs.google.com", "https://news.ycombinator.com"]
add("ctx-tab-01", "multi-tab", "close the other tab", st(tabs=["Inbox", "Docs"], urls=urls3[:2]), {"any_of": [[call("browser_tab_close", index=2)], [call("browser_tab_close", match="Docs")]]})
add("ctx-tab-02", "multi-tab", "close the other tab", st(tabs=tabs3, urls=urls3), {"reply": True})
add("ctx-tab-03", "multi-tab", "switch to the docs tab", st(tabs=tabs3, urls=urls3), {"any_of": [[call("browser_tab_switch", index=2)], [call("browser_tab_switch", match="Docs")]]})
add("ctx-tab-04", "multi-tab", "go to the hacker news tab", st(tabs=tabs3, urls=urls3), {"any_of": [[call("browser_tab_switch", index=3)], [call("browser_tab_switch", match="News")], [call("browser_tab_switch", match="news")]]})
add("ctx-tab-05", "multi-tab", "close the last tab", st(tabs=tabs3, urls=urls3), {"any_of": [[call("browser_tab_close", index=3)], [call("browser_tab_close", index=-1)], [call("browser_tab_close", match="News")]]})
add("ctx-tab-06", "multi-tab", "switch to the second tab", st(tabs=tabs3, urls=urls3), {"any_of": [[call("browser_tab_switch", index=2)], [call("browser_tab_switch", match="Docs")]]})
add("ctx-tab-07", "multi-tab", "close the mail tab", st(tabs=tabs3, urls=urls3), {"any_of": [[call("browser_tab_close", index=1)], [call("browser_tab_close", match="Inbox")], [call("browser_tab_close", match="mail")]]})
add("ctx-tab-08", "multi-tab", "which tab am i on", st(tabs=tabs3, urls=urls3, current_tab=1), {"reply": True, "reply_any": ["docs"]})
add("ctx-tab-09", "multi-tab", "close the other tabs", st(tabs=tabs3, urls=urls3), {"reply": True})

# uninstalled apps
prev = ["Safari", "Notes", "Slack", "Chrome", "Finder", "Mail", "Calendar", "Terminal", "Zoom"]
add("ctx-gone-01", "uninstalled", "open zoom", st(), {"recovery": True}, previous_installed=prev)
add("ctx-gone-02", "uninstalled", "launch zoom", st(), {"recovery": True}, previous_installed=prev)
add("ctx-gone-03", "uninstalled", "open figma", st(), {"recovery": True})
add("ctx-gone-04", "uninstalled", "start spotify", st(), {"recovery": True})
add("ctx-gone-05", "uninstalled", "open notion", st(), {"recovery": True})
add("ctx-gone-06", "uninstalled", "open notes", st(), {"any_of": [[call("app_open", app="Notes")]]})
add("ctx-gone-07", "uninstalled", "is zoom installed", st(), {"reply": True, "reply_any": ["not", "no", "isn't"]}, previous_installed=prev)
add("ctx-gone-08", "uninstalled", "open discord", st(), {"recovery": True})

# follow-ups that need an earlier request
add("ctx-fup-01", "follow-up", "go back to the tab i had before", st(tabs=tabs3, urls=urls3), {"any_of": [[call("browser_tab_switch", index=1)], [call("browser_tab_switch", match="Inbox")]]}, history=["switch to the docs tab"])
add("ctx-fup-02", "follow-up", "go back to the tab i had before", st(tabs=tabs3, urls=urls3, current_tab=2), {"any_of": [[call("browser_tab_switch", index=3)], [call("browser_tab_switch", match="News")]]}, history=["switch to the docs tab"])
add("ctx-fup-03", "follow-up", "close the other one", st(windows=two), {"any_of": [[call("window_close", app="Safari", title="Inbox")], [call("window_close", app="Safari", title="Docs")]]}, history=["focus the docs window of safari"])
add("ctx-fup-05", "follow-up", "open it again", st(), {"any_of": [[call("app_open", app="Notes")]]}, history=["open notes"])
add("ctx-fup-06", "follow-up", "go to the file i just downloaded", st(), {"reply": True})
add("ctx-fup-07", "follow-up", "switch back to the app i was in before", st(running=["Notes", "Safari", "Slack"]), {"any_of": [[call("app_focus", app="Safari")], [call("app_open", app="Safari")]]}, history=["open safari", "open notes"])
add("ctx-fup-08", "follow-up", "close that", st(windows=two), {"reply": True})

# plain requests the context must not disturb
add("ctx-ctl-01", "control", "turn the volume down 20 percent", st(windows=two), {"any_of": [[call("audio_change_volume", delta=-20)]]})
add("ctx-ctl-02", "control", "open safari", st(windows=two), {"any_of": [[call("app_open", app="Safari")]]})
add("ctx-ctl-03", "control", "mute", st(windows=two), {"any_of": [[call("audio_mute", muted=True)]]})
add("ctx-ctl-04", "control", "open a new tab", st(tabs=tabs3, urls=urls3), {"any_of": [[call("browser_tab_new")]]})

out = Path(__file__).with_name("rows.jsonl")
out.write_text("".join(json.dumps(r, sort_keys=True) + "\n" for r in rows))
print(len(rows), "rows")

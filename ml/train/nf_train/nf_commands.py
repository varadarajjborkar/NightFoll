"""Deterministic NightFoll command data for the planner, generated from spec/tools.json.

No model and no API is involved here: utterances come from templates and slot pools, targets come
from the tool contract, so every label is correct by construction. Open-weight paraphrasing is a
separate, optional step (paraphrase.py) that must preserve every slot value.

Conventions encoded here (the executor and agent workstreams must agree; see docs/training-plan.md):
  * Optional arguments are omitted unless the user said them ("close this tab" -> browser_tab_close {}).
  * Application arguments are the surface form the user spoke ("vs code", "Chrome"), the executor resolves aliases.
  * Relative volume or brightness without an amount uses DEFAULT_STEP; "a little" is SMALL_STEP; "a lot" is BIG_STEP.
  * Confirm-risk tools (system_lock, system_sleep) are still just called; the agent safety gate asks the user.
  * Requests that need a visible UI element ("click the Submit button") start with one ui_tree call.
  * Missing required details or genuinely ambiguous referents get a short clarifying question and no tool call.
  * Requests no tool can serve get a short text reply and no tool call.
"""

from __future__ import annotations

import hashlib
import json
import random
import re
from dataclasses import dataclass, field
from typing import Any, Callable

from .toolcalls import ToolCall, tool_index, validate_call

DEFAULT_STEP, SMALL_STEP, BIG_STEP = 10, 5, 25

MAC_APPS = ["Safari", "Mail", "Messages", "Calendar", "Notes", "Reminders", "Finder", "Terminal", "Preview", "Photos",
            "Music", "Maps", "FaceTime", "Xcode", "Pages", "Numbers", "Keynote", "System Settings", "Activity Monitor"]
WIN_APPS = ["Edge", "File Explorer", "Notepad", "Calculator", "Paint", "Task Manager", "Settings", "Word", "Excel",
            "PowerPoint", "Outlook", "Teams", "Windows Terminal", "PowerShell"]
COMMON_APPS = ["Chrome", "Firefox", "Slack", "Spotify", "Zoom", "Discord", "WhatsApp", "Notion", "Obsidian", "Figma",
               "Postman", "Telegram", "VLC", "Brave", "Arc", "Signal", "Trello", "Linear", "Docker", "Cursor",
               "VS Code", "vs code", "Visual Studio Code", "Google Chrome", "Microsoft Word", "chrome", "slack", "spotify"]

PANES = {
    "bluetooth settings": "bluetooth", "wifi settings": "wifi", "wi-fi settings": "wifi", "network settings": "network",
    "display settings": "displays", "sound settings": "sound", "notification settings": "notifications",
    "focus settings": "focus", "battery settings": "battery", "keyboard settings": "keyboard",
    "mouse settings": "mouse", "trackpad settings": "trackpad", "privacy settings": "privacy",
    "camera privacy": "privacy_camera", "microphone privacy": "privacy_microphone",
    "screen recording permissions": "privacy_screen_recording", "accessibility settings": "accessibility",
    "appearance settings": "appearance", "dock settings": "desktop_dock", "general settings": "general",
    "software update": "software_update", "storage settings": "storage", "user settings": "users",
    "date and time settings": "date_time", "language and region settings": "language_region", "printer settings": "printers",
}
SITES = ["github.com", "youtube.com", "gmail.com", "stackoverflow.com", "reddit.com", "wikipedia.org", "linkedin.com",
         "amazon.in", "flipkart.com", "news.ycombinator.com", "docs.python.org", "arxiv.org", "huggingface.co",
         "google.com", "maps.google.com", "calendar.google.com", "drive.google.com", "netflix.com", "x.com", "notion.so"]
BROWSERS = ["Chrome", "Safari", "Firefox", "Edge", "Brave", "Arc"]
DEVICES = ["AirPods", "AirPods Pro", "Bluetooth speaker", "headphones", "MacBook speakers", "external speakers", "HDMI",
           "JBL speaker", "Bose headphones", "built-in speakers", "laptop speakers", "monitor speakers", "Sony headphones"]
FOLDERS = {"downloads": "~/Downloads", "documents": "~/Documents", "desktop": "~/Desktop", "pictures": "~/Pictures",
           "music": "~/Music", "movies": "~/Movies", "home": "~"}
SEARCHES = ["resume", "invoice", "tax return", "meeting notes", "budget", "passport scan", "project proposal", "boarding pass",
            "thesis", "receipt", "presentation", "lecture slides", "report", "cv", "ticket"]
TAB_WORDS = ["gmail", "youtube", "github", "docs", "calendar", "stack overflow", "linkedin", "notion", "figma", "slack",
             "jira", "netflix", "wikipedia", "amazon", "maps", "twitter", "reddit", "drive"]
ORDINALS = {1: "first", 2: "second", 3: "third", 4: "fourth", 5: "fifth", 6: "sixth", 7: "seventh"}
KEYWORDS = {"command": "cmd", "cmd": "cmd", "control": "ctrl", "ctrl": "ctrl", "shift": "shift", "option": "alt",
            "alt": "alt", "windows": "win", "enter": "enter", "escape": "esc", "tab": "tab", "space": "space"}
TYPE_TEXTS = ["hello world", "see you at five", "thanks for the update", "meeting moved to tomorrow", "on my way",
              "sounds good to me", "please send the report", "happy birthday", "let's catch up soon", "ok done"]
NUM_WORDS = {0: "zero", 5: "five", 10: "ten", 15: "fifteen", 20: "twenty", 25: "twenty five", 30: "thirty", 35: "thirty five",
             40: "forty", 45: "forty five", 50: "fifty", 55: "fifty five", 60: "sixty", 65: "sixty five", 70: "seventy",
             75: "seventy five", 80: "eighty", 85: "eighty five", 90: "ninety", 95: "ninety five", 100: "one hundred"}

Utt = tuple[str, list[ToolCall]]


@dataclass
class Example:
    utterance: str
    kind: str  # calls | clarify | no_tool
    calls: list[ToolCall] = field(default_factory=list)
    text: str = ""  # assistant reply for clarify / no_tool
    category: str = ""
    platform: str = "macos"
    context: dict[str, Any] = field(default_factory=dict)

    def signature(self) -> str:
        """Canonical identity of the target behaviour, used for deduplication and the val split."""
        body = [(c.name, sorted((k, str(v)) for k, v in c.arguments.items())) for c in self.calls]
        return json.dumps([self.kind, body, self.text if self.kind != "calls" else ""], sort_keys=True)

    def target(self) -> dict[str, Any]:
        if self.kind == "calls":
            return {"kind": "calls", "calls": [{"name": c.name, "arguments": c.arguments} for c in self.calls]}
        return {"kind": self.kind, "text": self.text}


def _c(name: str, **args: Any) -> ToolCall:
    return ToolCall(name, args)


def _pick(rng: random.Random, xs: list) -> Any:
    return xs[rng.randrange(len(xs))]


def _opener(rng: random.Random) -> str:
    return _pick(rng, ["", "", "", "", "please ", "can you ", "could you ", "kindly ", "hey, ", "just ", "can you please ",
                       "would you ", "go ahead and ", "i want you to ", "i need you to "])


def _closer(rng: random.Random) -> str:
    return _pick(rng, ["", "", "", "", "", " please", " for me", " now", " right now", " thanks"])


def _wrap(rng: random.Random, core: str) -> str:
    return f"{_opener(rng)}{core}{_closer(rng)}".strip()


def _apps(platform: str) -> list[str]:
    return COMMON_APPS + (MAC_APPS if platform == "macos" else WIN_APPS)


def _dock(platform: str) -> str:
    return "Dock" if platform == "macos" else "taskbar"


# --------------------------------------------------------------------------- single-call generators
# each: (rng, platform) -> (utterance_core, [calls], category)

def g_app_open(rng, p):
    a = _pick(rng, _apps(p))
    return _pick(rng, [f"open {a}", f"launch {a}", f"start {a}", f"fire up {a}", f"bring up {a}", f"open the {a} app", f"open up {a}", f"run {a}"]), [_c("app_open", app=a)], "apps"


def g_app_quit(rng, p):
    a = _pick(rng, _apps(p))
    if rng.random() < 0.18:
        return _pick(rng, [f"force quit {a}", f"kill {a}", f"force close {a}", f"{a} is frozen, force quit it"]), [_c("app_quit", app=a, force=True)], "apps"
    return _pick(rng, [f"quit {a}", f"close {a}", f"exit {a}", f"shut down {a}", f"close the {a} app", f"quit out of {a}", f"stop {a}"]), [_c("app_quit", app=a)], "apps"


def g_app_focus(rng, p):
    a = _pick(rng, _apps(p))
    return _pick(rng, [f"switch to {a}", f"go to {a}", f"focus {a}", f"bring {a} to the front", f"show me {a}", f"take me to {a}"]), [_c("app_focus", app=a)], "apps"


def g_app_hide(rng, p):
    a = _pick(rng, _apps(p))
    return _pick(rng, [f"hide {a}", f"hide the {a} windows", f"get {a} out of the way", f"tuck away {a}"]), [_c("app_hide", app=a)], "apps"


def g_app_list(rng, p):
    return _pick(rng, ["what apps are running", "list running apps", "which apps are open right now", "show me the open applications", "what's running"]), [_c("app_list_running")], "apps"


def g_vol_get(rng, p):
    return _pick(rng, ["what's the volume", "what is the volume at", "how loud is it", "tell me the current volume", "check the volume level"]), [_c("audio_get_volume")], "audio"


def g_bright_get(rng, p):
    return _pick(rng, ["what's the brightness", "how bright is the screen", "check the brightness level", "tell me the current brightness"]), [_c("display_get_brightness")], "display"


def g_dark_get(rng, p):
    return _pick(rng, ["is dark mode on", "is dark mode enabled", "am i in dark mode", "which theme am i using, dark or light"]), [_c("display_get_dark_mode")], "display"


def g_toggle_get(rng, p):
    feats = {"wifi": ["wifi", "wi-fi"], "bluetooth": ["bluetooth"], "do_not_disturb": ["do not disturb", "dnd"], "airplane_mode": ["airplane mode", "flight mode"]}
    f = _pick(rng, list(feats))
    nm = _pick(rng, feats[f])
    return _pick(rng, [f"is {nm} on", f"is {nm} turned on", f"is {nm} enabled", f"check if {nm} is on", f"what's the {nm} status"]), [_c("system_get_toggle", feature=f)], "system"


def g_vol_set(rng, p):
    n = _pick(rng, list(NUM_WORDS))
    f = _pick(rng, [f"set the volume to {n} percent", f"set volume to {n}", f"volume to {n} percent", f"make the volume {n} percent",
                    f"put the volume at {n}", f"change the volume to {n}", f"set the sound level to {n} percent", f"volume {n}"])
    return f, [_c("audio_set_volume", percent=n)], "audio"


def g_vol_change(rng, p):
    n = _pick(rng, [5, 10, 15, 20, 25, 30, 40, 50])
    up = rng.random() < 0.5
    sign = 1 if up else -1
    if rng.random() < 0.55:
        verb = _pick(rng, ["turn the volume up", "increase the volume", "raise the volume", "volume up", "make it louder", "crank up the volume"]) if up else \
            _pick(rng, ["turn the volume down", "decrease the volume", "lower the volume", "volume down", "reduce the volume", "bring the volume down"])
        return f"{verb} by {n} percent" if rng.random() < 0.5 else f"{verb} {n} percent", [_c("audio_change_volume", delta=sign * n)], "audio"
    # no amount: defaults
    kind = _pick(rng, ["plain", "plain", "little", "lot"])
    step = {"plain": DEFAULT_STEP, "little": SMALL_STEP, "lot": BIG_STEP}[kind]
    if up:
        base = _pick(rng, ["turn the volume up", "volume up", "make it louder", "raise the volume", "increase the volume"])
        extra = {"plain": "", "little": " a little", "lot": " a lot"}[kind]
        if base == "make it louder":
            base = "make the volume louder" if kind != "plain" else base
    else:
        base = _pick(rng, ["turn the volume down", "volume down", "make it quieter", "lower the volume", "reduce the volume"])
        extra = {"plain": "", "little": " a little", "lot": " a lot"}[kind]
        if base == "make it quieter":
            base = "make the volume quieter" if kind != "plain" else base
    if base.startswith("make it") and kind == "plain":
        pass
    return base + extra, [_c("audio_change_volume", delta=sign * step)], "audio"


def g_mute(rng, p):
    if rng.random() < 0.7:
        return _pick(rng, ["mute", "mute the sound", "mute the audio", "silence the computer", "turn the sound off", "mute the volume", "mute my mac" if p == "macos" else "mute my pc"]), [_c("audio_mute", muted=True)], "audio"
    return _pick(rng, ["unmute", "unmute the sound", "turn the sound back on", "unmute the audio", "bring the sound back"]), [_c("audio_mute", muted=False)], "audio"


def g_out_dev(rng, p):
    d = _pick(rng, DEVICES)
    return _pick(rng, [f"switch the audio output to {d}", f"play sound through {d}", f"use {d} for audio", f"change the output device to {d}", f"send audio to {d}", f"switch sound to {d}"]), [_c("audio_set_output_device", device=d)], "audio"


def g_bright_set(rng, p):
    n = _pick(rng, list(NUM_WORDS))
    return _pick(rng, [f"set brightness to {n} percent", f"brightness to {n}", f"make the screen {n} percent bright", f"set the screen brightness to {n}", f"put brightness at {n} percent"]), [_c("display_set_brightness", percent=n)], "display"


def g_bright_change(rng, p):
    n = _pick(rng, [5, 10, 15, 20, 25, 30])
    up = rng.random() < 0.5
    s = 1 if up else -1
    if rng.random() < 0.5:
        v = _pick(rng, ["increase the brightness", "turn the brightness up", "raise the brightness", "make the screen brighter"]) if up else \
            _pick(rng, ["decrease the brightness", "turn the brightness down", "lower the brightness", "dim the screen"])
        return f"{v} by {n} percent", [_c("display_change_brightness", delta=s * n)], "display"
    v = _pick(rng, ["brighter", "turn the brightness up", "increase brightness"]) if up else _pick(rng, ["dim the screen", "turn the brightness down", "make it darker", "decrease brightness"])
    if v in ("make it darker",):
        v = "make the screen darker"
    return v, [_c("display_change_brightness", delta=s * DEFAULT_STEP)], "display"


def g_dark(rng, p):
    on = rng.random() < 0.6
    f = _pick(rng, ["turn on dark mode", "enable dark mode", "switch to dark mode", "go dark", "dark mode on", "use the dark theme"]) if on else \
        _pick(rng, ["turn off dark mode", "disable dark mode", "switch to light mode", "go back to light mode", "dark mode off", "use the light theme"])
    return f, [_c("display_set_dark_mode", enabled=on)], "display"


def g_night(rng, p):
    name = "night shift" if p == "macos" else "night light"
    on = rng.random() < 0.6
    f = _pick(rng, [f"turn on {name}", f"enable {name}", f"{name} on", f"switch {name} on"]) if on else _pick(rng, [f"turn off {name}", f"disable {name}", f"{name} off"])
    return f, [_c("display_set_night_light", enabled=on)], "display"


def g_toggle(rng, p):
    feats = {"wifi": ["wifi", "wi-fi"], "bluetooth": ["bluetooth"], "do_not_disturb": ["do not disturb", "dnd", "focus mode"], "airplane_mode": ["airplane mode", "flight mode"]}
    f = _pick(rng, list(feats))
    nm = _pick(rng, feats[f])
    on = rng.random() < 0.5
    if f in ("wifi", "bluetooth"):
        v = _pick(rng, [f"turn {'on' if on else 'off'} {nm}", f"{'enable' if on else 'disable'} {nm}", f"switch {nm} {'on' if on else 'off'}", f"{nm} {'on' if on else 'off'}"])
    else:
        v = _pick(rng, [f"turn {'on' if on else 'off'} {nm}", f"{'enable' if on else 'disable'} {nm}", f"{nm} {'on' if on else 'off'}", f"switch {'on' if on else 'off'} {nm}"])
    return v, [_c("system_toggle", feature=f, enabled=on)], "system"


def g_lock(rng, p):
    return _pick(rng, ["lock the screen", "lock my computer", "lock the mac" if p == "macos" else "lock the pc", "lock it", "lock the laptop"]), [_c("system_lock")], "system"


def g_sleep(rng, p):
    return _pick(rng, ["put the computer to sleep", "go to sleep", "sleep the mac" if p == "macos" else "sleep the pc", "put it to sleep", "sleep the laptop"]), [_c("system_sleep")], "system"


def g_screenshot(rng, p):
    if rng.random() < 0.5:
        return _pick(rng, ["take a screenshot", "screenshot", "capture the screen", "grab a screenshot", "take a screenshot of the screen"]), [_c("system_screenshot")], "system"
    return _pick(rng, ["take a screenshot of this window", "screenshot the front window", "capture this window", "take a window screenshot"]), [_c("system_screenshot", target="window")], "system"


def g_settings(rng, p):
    k = _pick(rng, list(PANES))
    return _pick(rng, [f"open {k}", f"show me {k}", f"take me to {k}", f"go to {k}", f"pull up the {k}", f"open the {k}"]), [_c("settings_open", pane=PANES[k])], "settings"


def g_dock_list(rng, p):
    d = _dock(p)
    return _pick(rng, [f"what's in the {d}", f"list the apps in my {d}", f"show me what's pinned to the {d}", f"what is pinned on the {d}"]), [_c("dock_list")], "dock"


def g_dock_remove(rng, p):
    a = _pick(rng, _apps(p))
    d = _dock(p)
    return _pick(rng, [f"remove {a} from the {d}", f"unpin {a} from the {d}", f"take {a} off the {d}", f"get rid of {a} in the {d}", f"delete {a} from the {d}"]), [_c("dock_remove", app=a)], "dock"


def g_dock_add(rng, p):
    a = _pick(rng, _apps(p))
    d = _dock(p)
    return _pick(rng, [f"add {a} to the {d}", f"pin {a} to the {d}", f"put {a} in the {d}", f"keep {a} in the {d}"]), [_c("dock_add", app=a)], "dock"


def g_win_list(rng, p):
    if rng.random() < 0.5:
        return _pick(rng, ["list my windows", "what windows are open", "show me all open windows"]), [_c("window_list")], "windows"
    a = _pick(rng, _apps(p))
    return _pick(rng, [f"list the {a} windows", f"what {a} windows are open", f"how many windows does {a} have"]), [_c("window_list", app=a)], "windows"


def g_win_focus(rng, p):
    a = _pick(rng, _apps(p))
    if rng.random() < 0.5:
        t = _pick(rng, ["budget", "inbox", "design review", "readme", "standup", "invoice", "notes"])
        return _pick(rng, [f"focus the {t} window in {a}", f"switch to the {a} window called {t}", f"bring the {t} window of {a} forward"]), [_c("window_focus", app=a, title=t)], "windows"
    return _pick(rng, [f"focus the {a} window", f"bring the {a} window to the front"]), [_c("window_focus", app=a)], "windows"


def _win_op(tool, verbs_front, verbs_app):
    def g(rng, p):
        if rng.random() < 0.5:
            return _pick(rng, verbs_front), [_c(tool)], "windows"
        a = _pick(rng, _apps(p))
        return _pick(rng, [v.format(a=a) for v in verbs_app]), [_c(tool, app=a)], "windows"
    return g


g_win_close = _win_op("window_close", ["close this window", "close the front window", "close the current window", "close the window"], ["close the {a} window", "close the window of {a}"])
g_win_min = _win_op("window_minimize", ["minimize this window", "minimize the front window", "minimize the window", "shrink this window to the dock"], ["minimize {a}", "minimize the {a} window"])
g_win_max = _win_op("window_maximize", ["maximize this window", "make this window full size", "maximize the window", "make the window bigger"], ["maximize {a}", "maximize the {a} window", "make {a} full screen"])


def g_win_display(rng, p):
    k = _pick(rng, ["next", "previous", "main", "1", "2", "3"])
    phr = {"next": ["to the next display", "to the next monitor"], "previous": ["to the previous display", "to the previous monitor"],
           "main": ["to the main display", "to my main screen"], "1": ["to display one", "to the first monitor"],
           "2": ["to display two", "to the second monitor", "to my second screen"], "3": ["to display three", "to the third monitor"]}
    return _pick(rng, ["move this window ", "send this window ", "move the front window ", "throw this window "]) + _pick(rng, phr[k]), [_c("window_move_to_display", display=k)], "windows"


def _br(rng):
    """Optional browser mention: returns (suffix_text, args)."""
    if rng.random() < 0.25:
        b = _pick(rng, BROWSERS)
        return f" in {b}", {"browser": b}
    return "", {}


def g_tab_list(rng, p):
    s, a = _br(rng)
    return _pick(rng, ["list my tabs", "what tabs are open", "show me all my open tabs", "which tabs do i have open"]) + s, [_c("browser_tab_list", **a)], "browser"


def g_tab_switch(rng, p):
    s, a = _br(rng)
    r = rng.random()
    if r < 0.4:
        i = _pick(rng, [1, 2, 3, 4, 5, 6])
        return _pick(rng, [f"switch to tab {i}", f"go to tab number {i}", f"go to the {ORDINALS[i]} tab", f"jump to tab {i}"]) + s, [_c("browser_tab_switch", index=i, **a)], "browser"
    if r < 0.5:
        return _pick(rng, ["go to the last tab", "switch to the last tab", "jump to the last tab"]) + s, [_c("browser_tab_switch", index=-1, **a)], "browser"
    if r < 0.62:
        rel = _pick(rng, ["next", "previous"])
        say = _pick(rng, {"next": ["go to the next tab", "next tab", "switch to the next tab"], "previous": ["go to the previous tab", "previous tab", "go back one tab"]}[rel])
        return say + s, [_c("browser_tab_switch", relative=rel, **a)], "browser"
    m = _pick(rng, TAB_WORDS)
    return _pick(rng, [f"switch to the {m} tab", f"go to my {m} tab", f"take me to the {m} tab", f"show the {m} tab"]) + s, [_c("browser_tab_switch", match=m, **a)], "browser"


def g_tab_close(rng, p):
    s, a = _br(rng)
    r = rng.random()
    if r < 0.5:
        return _pick(rng, ["close this tab", "close the current tab", "close that tab", "close the tab", "get rid of this tab"]) + s, [_c("browser_tab_close", **a)], "browser"
    if r < 0.75:
        i = _pick(rng, [1, 2, 3, 4, 5])
        return _pick(rng, [f"close tab {i}", f"close the {ORDINALS[i]} tab"]) + s, [_c("browser_tab_close", index=i, **a)], "browser"
    m = _pick(rng, TAB_WORDS)
    return _pick(rng, [f"close the {m} tab", f"close all {m} tabs", f"close tabs about {m}"]) + s, [_c("browser_tab_close", match=m, **a)], "browser"


def g_tab_new(rng, p):
    s, a = _br(rng)
    if rng.random() < 0.5:
        return _pick(rng, ["open a new tab", "new tab", "make a new tab", "open another tab"]) + s, [_c("browser_tab_new", **a)], "browser"
    u = _pick(rng, SITES)
    return _pick(rng, [f"open a new tab with {u}", f"new tab at {u}", f"open {u} in a new tab"]) + s, [_c("browser_tab_new", url=u, **a)], "browser"


def g_open_url(rng, p):
    u = _pick(rng, SITES)
    s, a = _br(rng)
    return _pick(rng, [f"go to {u}", f"open {u}", f"take me to {u}", f"navigate to {u}", f"pull up {u}"]) + s, [_c("browser_open_url", url=u, **a)], "browser"


def g_reload(rng, p):
    s, a = _br(rng)
    return _pick(rng, ["reload this page", "refresh the page", "reload the tab", "refresh this tab", "reload"]) + s, [_c("browser_reload", **a)], "browser"


def g_media(rng, p):
    r = rng.random()
    if r < 0.4:
        return _pick(rng, ["pause the music", "play the music", "pause", "play", "resume playback", "pause the video", "toggle playback", "stop the music", "play pause"]), [_c("media_play_pause")], "media"
    if r < 0.7:
        return _pick(rng, ["next song", "skip this song", "play the next track", "skip", "next track"]), [_c("media_next")], "media"
    return _pick(rng, ["previous song", "go back a song", "play the previous track", "previous track", "play the last song again"]), [_c("media_previous")], "media"


def g_camera(rng, p):
    return _pick(rng, ["open the camera", "open camera", "start the camera app", "launch the camera", "take a selfie"]), [_c("camera_open")], "camera"


def g_file_open(rng, p):
    k = _pick(rng, list(FOLDERS))
    return _pick(rng, [f"open my {k} folder", f"open the {k} folder", f"show me my {k}", f"open {k}"]), [_c("file_open", path=FOLDERS[k])], "files"


def g_file_reveal(rng, p):
    k = _pick(rng, list(FOLDERS))
    where = "Finder" if p == "macos" else "File Explorer"
    return _pick(rng, [f"reveal my {k} folder in {where}", f"show the {k} folder in {where}"]), [_c("file_reveal", path=FOLDERS[k])], "files"


def g_file_search(rng, p):
    q = _pick(rng, SEARCHES)
    if rng.random() < 0.3:
        n = _pick(rng, [3, 5, 10, 20])
        return _pick(rng, [f"find the top {n} files about {q}", f"search for {q} files and show {n} results"]), [_c("file_search", query=q, limit=n)], "files"
    return _pick(rng, [f"find my {q}", f"search for {q}", f"look for the {q} file", f"find files named {q}", f"where is my {q}"]), [_c("file_search", query=q)], "files"


def g_key(rng, p):
    mod_pool = ["command", "control", "option", "shift"] if p == "macos" else ["control", "alt", "shift", "windows"]
    r = rng.random()
    if r < 0.25:
        k = _pick(rng, ["enter", "escape", "tab", "space"])
        return _pick(rng, [f"press {k}", f"hit {k}", f"press the {k} key"]), [_c("ui_key", chord=KEYWORDS[k])], "ui"
    mods = rng.sample(mod_pool, 1 if rng.random() < 0.65 else 2)
    letter = _pick(rng, list("acvxzwtnsfqrp") + ["1", "2", "3"])
    spoken = " ".join(mods + [letter])
    chord = "+".join([KEYWORDS[m] for m in mods] + [letter])
    return _pick(rng, [f"press {spoken}", f"hit {spoken}", f"do {spoken}", f"press {' plus '.join(mods + [letter])}"]), [_c("ui_key", chord=chord)], "ui"


def g_type(rng, p):
    t = _pick(rng, TYPE_TEXTS)
    return _pick(rng, [f"type {t}", f"type out {t}", f"write {t}", f"enter the text {t}", f"type in {t}"]), [_c("ui_type", text=t)], "ui"


def g_ui_observe(rng, p):
    labels = ["Submit", "Send", "Save", "Cancel", "OK", "Sign in", "Next", "Download", "Accept", "Continue", "Search", "Share", "Done", "Log in", "Add to cart"]
    el = _pick(rng, labels)
    kind = _pick(rng, ["button", "button", "link", "tab"])
    return _pick(rng, [f"click the {el} {kind}", f"press the {el} {kind}", f"tap {el}", f"hit the {el} {kind} on the screen", f"click on {el}"]), [_c("ui_tree")], "ui"


SINGLE: list[tuple[str, Callable]] = [
    ("app_open", g_app_open), ("app_quit", g_app_quit), ("app_focus", g_app_focus), ("app_hide", g_app_hide), ("app_list", g_app_list),
    ("vol_get", g_vol_get), ("bright_get", g_bright_get), ("dark_get", g_dark_get), ("toggle_get", g_toggle_get), ("vol_set", g_vol_set), ("vol_change", g_vol_change), ("mute", g_mute), ("out_dev", g_out_dev),
    ("bright_set", g_bright_set), ("bright_change", g_bright_change), ("dark", g_dark), ("night", g_night),
    ("toggle", g_toggle), ("lock", g_lock), ("sleep", g_sleep), ("screenshot", g_screenshot), ("settings", g_settings),
    ("dock_list", g_dock_list), ("dock_remove", g_dock_remove), ("dock_add", g_dock_add),
    ("win_list", g_win_list), ("win_focus", g_win_focus), ("win_close", g_win_close), ("win_min", g_win_min), ("win_max", g_win_max), ("win_display", g_win_display),
    ("tab_list", g_tab_list), ("tab_switch", g_tab_switch), ("tab_close", g_tab_close), ("tab_new", g_tab_new), ("open_url", g_open_url), ("reload", g_reload),
    ("media", g_media), ("camera", g_camera), ("file_open", g_file_open), ("file_reveal", g_file_reveal), ("file_search", g_file_search),
    ("key", g_key), ("type", g_type), ("ui_observe", g_ui_observe),
]
# sampling weights: frequent daily commands get more mass than rare ones
WEIGHTS = {"app_open": 8, "app_quit": 5, "app_focus": 4, "app_hide": 1.5, "app_list": 1, "vol_get": 1, "bright_get": 0.7, "dark_get": 0.7, "toggle_get": 1.2, "vol_set": 5, "vol_change": 8, "mute": 3,
           "out_dev": 2, "bright_set": 3, "bright_change": 4, "dark": 3, "night": 1.5, "toggle": 6, "lock": 2, "sleep": 1.5, "screenshot": 3,
           "settings": 5, "dock_list": 1, "dock_remove": 3, "dock_add": 2, "win_list": 1, "win_focus": 2, "win_close": 3, "win_min": 2, "win_max": 2,
           "win_display": 2, "tab_list": 1.5, "tab_switch": 4, "tab_close": 4, "tab_new": 3, "open_url": 5, "reload": 2, "media": 5, "camera": 1,
           "file_open": 2, "file_reveal": 1, "file_search": 3, "key": 3, "type": 2, "ui_observe": 3}


# --------------------------------------------------------------------------- clarify and decline

CLARIFY: list[tuple[str, str, str]] = [
    # (utterance, question, category)
    ("turn it down", "Do you want the volume or the brightness lowered?", "clarify_referent"),
    ("turn it up", "Do you want the volume or the brightness raised?", "clarify_referent"),
    ("open it", "Which app or file should I open?", "clarify_referent"),
    ("close that", "Do you mean the window, the tab or the whole app?", "clarify_referent"),
    ("close it", "Should I close the window, the tab or quit the app?", "clarify_referent"),
    ("switch to the other one", "Which app or window do you mean?", "clarify_referent"),
    ("move it to the other screen", "Which window should I move?", "clarify_referent"),
    ("set the volume", "What volume level do you want?", "clarify_missing"),
    ("change the brightness", "What brightness level should I set?", "clarify_missing"),
    ("set the brightness", "What brightness level do you want?", "clarify_missing"),
    ("open an app", "Which app should I open?", "clarify_missing"),
    ("launch something", "Which app should I launch?", "clarify_missing"),
    ("quit the app", "Which app should I quit?", "clarify_missing"),
    ("go to the website", "Which website should I open?", "clarify_missing"),
    ("open a file", "Which file or folder should I open?", "clarify_missing"),
    ("find the file", "What should I search for?", "clarify_missing"),
    ("search for it", "What should I search for?", "clarify_missing"),
    ("switch the output", "Which audio device should I switch to?", "clarify_missing"),
    ("change the audio device", "Which audio device do you want?", "clarify_missing"),
    ("remove it from the dock", "Which app should I remove from the Dock?", "clarify_missing"),
    ("add it to the dock", "Which app should I add to the Dock?", "clarify_missing"),
    ("open the settings for it", "Which settings pane do you want?", "clarify_missing"),
    ("switch to that tab", "Which tab do you mean?", "clarify_referent"),
    ("type it", "What should I type?", "clarify_missing"),
    ("type something", "What should I type?", "clarify_missing"),
    ("press the shortcut", "Which key combination should I press?", "clarify_missing"),
    ("do the thing", "Sorry, what would you like me to do?", "clarify_vague"),
    ("fix it", "What would you like me to fix?", "clarify_vague"),
    ("can you help me", "Sure, what do you need?", "clarify_vague"),
    ("change it", "What should I change?", "clarify_vague"),
    ("set it to fifty", "What should I set to fifty, the volume or the brightness?", "clarify_referent"),
    ("a bit more", "A bit more of what, volume or brightness?", "clarify_referent"),
    ("move the window", "Which display should I move it to?", "clarify_missing"),
    ("close the tabs", "Which tabs should I close?", "clarify_missing"),
]

NO_TOOL: list[tuple[str, str]] = [
    ("what's the capital of france", "Paris. I can't browse, but that one I know."),
    ("tell me a joke", "I mostly control your computer. Ask me to open or change something."),
    ("what's the weather today", "I can't check the weather. I can open a weather site if you like."),
    ("send an email to my manager", "I can't send messages for you yet."),
    ("order a pizza", "I can't place orders."),
    ("set an alarm for six am", "I can't set alarms yet."),
    ("remind me to call mom", "I can't create reminders yet."),
    ("what time is it", "I can't read the clock out yet. Check the menu bar."),
    ("who are you", "I'm NightFoll, I do things on your computer when you ask."),
    ("thank you", "You're welcome."),
    ("good morning", "Good morning."),
    ("never mind", "Okay."),
    ("cancel that", "Okay, nothing was changed."),
    ("don't close safari", "Okay, I'll leave it open."),
    ("don't mute it", "Okay, leaving the sound on."),
    ("what does the close button do", "It closes the window. I won't touch anything."),
    ("how do i quit an app", "Say quit and the app name, and I'll do it."),
    ("delete all my files", "I can't delete files. That is too risky for me to do."),
    ("format the hard drive", "I can't do that."),
    ("write me a poem", "I can't write long text, I control your computer."),
    ("call my friend", "I can't place calls."),
    ("buy this on amazon", "I can't make purchases."),
    ("translate this to hindi", "I can't translate yet."),
    ("what is two plus two", "Four."),
    ("how are you", "Ready when you are."),
    ("play some music on youtube", "I can open youtube.com for you, but I can't pick a song. Want that?"),
]


# --------------------------------------------------------------------------- noise and assembly

def to_stt_style(utt: str, rng: random.Random) -> str:
    """Make a typed command look like a raw STT transcript: casing and punctuation vary, numbers sometimes spoken."""
    s = utt
    if rng.random() < 0.35:
        def repl(m):
            n = int(m.group(0))
            return NUM_WORDS.get(n, m.group(0))
        s = re.sub(r"\b\d+\b", repl, s)
    r = rng.random()
    if r < 0.5:
        s = s.lower()
    elif r < 0.75:
        s = s[:1].upper() + s[1:] + _pick(rng, [".", "", "."])
    if rng.random() < 0.08:
        s = _pick(rng, ["uh ", "um ", "okay so ", "so ", "hey nightfoll ", "nightfoll ", "ok nightfoll "]) + s
    return s.strip()


def gen_single(rng: random.Random, platform: str) -> Example:
    names = [n for n, _ in SINGLE]
    weights = [WEIGHTS[n] for n in names]
    name = rng.choices(names, weights)[0]
    gen = dict(SINGLE)[name]
    core, calls, cat = gen(rng, platform)
    return Example(_wrap(rng, core), "calls", calls, category=cat, platform=platform)


def gen_multi(rng: random.Random, platform: str) -> Example:
    n = 2 if rng.random() < 0.85 else 3
    parts: list[Example] = []
    used: set[str] = set()
    for _ in range(40):
        e = gen_single(rng, platform)
        # skip observation-only and list/get tools inside chains, and repeated tools (keeps targets unambiguous)
        if e.calls[0].name in used or e.calls[0].name in ("ui_tree", "app_list_running", "audio_get_volume", "dock_list", "window_list", "browser_tab_list"):
            continue
        used.add(e.calls[0].name)
        e.utterance = re.sub(r"^(please |can you |could you |kindly |hey, |just |can you please |would you |go ahead and |i want you to |i need you to )", "", e.utterance)
        e.utterance = re.sub(r"( please| for me| now| right now| thanks)$", "", e.utterance)
        parts.append(e)
        if len(parts) == n:
            break
    joiner = _pick(rng, [" and ", " and then ", ", then ", " and also ", " after that "])
    utt = _wrap(rng, joiner.join(p.utterance for p in parts) if len(parts) == 2 else (", ".join(p.utterance for p in parts[:-1]) + joiner + parts[-1].utterance))
    return Example(utt, "calls", [c for p in parts for c in p.calls], category="multi", platform=platform)


def gen_clarify(rng: random.Random, platform: str) -> Example:
    u, q, cat = _pick(rng, CLARIFY)
    q = q.replace("Dock", _dock(platform)) if platform == "windows" else q
    return Example(_wrap(rng, u), "clarify", text=q, category=cat, platform=platform)


def gen_no_tool(rng: random.Random, platform: str) -> Example:
    u, t = _pick(rng, NO_TOOL)
    return Example(_wrap(rng, u) if rng.random() < 0.3 else u, "no_tool", text=t, category="no_tool", platform=platform)


def gen_context_step(rng: random.Random, platform: str) -> Example:
    """'turn it down' with a recent volume or brightness action in context resolves without a question."""
    fam = _pick(rng, ["audio", "display"])
    up = rng.random() < 0.5
    if fam == "audio":
        last = _pick(rng, ["audio_set_volume", "audio_change_volume"])
        u = _pick(rng, ["a bit louder", "turn it up", "more", "louder"]) if up else _pick(rng, ["a bit quieter", "turn it down", "lower", "quieter"])
        call = _c("audio_change_volume", delta=(1 if up else -1) * (SMALL_STEP if "bit" in u else DEFAULT_STEP))
    else:
        last = _pick(rng, ["display_set_brightness", "display_change_brightness"])
        u = _pick(rng, ["a bit brighter", "turn it up", "brighter", "more"]) if up else _pick(rng, ["a bit dimmer", "turn it down", "dimmer", "less"])
        call = _c("display_change_brightness", delta=(1 if up else -1) * (SMALL_STEP if "bit" in u else DEFAULT_STEP))
    return Example(u, "calls", [call], category="context", platform=platform, context={"last_tool": last})


def make_context(rng: random.Random, platform: str, base: dict | None = None) -> dict[str, Any]:
    ctx = dict(base or {})
    ctx.setdefault("frontmost_app", _pick(rng, _apps(platform)))
    return ctx


MIX = {"single": 0.58, "multi": 0.12, "clarify": 0.12, "no_tool": 0.06, "context": 0.04, "single_stt": 0.08}


def generate(n: int, seed: int = 0, platforms: tuple[str, ...] = ("macos", "windows")) -> list[Example]:
    """Generate up to n unique examples (unique by utterance + target). Fully deterministic in `seed`."""
    rng = random.Random(seed)
    idx = tool_index()
    out: list[Example] = []
    seen: set[str] = set()
    kinds, wts = list(MIX), list(MIX.values())
    tries = 0
    while len(out) < n and tries < n * 30:
        tries += 1
        k = rng.choices(kinds, wts)[0]
        p = _pick(rng, list(platforms))
        if k in ("single", "single_stt"):
            e = gen_single(rng, p)
        elif k == "multi":
            e = gen_multi(rng, p)
        elif k == "clarify":
            e = gen_clarify(rng, p)
        elif k == "no_tool":
            e = gen_no_tool(rng, p)
        else:
            e = gen_context_step(rng, p)
        if k == "single_stt" or rng.random() < 0.25:
            e.utterance = to_stt_style(e.utterance, rng)
        e.context = make_context(rng, p, e.context)
        for c in e.calls:
            problems = validate_call(c, idx)
            if problems:
                raise AssertionError(f"generator bug, invalid call {c}: {problems}")
        key = e.utterance.casefold() + "|" + e.signature()
        if key in seen:
            continue
        seen.add(key)
        out.append(e)
    return out


def split_for(e: Example, val_mod: int = 20) -> str:
    """Hold out whole target signatures for validation, so val measures unseen slot combinations."""
    h = int(hashlib.sha256(e.signature().encode()).hexdigest()[:8], 16)
    return "val" if h % val_mod == 0 else "train"


def to_row(e: Example, i: int) -> dict[str, Any]:
    return {
        "id": f"nf-{hashlib.sha256((e.utterance + e.signature()).encode()).hexdigest()[:12]}",
        "source": "nightfoll-templates",
        "category": e.category,
        "platform": e.platform,
        "context": e.context,
        "messages": [{"role": "user", "content": e.utterance}],
        "tools": "nightfoll",
        "target": e.target(),
        "split": split_for(e),
    }

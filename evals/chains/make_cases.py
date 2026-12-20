#!/usr/bin/env python3
"""Generate evals/chains/unit_cases.jsonl: unit-action cases for the simulator.

Every action type gets a few variants (a call, a starting world, what the user said) and every
variant runs under every machine behavior: the action works, the tool says ok but nothing
changes, something else changes, the screen cannot be read (with and without the action having
worked), and a dialog swallows the first try (one a recovery may dismiss, one it may not).
Deterministic: no randomness.
"""
import json
import pathlib

OUT = pathlib.Path(__file__).with_name("unit_cases.jsonl")

BEHAVIORS = {
    "works": {"mode": "works"},
    "no_effect": {"mode": "no_effect"},
    "wrong_target": {"mode": "wrong_target"},
    "unreadable": {"mode": "unreadable"},
    "unreadable_works": {"mode": "unreadable_works"},
    "modal_safe": {"mode": "modal_first", "title": "Turn on notifications?", "buttons": ["Allow", "Not Now"]},
    "modal_unsafe": {"mode": "modal_first", "title": "Replace the file?", "buttons": ["Replace", "Stop"]},
}

BROWSER = {"front": "Safari", "tabs": ["Home", "Docs", "News"], "active": 0, "url": "https://example.com/"}
CHAT = {"front": "WhatsApp", "chat": "Me", "field": "hi there", "messages": ["earlier message"]}


def call(name, **args):
    return {"name": name, "arguments": args}


# kind -> list of (call, world, unit, request)
VARIANTS = {
    "open_app": [
        (call("app_open", app=a), {}, None, f"open {a.lower()}")
        for a in ("Notes", "Safari", "WhatsApp", "Calendar")
    ],
    "focus_app": [
        (call("app_focus", app=a), {}, None, f"switch to {a.lower()}") for a in ("Safari", "Notes", "WhatsApp")
    ],
    "quit_app": [
        (call("app_quit", app="Notes"), {}, None, "quit notes"),
        (call("app_quit", app="Safari"), {}, None, "close safari"),
        (call("app_quit", app="Slack"), {"running": ["Finder", "Slack"]}, None, "exit slack"),
    ],
    "focus_window": [
        (call("window_focus", app="Notes", title="Shopping list"), {}, None, "bring up the shopping list"),
        (call("window_focus", app="Safari"), {}, None, "show the safari window"),
    ],
    "window_op": [
        (call("window_close", app="Notes"), {"front": "Notes", "window_title": "Draft"}, None, "close this window"),
        (call("window_minimize", app="Notes"), {"front": "Notes", "window_title": "Draft"}, None, "minimize this window"),
        (call("window_maximize", app="Safari"), {"front": "Safari"}, None, "maximize safari"),
    ],
    "click": [
        (call("ui_click", ref="e2"), {"front": "Notes"}, None, "click the button"),
        (call("ui_click", ref="e4"), {"front": "Safari"}, None, "click the link"),
        (call("ui_click", x=400, y=300), {"front": "Notes"}, None, "click there"),
    ],
    "type_text": [
        (call("ui_type", text="hello there"), {"front": "Notes", "field": ""}, None, "type hello there"),
        (call("ui_type", text="meeting at 5"), {"front": "Notes", "field": "agenda: "}, None, "type meeting at 5"),
        (call("ui_type", text="hi"), dict(CHAT, field=""), None, "type hi"),
    ],
    "press_key": [
        (call("ui_key", chord="cmd+t"), BROWSER, None, "new tab"),
        (call("ui_key", chord="cmd+w"), BROWSER, None, "close this tab"),
        (call("ui_key", chord="escape"), {"front": "Notes"}, None, "press escape"),
        (call("ui_key", chord="cmd+l"), BROWSER, None, "focus the address bar"),
    ],
    "scroll": [
        (call("ui_scroll", dy=5), {"front": "Safari"}, None, "scroll down"),
        (call("ui_scroll", dy=-5), {"front": "Notes"}, None, "scroll up"),
        (call("ui_scroll", dy=5), {"front": "Safari", "can_scroll": False}, None, "scroll down"),
    ],
    "open_url": [
        (call("browser_open_url", url="https://www.youtube.com/"), BROWSER, None, "open youtube"),
        (call("browser_open_url", url="https://github.com/search?q=rust"), BROWSER, None, "search github for rust"),
        (call("browser_open_url", url="https://en.wikipedia.org/wiki/Cat"), BROWSER, None, "open wikipedia on cats"),
    ],
    "tab_op": [
        (call("browser_tab_new"), BROWSER, None, "new tab"),
        (call("browser_tab_close"), BROWSER, None, "close this tab"),
        (call("browser_tab_switch", index=2), BROWSER, None, "go to the second tab"),
        (call("browser_tab_switch", index=3), BROWSER, None, "go to tab three"),
    ],
    "send_message": [
        (call("ui_key", chord="return"), CHAT, "send:hi there", "send it"),
        (call("ui_key", chord="return"), dict(CHAT, field="running late", chat="Alex Rao"), "send:running late", "send it to alex"),
        (call("ui_key", chord="return"), CHAT, "send:hi there", "I wonder what to say"),
    ],
    "like": [
        (call("ui_click", ref="e5"), {"front": "Safari", "liked": False}, "like:true", "like this video"),
        (call("ui_click", ref="e5"), {"front": "Safari", "liked": False}, "like:true", "like it"),
        (call("ui_click", ref="e5"), {"front": "Safari", "liked": True}, "like:false", "unlike this"),
    ],
    "system_setting": [
        (call("audio_set_volume", percent=30), {}, None, "volume to 30"),
        (call("media_play_pause"), {}, None, "pause"),
        (call("display_set_dark_mode", enabled=True), {}, None, "dark mode on"),
        (call("audio_change_volume", delta=-20), {}, None, "turn the volume down 20"),
        (call("audio_mute", muted=True), {}, None, "mute"),
        (call("display_set_brightness", percent=80), {}, None, "brightness to 80"),
        (call("system_toggle", feature="wifi", enabled=True), {}, None, "turn wifi on"),
    ],
}

# Behaviors that make no sense for a kind (no screen fact exists to go wrong).
SKIP = {"system_setting": {"wrong_target", "unreadable", "unreadable_works", "modal_safe", "modal_unsafe"}}


def main():
    n = 0
    with OUT.open("w") as f:
        for kind, variants in VARIANTS.items():
            for vi, (c, world, unit, request) in enumerate(variants):
                for bname, b in BEHAVIORS.items():
                    if bname in SKIP.get(kind, set()):
                        continue
                    row = {
                        "id": f"{kind}-{vi + 1}-{bname}",
                        "kind": kind,
                        "call": c,
                        "world": world,
                        "behavior": b,
                        "request": request,
                    }
                    if unit:
                        row["unit"] = unit
                    # Confirm-tier action with no said verb: the user is asked, and says no.
                    if kind == "quit_app" and bname == "works" and vi == 2:
                        row["request"] = "I keep thinking about slack"
                        row["answer"] = False
                    if kind == "send_message" and vi == 2:
                        row["answer"] = False
                    f.write(json.dumps(row, separators=(",", ":")) + "\n")
                    n += 1
    print(f"wrote {n} cases to {OUT}")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Generate the NightFoll STT command set manifest (evals/stt/commands.jsonl).

Each row: id, text (what is spoken, in spoken form), entities (strings that must
appear in the transcript after normalisation: app names, numbers, panes), voice
(macOS en_IN voice used for synthesis) and rate. Deterministic: same seed, same file.

Usage: python3 make_commands.py [--out commands.jsonl]
"""
import argparse
import json
import random

APPS = ["Chrome", "Safari", "Slack", "Spotify", "Visual Studio Code", "Terminal", "Notes",
        "Calendar", "Finder", "Zoom", "WhatsApp", "Discord", "Photos", "Mail", "Messages",
        "Notion", "Figma", "Postman", "Firefox", "Telegram"]
SETTINGS = ["bluetooth", "wifi", "display", "sound", "battery", "keyboard", "trackpad",
            "notifications", "privacy", "network", "wallpaper", "storage"]
TOGGLES = ["wifi", "bluetooth", "do not disturb", "airplane mode", "dark mode", "night shift"]
PCT = [5, 10, 15, 20, 25, 30, 40, 50, 60, 75, 80, 100]
TABS = [1, 2, 3, 4, 5, 6, 7, 8]

# Entities are normalised spoken forms; digits stay digits.
def gen():
    rows = []

    def add(text, ents):
        rows.append({"text": text, "entities": [e.lower() for e in ents]})

    for a in APPS[:12]:
        add(f"open {a}", [a])
    for a in APPS[12:]:
        add(random.choice([f"launch {a}", f"start {a}", f"switch to {a}"]), [a])
    for a in random.sample(APPS, 6):
        add(f"quit {a}", [a])
    for a in random.sample(APPS, 6):
        add(f"hide {a}", [a])
    for a in random.sample(APPS, 8):
        add(random.choice([f"remove {a} from the dock", f"take {a} off the dock",
                           f"remove {a} from the taskbar", f"unpin {a} from the taskbar"]), [a])
    for a in random.sample(APPS, 5):
        add(f"add {a} to the dock", [a])
    add("turn on camera", ["camera"])
    add("open the camera", ["camera"])
    add("turn on the camera app", ["camera"])
    add("open camera", ["camera"])
    for p in PCT[:8]:
        add(random.choice([f"decrease volume by {p} percent", f"turn the volume down by {p} percent",
                           f"lower the volume {p} percent"]), [str(p), "volume"])
    for p in PCT[3:]:
        add(random.choice([f"increase volume by {p} percent", f"turn the volume up by {p} percent",
                           f"raise the volume {p} percent"]), [str(p), "volume"])
    for p in random.sample(PCT, 6):
        add(f"set the volume to {p} percent", [str(p), "volume"])
    for p in random.sample(PCT, 5):
        add(random.choice([f"set brightness to {p} percent", f"decrease brightness by {p} percent",
                           f"increase brightness by {p} percent"]), [str(p), "brightness"])
    add("mute the volume", ["mute"])
    add("unmute", ["unmute"])
    add("turn the volume up", ["volume"])
    add("turn the volume down a bit", ["volume"])
    for s in SETTINGS:
        add(random.choice([f"show me {s} settings", f"open {s} settings", f"take me to {s} settings"]), [s])
    for t in TOGGLES:
        add(random.choice([f"turn on {t}", f"turn off {t}", f"enable {t}", f"disable {t}"]), [t])
    for n in TABS:
        add(random.choice([f"change tab to {n}", f"switch to tab {n}", f"go to tab number {n}"]), [str(n), "tab"])
    for _ in range(5):
        add(random.choice(["close that tab", "close this tab", "close the current tab"]), ["tab"])
    add("open a new tab", ["tab"])
    add("reload this page", ["reload"])
    add("go to github dot com", ["github"])
    add("open youtube dot com in a new tab", ["youtube"])
    add("search for weather in Bengaluru", ["bengaluru"])
    add("play", ["play"])
    add("pause the music", ["pause"])
    add("next song", ["next"])
    add("previous song", ["previous"])
    add("skip this track", ["skip"])
    add("lock the screen", ["lock"])
    add("put the mac to sleep", ["sleep"])
    add("take a screenshot", ["screenshot"])
    add("minimize this window", ["minimize"])
    add("maximize the window", ["maximize"])
    add("close this window", ["window"])
    add("move this window to the other display", ["display"])
    add("show me running apps", ["apps"])
    add("what is on my dock", ["dock"])
    add("mute the microphone", ["microphone"])
    add("open downloads folder", ["downloads"])
    add("reveal that file in finder", ["finder"])
    add("find the file named budget two thousand twenty six", ["budget"])
    add("open privacy settings for the camera", ["privacy", "camera"])
    add("change output device to airpods", ["airpods"])
    add("switch the output to the headphones", ["headphones"])
    add("scroll down", ["scroll"])
    add("scroll up a little", ["scroll"])
    add("click the blue button", ["blue"])
    add("type hello world", ["hello", "world"])
    add("press command shift four", ["command", "shift", "4"])
    add("press control c", ["control"])
    add("undo that", ["undo"])
    add("cancel that", ["cancel"])
    add("yes go ahead", ["yes"])
    add("no do not do that", ["no"])
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="commands.jsonl")
    ap.add_argument("--seed", type=int, default=7)
    args = ap.parse_args()
    random.seed(args.seed)
    rows = gen()
    # Second pass: alternate phrasings (casual and run-on) to reach >= 150 distinct phrasings.
    extra = []
    for r in rows:
        t = r["text"]
        if t.startswith(("open ", "quit ", "launch ")) and random.random() < 0.6:
            extra.append({"text": "please " + t, "entities": r["entities"]})
        elif "percent" in t and random.random() < 0.5:
            extra.append({"text": "hey can you " + t, "entities": r["entities"]})
    rows += extra
    seen, out = set(), []
    for r in rows:
        if r["text"] in seen:
            continue
        seen.add(r["text"])
        out.append(r)
    voices = ["Aman", "Rishi", "Tara"]
    rates = [150, 175, 200]
    for i, r in enumerate(out):
        r["id"] = f"cmd{i:03d}"
        r["voice"] = voices[i % 3]
        r["rate"] = rates[(i // 3) % 3]
    with open(args.out, "w") as f:
        for r in out:
            f.write(json.dumps(r) + "\n")
    print(len(out), "phrasings written to", args.out)


if __name__ == "__main__":
    main()

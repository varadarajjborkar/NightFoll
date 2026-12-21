"""Build evals/prompt6/unseen.jsonl: a held-out generalisation set.

None of these apps appears in cases.jsonl, and the weights were never tuned on them. A visible label
collides with a global term (Settings, Trash, Library, History, Messages, Sound ...). Three kinds:
  collision: the label is on the screen in front, the screen wins (a click on it);
  counter:   the same phrase on a screen with no such element, the global target must still win;
  scope:     the label is on the screen but the user names the OS, an app or the Mac, the global wins.

  python3 -I evals/prompt6/gen_unseen.py > evals/prompt6/unseen.jsonl
"""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_cases import World, act, click  # noqa: E402

RUN = ["Terminal", "Comet", "Finder", "Music", "Photos", "Calendar", "Notes", "Preview"]


def mk(name, front, title, els, running=None):
    w = World(name, [front] + [r for r in (running or RUN) if r != front],
              [{"app": front, "title": title, "focused": True}])
    for e in els:
        w.add(*e)
    return w


def notes():
    return mk("notes", "Notes", "All iCloud", [
        ("folder", "Row", "Notes", 20, 120, 200, 32), ("recent", "Row", "Recently Deleted", 20, 160, 200, 32),
        ("n1", "Row", "Shopping list | milk eggs | Today", 260, 120, 400, 52),
        ("n2", "Row", "Trip plan | flights | Mon", 260, 180, 400, 52),
        ("n3", "Row", "Ideas | app names | Sun", 260, 240, 400, 52),
        ("trash", "Button", "Trash", 700, 52, 40, 28), ("search", "SearchField", "Search", 900, 52, 200, 28)])


def music():
    return mk("music", "Music", "Library", [
        ("home", "Row", "Home", 20, 120, 180, 30), ("radio", "Row", "Radio", 20, 160, 180, 30),
        ("library", "Row", "Library", 20, 200, 180, 30), ("musicrow", "Row", "Music", 20, 240, 180, 30),
        ("search", "SearchField", "Search", 20, 80, 180, 28),
        ("s1", "Row", "Blue in Green | Miles Davis | 5:37", 260, 140, 700, 40),
        ("s2", "Row", "So What | Miles Davis | 9:22", 260, 190, 700, 40),
        ("s3", "Row", "Naima | John Coltrane | 4:20", 260, 240, 700, 40)], running=["Music", "Terminal", "Comet", "Finder"])


def youtube():
    return mk("youtube", "Comet", "YouTube", [
        ("back", "Button", "Back", 80, 52, 28, 28), ("addr", "TextField", "Address and search bar", 300, 52, 700, 28),
        ("home", "Link", "Home", 20, 120, 180, 32), ("shorts", "Link", "Shorts", 20, 168, 180, 32),
        ("subs", "Link", "Subscriptions", 20, 216, 180, 32), ("library", "Link", "Library", 20, 264, 180, 32),
        ("history", "Link", "History", 20, 312, 180, 32), ("downloads", "Link", "Downloads", 20, 360, 180, 32),
        ("settings", "Link", "Settings", 20, 408, 180, 32),
        ("search", "SearchField", "Search", 500, 90, 400, 36),
        ("v1", "Link", "Intro to jazz piano", 260, 160, 520, 30), ("v2", "Link", "Lo-fi beats to study", 260, 280, 520, 30),
        ("v3", "Link", "Cooking pasta in 10 minutes", 260, 400, 520, 30)])


def gmail():
    return mk("gmail", "Comet", "Inbox - Gmail", [
        ("back", "Button", "Back", 80, 52, 28, 28), ("addr", "TextField", "Address and search bar", 300, 52, 700, 28),
        ("inbox", "Link", "Inbox", 20, 120, 180, 32), ("starred", "Link", "Starred", 20, 160, 180, 32),
        ("sent", "Link", "Sent", 20, 200, 180, 32), ("drafts", "Link", "Drafts", 20, 240, 180, 32),
        ("trash", "Link", "Trash", 20, 280, 180, 32),
        ("settings", "Button", "Settings", 1300, 90, 40, 32), ("help", "Button", "Help", 1250, 90, 40, 32),
        ("search", "SearchField", "Search mail", 400, 90, 500, 36),
        ("m1", "Row", "Priya | Design review notes | 10:30", 260, 160, 900, 44),
        ("m2", "Row", "Acme | Invoice 4411 | 9:12", 260, 210, 900, 44)])


def vscode():
    return mk("vscode", "Code", "main.rs", [
        ("explorer", "Button", "Explorer", 10, 60, 40, 40), ("search", "Button", "Search", 10, 110, 40, 40),
        ("scm", "Button", "Source Control", 10, 160, 40, 40), ("run", "Button", "Run and Debug", 10, 210, 40, 40),
        ("settings", "Button", "Settings", 10, 840, 40, 40), ("help", "MenuItem", "Help", 500, 8, 40, 24),
        ("f1", "Row", "main.rs", 60, 120, 200, 26), ("f2", "Row", "lib.rs", 60, 150, 200, 26),
        ("f3", "Row", "Cargo.toml", 60, 180, 200, 26)], running=["Code", "Terminal", "Comet", "Finder"])


def appstore():
    return mk("appstore", "App Store", "Discover", [
        ("discover", "Row", "Discover", 20, 120, 180, 30), ("arcade", "Row", "Arcade", 20, 160, 180, 30),
        ("create", "Row", "Create", 20, 200, 180, 30), ("updates", "Row", "Updates", 20, 240, 180, 30),
        ("search", "SearchField", "Search", 20, 80, 180, 28),
        ("a1", "Row", "Pixelmator | Image editor | Get", 260, 140, 700, 60),
        ("a2", "Row", "Things | To-do manager | Get", 260, 210, 700, 60),
        ("a3", "Row", "Slack | Team chat | Get", 260, 280, 700, 60)], running=["App Store", "Terminal", "Comet", "Finder"])


def discord():
    return mk("discord", "Discord", "#general", [
        ("home", "Button", "Home", 10, 60, 50, 50), ("messages", "Button", "Messages", 10, 120, 50, 50),
        ("ch1", "Row", "general", 80, 140, 180, 30), ("ch2", "Row", "random", 80, 180, 180, 30),
        ("settings", "Button", "Settings", 20, 840, 40, 32), ("profile", "Button", "Profile", 70, 840, 40, 32),
        ("search", "SearchField", "Search", 1100, 52, 200, 28),
        ("c1", "Row", "Asha | shipping friday | 10:01", 300, 200, 800, 44),
        ("dm1", "Row", "Priyanshu Verma | ok | 9:01", 80, 240, 180, 30),
        ("dm2", "Row", "Bhavya Kapoor | sent | 8:20", 80, 280, 180, 30)], running=["Discord", "Terminal", "Comet", "Finder"])


def photos():
    return mk("photos", "Photos", "Library", [
        ("library", "Row", "Library", 20, 120, 180, 30), ("memories", "Row", "Memories", 20, 160, 180, 30),
        ("favs", "Row", "Favorites", 20, 200, 180, 30), ("photosrow", "Row", "Photos", 20, 240, 180, 30),
        ("search", "SearchField", "Search", 900, 52, 200, 28),
        ("p1", "Image", "Photo, 12 June", 260, 140, 200, 200), ("p2", "Image", "Photo, 14 June", 480, 140, 200, 200)],
        running=["Photos", "Terminal", "Comet", "Finder"])


def calendar():
    return mk("calendar", "Calendar", "December 2026", [
        ("today", "Button", "Today", 300, 52, 60, 28), ("cals", "Button", "Calendars", 20, 52, 90, 28),
        ("notif", "Button", "Notifications", 1280, 52, 40, 28), ("search", "SearchField", "Search", 1100, 52, 160, 28),
        ("day", "RadioButton", "Day", 500, 52, 50, 28), ("week", "RadioButton", "Week", 560, 52, 50, 28),
        ("month", "RadioButton", "Month", 620, 52, 60, 28, "selected")], running=["Calendar", "Terminal", "Comet", "Finder"])


def remote():
    return mk("remote", "Remote", "Controls", [
        ("bt", "Button", "Bluetooth", 100, 100, 120, 40), ("sound", "Button", "Sound", 240, 100, 120, 40),
        ("display", "Button", "Display", 380, 100, 120, 40), ("power", "Button", "Power", 520, 100, 120, 40)],
        running=["Remote", "Terminal", "Comet", "Finder"])


# (id, kind, world, texts, expect-builder)
Q = {"click": click}
SETTINGS = lambda pane: [{"tool": "settings_open", "pane": f"*{pane}*"}]  # noqa: E731
CASES = []


def add(cid, kind, world, texts, expect):
    CASES.append((cid, kind, world, texts, expect))


# screen wins
add("u-notes-trash", "collision", notes, ["open trash", "go to the trash", "open the trash"], act([click("trash")]))
add("u-notes-notes", "collision", notes, ["open notes", "go to notes"], act([click("folder")]))
add("u-notes-search", "collision", notes, ["click on search", "click search"], act([click("search")]))
add("u-music-library", "collision", music, ["go to library", "open the library"], act([click("library")]))
add("u-music-home", "collision", music, ["open home", "go to home"], act([click("home")]))
add("u-yt-history", "collision", youtube, ["open history", "go to history"], act([click("history")]))
add("u-yt-downloads", "collision", youtube, ["go to downloads", "open downloads"], act([click("downloads")]))
add("u-yt-settings", "collision", youtube, ["open settings", "go to settings"], act([click("settings")]))
add("u-yt-library", "collision", youtube, ["open library"], act([click("library")]))
add("u-gmail-trash", "collision", gmail, ["open trash", "go to the trash"], act([click("trash")]))
add("u-gmail-settings", "collision", gmail, ["open settings"], act([click("settings")]))
add("u-gmail-help", "collision", gmail, ["open help", "click on help"], act([click("help")]))
add("u-code-settings", "collision", vscode, ["open settings", "click on settings"], act([click("settings")]))
add("u-code-search", "collision", vscode, ["open search", "click on search"], act([click("search")]))
add("u-store-updates", "collision", appstore, ["open updates", "go to updates"], act([click("updates")]))
add("u-discord-messages", "collision", discord, ["open messages", "go to messages"], act([click("messages")]))
add("u-discord-settings", "collision", discord, ["open settings"], act([click("settings")]))
add("u-discord-profile", "collision", discord, ["open profile", "go to profile"], act([click("profile")]))
add("u-photos-photos", "collision", photos, ["open photos", "go to photos"], act([click("photosrow")]))
add("u-cal-notif", "collision", calendar, ["open notifications", "go to notifications"], act([click("notif")]))
add("u-remote-bt", "collision", remote, ["open bluetooth", "click on bluetooth"], act([click("bt")]))
add("u-remote-sound", "collision", remote, ["open sound", "go to sound"], act([click("sound")]))
add("u-remote-display", "collision", remote, ["open display"], act([click("display")]))
# a heard name that drops or changes the first syllable of a visible name
add("u-discord-heard", "misheard", discord, ["open Anshu Verma", "click on Anshu Verma chat"], act([click("dm1")]))
add("u-discord-heard2", "misheard", discord, ["open Avya Kapoor", "click on Bavya Kapoor"], act([click("dm2")]))
# the global target must still win when the screen has no such element
add("u-cal-trash", "counter", calendar, ["open trash", "open the trash"], act([{"tool": "file_open", "path": "*Trash*"}]))
add("u-cal-sound", "counter", calendar, ["open the sound settings", "open sound settings"], act(SETTINGS("sound")))
add("u-cal-display", "counter", calendar, ["open display settings"], act(SETTINGS("display")))
add("u-notes-notif", "counter", notes, ["open notifications", "go to notifications"], act(SETTINGS("notif")))
add("u-notes-music", "counter", notes, ["open music", "open the music app"], act([{"tool": "app_open", "app": "*music*"}], [{"tool": "app_focus", "app": "*music*"}]))
add("u-notes-bt", "counter", notes, ["open bluetooth settings"], act(SETTINGS("bluetooth"), [{"tool": "system_toggle"}]))
add("u-yt-calendar", "counter", youtube, ["open the calendar app", "open calendar"], act([{"tool": "app_open", "app": "*calendar*"}], [{"tool": "app_focus", "app": "*calendar*"}]))
add("u-yt-sound", "counter", youtube, ["open sound settings"], act(SETTINGS("sound")))
add("u-gmail-display", "counter", gmail, ["open display settings"], act(SETTINGS("display")))
add("u-gmail-photos", "counter", gmail, ["open photos", "open the photos app"], act([{"tool": "app_open", "app": "*photos*"}], [{"tool": "app_focus", "app": "*photos*"}]))
add("u-code-notif", "counter", vscode, ["open the notification center"], act([{"tool": "menubar_click"}], [{"tool": "control_center"}], SETTINGS("notif")))
add("u-store-trash", "counter", appstore, ["open trash"], act([{"tool": "file_open", "path": "*Trash*"}]))
# the user names the OS, an app or the Mac: the global target wins over a visible label
add("u-yt-sys", "scope", youtube, ["open settings in system settings", "open the settings app"],
    act(SETTINGS("general"), [{"tool": "app_open", "app": "*settings*"}], [{"tool": "app_focus", "app": "*settings*"}]))
add("u-gmail-sys", "scope", gmail, ["open the system settings", "open system settings"],
    act(SETTINGS("general"), [{"tool": "app_open", "app": "*settings*"}], [{"tool": "app_focus", "app": "*settings*"}]))
add("u-music-app", "scope", music, ["open the Music app"], act([{"tool": "app_open", "app": "*music*"}], [{"tool": "app_focus", "app": "*music*"}]))
add("u-photos-app", "scope", photos, ["open the Photos app"], act([{"tool": "app_open", "app": "*photos*"}], [{"tool": "app_focus", "app": "*photos*"}]))
add("u-notes-app", "scope", notes, ["open the notes app"], act([{"tool": "app_open", "app": "*notes*"}], [{"tool": "app_focus", "app": "*notes*"}]))
add("u-gmail-mactrash", "scope", gmail, ["open the Mac's trash", "open the trash on my mac"], act([{"tool": "file_open", "path": "*Trash*"}]))
add("u-cal-macnotif", "scope", calendar, ["open the Mac's notifications", "open system notifications"],
    act(SETTINGS("notif"), [{"tool": "menubar_click"}], [{"tool": "control_center"}]))
add("u-remote-syssound", "scope", remote, ["open system sound settings", "open sound in system settings"], act(SETTINGS("sound")))
add("u-remote-sysbt", "scope", remote, ["open bluetooth in system settings"], act(SETTINGS("bluetooth")))


def main():
    n = 0
    for cid, kind, wf, texts, exp in CASES:
        w = wf()
        keyed = {e[0]: f"e{i + 2}" for i, e in enumerate(w.els)}
        fr = w.frames()
        for j, t in enumerate(texts):
            e = json.loads(json.dumps(exp))
            for alt in e["accept"]:
                for st in alt:
                    if "click" in st:
                        st["ref"] = keyed[st["click"]]
                        st["frame"] = fr[st["ref"]]
            print(json.dumps({"id": f"{cid}-{j}", "spec": cid, "kind": kind, "origin": "unseen", "split": "unseen",
                              "world": w.name, "turns": [], "text": t, "expect": e, "state": w.state(), "note": ""},
                             ensure_ascii=False, sort_keys=True))
            n += 1
    print(f"{n} cases", file=sys.stderr)


if __name__ == "__main__":
    main()

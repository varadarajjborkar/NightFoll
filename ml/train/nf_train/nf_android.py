"""Planner rows for the phone: a small, tagged Android share of the v3 planner mix (docs/design/android.md, spec/proposals/tools.0.4.0-android.json).

Rows carry `platform: "android"`. `data_plan.pick_tools` gives them the 19-tool Android list of the 0.4.0 draft and `build_messages` renders the usual
`planner_system(platform, context)` with an Android device context (device, frontmost_app, screen). Rows of macOS and Windows are untouched, so their prompts stay
byte-identical to production (pinned by ml/train/tests/test_android.py).

Three sources, every row tagged:
  synthetic   templates over a vocabulary, split into train and held-out by hash (vocabulary and wording), like nf_newaction
  odyssey     the direction and length of a real GUI-Odyssey swipe (portrait phones only) decide `ui_swipe` direction and distance; the spoken request is a template
              (the dataset instruction is the whole task, not the step)
  androidcontrol  low-level steps written by the dataset's annotators (open_app, navigate_home or back, scroll, input_text); the step text is the request
Convention checked against the draft: `ui_swipe.direction` is the way the FINGER moves ("scroll down" in words moves the finger up), `device_nav` replaces back and home
keys, `ui_click` with `hold_ms` is a long press, a target the planner cannot see is `screen:<description>` like on the desktop.
Plain taps are not planner rows (the planner picks no tap target without the screen; WHERE is the grounder's job, see build_android_data.py).
"""

from __future__ import annotations

import hashlib
import random
import re
from typing import Any

from .nf_commands import Example, _c, _pick, _wrap, to_stt_style
from .nf_newaction import _held, _pm, scr, to_planner_row
from .toolcalls import android_index, validate_call

PHONES = [("Pixel 8 Pro", "1344x2992"), ("Pixel 7", "1080x2400"), ("Pixel 6a", "1080x2400"), ("Galaxy S23", "1080x2340"), ("Galaxy A54", "1080x2340"), ("OnePlus 11", "1440x3216"),
          ("Redmi Note 12", "1080x2400"), ("Moto G Power", "720x1600"), ("Nothing Phone (2)", "1080x2412"), ("Pixel 8", "1080x2400"), ("Galaxy M34", "1080x2340"), ("Realme 11", "1080x2400")]
FEED_APPS = ["Instagram", "YouTube", "YouTube Shorts", "TikTok", "Facebook", "Snapchat", "X", "Reddit", "LinkedIn", "Pinterest", "Moj", "ShareChat", "Chrome", "Threads"]
OTHER_APPS = ["WhatsApp", "Gmail", "Google Maps", "Spotify", "Settings", "Camera", "Photos", "Play Store", "Telegram", "Netflix", "Calculator", "Clock", "Phone", "Messages", "Files",
              "Amazon", "Flipkart", "Paytm", "Swiggy", "Zomato", "Google Pay", "Hotstar", "Notes", "Calendar", "Contacts", "Uber", "Ola", "Duolingo", "Google Drive", "Truecaller",
              "Meesho", "PhonePe", "Myntra", "Blinkit", "Zepto", "Google Keep", "Samsung Notes", "Chrome", "Opera", "Firefox", "Maps", "Wallet", "Spotify", "Audible"]
ALL_APPS = FEED_APPS + OTHER_APPS

# (phrase, finger direction). "scroll down" in words means the content moves up, so the finger moves up.
SWIPE_PHRASES = {
    "up": ["next reel", "next video", "next short", "swipe up", "go to the next video", "skip to the next reel", "next post", "show me the next one", "scroll down", "scroll down the feed",
           "see what is below", "scroll further down", "move on to the next short", "next clip", "swipe up to the next one", "play the next reel", "scroll down a bit more"],
    "down": ["previous reel", "previous video", "go back to the last video", "swipe down", "scroll up", "scroll back up", "go back up the page", "previous short", "go to the previous reel",
             "the last video again", "show me the one before", "scroll up the feed", "swipe down to go back"],
    "left": ["swipe left", "next photo", "next slide", "next image", "next page", "show the next picture", "go to the next photo", "swipe to the next slide", "flip to the next page"],
    "right": ["swipe right", "previous photo", "previous slide", "previous image", "previous page", "show the previous picture", "go back one photo", "swipe back to the last slide", "flip back a page"],
}
SWIPE_LITTLE = [("scroll down a little", "up"), ("scroll down a bit", "up"), ("scroll up a little", "down"), ("scroll up a bit", "down"), ("swipe up just a little", "up"),
                ("swipe down just a little", "down"), ("nudge the page down", "up"), ("nudge it up a little", "down")]
SWIPE_LOT = [("scroll down a lot", "up"), ("scroll way down", "up"), ("scroll up a lot", "down"), ("scroll all the way up quickly", "down"), ("swipe up all the way", "up"),
             ("scroll down fast", "up"), ("swipe down all the way", "down"), ("scroll far down the page", "up")]
NAV_PHRASES = {
    "back": ["go back", "press back", "back", "tap back", "go back one screen", "navigate back", "take me back", "back please", "step back"],
    "home": ["go home", "take me home", "go to the home screen", "home screen", "press home", "go to home", "show the home screen", "back to the home screen", "leave this app"],
    "recents": ["show recent apps", "open recents", "show my recent apps", "open the app switcher", "recent apps", "show the apps i used lately", "open the recents screen"],
    "notifications": ["pull down the notifications", "show notifications", "open the notification shade", "show me my notifications", "open the notification panel", "check notifications", "pull down the shade"],
    "quick_settings": ["open quick settings", "pull down quick settings", "show the quick settings", "open the quick settings panel", "swipe down the quick toggles", "show quick toggles"],
    "close_shade": ["close the notifications", "hide the notification panel", "dismiss the shade", "close the shade", "put the notifications away", "close quick settings", "hide the quick settings"],
}
OPEN_FRAMES = ["open {a}", "launch {a}", "start {a}", "go to {a}", "open up {a}", "bring up {a}", "open the {a} app", "launch the {a} app", "switch to {a}", "take me to {a}"]
HOLD_TARGETS = ["app icon", "message", "photo", "link", "contact", "Chrome icon", "Settings icon", "file", "notification", "keyboard key", "send button", "voice message button", "home screen widget",
                "first video", "song title", "email", "empty space on the home screen", "Camera icon", "Gallery thumbnail", "address bar", "word in the text", "WhatsApp icon", "last chat", "delete button"]
HOLD_FRAMES = ["long press the {t}", "press and hold the {t}", "hold the {t}", "touch and hold the {t}", "long press on the {t}", "hold down on the {t}"]
HOLD_MS = [(None, 800), ("a bit longer", 1500), ("for two seconds", 2000), ("for a second", 1000), ("for half a second", 500)]
LIST_FRAMES = ["what apps do i have", "list my installed apps", "which apps are installed", "show me all my apps", "what is on this phone", "do i have {a} installed", "is {a} installed",
               "do i have {a}", "find the app called {a}"]
INFO_FRAMES = ["what phone is this", "which android version is this", "how much battery is left", "what is my battery level", "what device am i on", "what phone am i using", "how big is this screen"]
VOL = [("turn the volume up", 10), ("volume up", 10), ("turn the volume down", -10), ("volume down", -10), ("make it a bit louder", 5), ("make it a little quieter", -5),
       ("raise the volume a lot", 25), ("lower the volume a lot", -25), ("louder", 10), ("quieter", -10)]
MEDIA = [("pause the music", "media_play_pause"), ("play the music", "media_play_pause"), ("pause", "media_play_pause"), ("resume playback", "media_play_pause"),
         ("next song", "media_next"), ("skip this song", "media_next"), ("previous song", "media_previous"), ("play the last track again", "media_previous")]


def android_context(rng: random.Random, app: str | None = None) -> dict[str, Any]:
    model, screen = _pick(rng, PHONES)
    return {"frontmost_app": app or _pick(rng, ALL_APPS), "device": model, "screen": screen}


def _phrase(rng: random.Random, xs: list[str], mode: str) -> str:
    ok = [x for x in xs if _held(x, mode)]
    return _pick(rng, ok or xs)


# ----------------------------------------------------------------------------------------------- generators (rng, mode) -> (core, calls, category, app or None)

def g_swipe(rng, mode):
    d = _pick(rng, list(SWIPE_PHRASES))
    return _phrase(rng, SWIPE_PHRASES[d], mode), [_c("ui_swipe", direction=d)], "android.swipe", _pick(rng, FEED_APPS)


def g_swipe_amount(rng, mode):
    little = rng.random() < 0.5
    pool = SWIPE_LITTLE if little else SWIPE_LOT
    ok = [x for x in pool if _held(x[0], mode)] or pool
    phrase, d = _pick(rng, ok)
    return phrase, [_c("ui_swipe", direction=d, distance=0.2 if little else 0.8)], "android.swipe_amount", _pick(rng, FEED_APPS)


def g_nav(rng, mode):
    t = _pick(rng, list(NAV_PHRASES))
    return _phrase(rng, NAV_PHRASES[t], mode), [_c("device_nav", target=t)], "android.nav", None


def g_open(rng, mode):
    a = _pm(rng, ALL_APPS, mode)
    return _pick(rng, OPEN_FRAMES).format(a=a), [_c("app_open", app=a)], "android.app_open", None


def g_hold(rng, mode):
    t = _pm(rng, HOLD_TARGETS, mode)
    core = _pick(rng, HOLD_FRAMES).format(t=t)
    tail, ms = _pick(rng, HOLD_MS)
    if tail:
        core += " " + tail
    return core, [_c("ui_click", ref=scr(core.split(" for ")[0].split(" a bit longer")[0]), hold_ms=ms)], "android.long_press", None


def g_list(rng, mode):
    f = _pick(rng, LIST_FRAMES)
    if "{a}" in f:
        a = _pm(rng, ALL_APPS, mode)
        return f.format(a=a), [_c("app_list_installed", query=a.lower())], "android.app_list", None
    return f, [_c("app_list_installed")], "android.app_list", None


def g_info(rng, mode):
    return _phrase(rng, INFO_FRAMES, mode), [_c("device_info")], "android.device_info", None


def g_vol(rng, mode):
    ok = [x for x in VOL if _held(x[0], mode)] or VOL
    u, d = _pick(rng, ok)
    return u, [_c("audio_change_volume", delta=d)], "android.volume", None


def g_media(rng, mode):
    ok = [x for x in MEDIA if _held(x[0], mode)] or MEDIA
    u, t = _pick(rng, ok)
    return u, [_c(t)], "android.media", "Spotify"


GENS = [(g_swipe, 0.30), (g_swipe_amount, 0.08), (g_nav, 0.18), (g_open, 0.18), (g_hold, 0.06), (g_list, 0.06), (g_info, 0.03), (g_vol, 0.06), (g_media, 0.05)]


def synthetic(n: int, seed: int = 0, mode: str = "train", exclude: set[str] | None = None) -> list[Example]:
    rng = random.Random(f"android-syn:{seed}:{mode}")
    idx = android_index()
    gens, wts = [g for g, _ in GENS], [w for _, w in GENS]
    out: list[Example] = []
    seen: set[str] = set(exclude or ())
    tries = 0
    while len(out) < n and tries < n * 60:
        tries += 1
        core, calls, cat, app = rng.choices(gens, wts)[0](rng, mode)
        if mode == "train" and _held(core, "eval", 7):
            continue
        if mode == "eval" and not _held(core, "eval", 7) and rng.random() < 0.7:
            continue
        utt = core
        if rng.random() < 0.3:
            utt = _wrap(rng, utt)
        if rng.random() < 0.3:
            utt = to_stt_style(utt, rng)
        key = utt.casefold()
        if key in seen:
            continue
        e = Example(utt, "calls", calls, category=cat, platform="android")
        e.tag = "synthetic"  # type: ignore[attr-defined]
        e.context = android_context(rng, app)
        for c in e.calls:
            problems = validate_call(c, idx)
            if problems:
                raise AssertionError(f"android generator bug, invalid call {c}: {problems}")
        seen.add(key)
        out.append(e)
    return out


# ----------------------------------------------------------------------------------------------- real rows

def _bucket(frac: float) -> tuple[str, float | None]:
    """Spoken size and distance argument for a real swipe length (fraction of the screen side along the swipe)."""
    if frac < 0.22:
        return "little", 0.2
    if frac > 0.62:
        return "lot", 0.8
    return "", None


def from_odyssey(rows: list[dict], seed: int = 0, exclude: set[str] | None = None) -> list[tuple[Example, dict]]:
    """Swipes of GUI-Odyssey (ui_drag rows with from and to) on portrait phones. Direction and length come from the real finger path, the request is a template."""
    rng = random.Random(f"android-ody:{seed}")
    idx = android_index()
    out: list[tuple[Example, dict]] = []
    blocked: set[str] = set(exclude or ())
    seen: set[str] = set()
    for t in rows:
        a = t["args"]
        if t["tool"] != "ui_drag" or "from_x" not in a or t["height"] <= t["width"]:
            continue
        dx, dy = a["to_x"] - a["from_x"], a["to_y"] - a["from_y"]
        if max(abs(dx), abs(dy)) < 0.1 * min(t["width"], t["height"]):
            continue
        if abs(dy) >= abs(dx):
            d, frac = ("up" if dy < 0 else "down"), abs(dy) / t["height"]
        else:
            d, frac = ("left" if dx < 0 else "right"), abs(dx) / t["width"]
        size, dist = _bucket(frac)
        if size == "little":
            pool = [(p, dd) for p, dd in SWIPE_LITTLE if dd == d] if d in ("up", "down") else []
        elif size == "lot":
            pool = [(p, dd) for p, dd in SWIPE_LOT if dd == d] if d in ("up", "down") else []
        else:
            pool = [(p, d) for p in SWIPE_PHRASES[d]]
        if not pool:
            continue
        phrase, _ = _pick(rng, pool)
        if rng.random() < 0.25:
            phrase = _wrap(rng, phrase)
        key = phrase.casefold()
        if key in blocked or (key in seen and rng.random() < 0.8):  # a few repeats of one phrase are fine (different real swipes), never a phrase of the held-out sets
            continue
        seen.add(key)
        args: dict[str, Any] = {"direction": d}
        if dist is not None:
            args["distance"] = dist
        e = Example(phrase, "calls", [_c("ui_swipe", **args)], category="android.swipe_real", platform="android")
        e.tag = "odyssey"  # type: ignore[attr-defined]
        dev = (t.get("extra") or {}).get("device") or ""
        e.context = {"frontmost_app": _pick(rng, ALL_APPS), "device": dev if dev and "Tablet" not in dev and "Medium" not in dev else _pick(rng, PHONES)[0],
                     "screen": f"{t['width']}x{t['height']}"}
        for c in e.calls:
            if validate_call(c, idx):
                raise AssertionError(f"odyssey call invalid {c}")
        out.append((e, t))
    return out


NAVIGATE_BACK = re.compile(r"^(navigate|go|press|tap|click)( the)? back( button)?$|^back$", re.I)
NAVIGATE_HOME = re.compile(r"^(navigate|go|press|tap|click)( to)?( the)? home( screen| button)?$|^home$", re.I)
SCROLL_DIR = re.compile(r"\bscroll(?:ing)?\s+(up|down|left|right)\b", re.I)
FINGER = {"up": "down", "down": "up", "left": "right", "right": "left"}  # "scroll X" moves the content toward X, so the finger goes the other way


def from_android_control(episodes: list[dict], seed: int = 0, exclude: set[str] | None = None) -> list[tuple[Example, dict]]:
    """Planner rows from AndroidControl steps: `episodes` are dicts with episode_id, actions and step_instructions (no images needed). The step text is the request."""
    rng = random.Random(f"android-ac:{seed}")
    idx = android_index()
    out: list[tuple[Example, dict]] = []
    seen: set[str] = set(exclude or ())
    for ep in episodes:
        for i, (act, ins) in enumerate(zip(ep["actions"], ep["step_instructions"])):
            ins = (ins or "").strip().rstrip(".")
            if not ins or len(ins) > 100:
                continue
            at = act["action_type"]
            low = ins[:1].lower() + ins[1:]
            call = None
            if at == "open_app" and act.get("app_name") and act["app_name"].lower() in low.lower():
                call, cat = _c("app_open", app=act["app_name"]), "android.app_open_real"
            elif at == "navigate_back" and NAVIGATE_BACK.match(ins):
                call, cat = _c("device_nav", target="back"), "android.nav_real"
            elif at == "navigate_home" and NAVIGATE_HOME.match(ins):
                call, cat = _c("device_nav", target="home"), "android.nav_real"
            elif at == "scroll":
                m = SCROLL_DIR.search(ins)
                if m and len(set(SCROLL_DIR.findall(ins))) == 1:
                    call, cat = _c("ui_swipe", direction=FINGER[m.group(1).lower()]), "android.swipe_real"
            elif at == "input_text" and act.get("text") and act["text"].strip().lower() in low.lower() and len(act["text"].strip()) >= 2:
                call, cat = _c("ui_type", text=act["text"].strip()), "android.type_real"
            if call is None:
                continue
            key = low.casefold()
            if key in seen:
                continue
            seen.add(key)
            e = Example(low, "calls", [call], category=cat, platform="android")
            e.tag = "androidcontrol"  # type: ignore[attr-defined]
            app = act.get("app_name") if at == "open_app" else None
            e.context = android_context(rng, _pick(rng, ALL_APPS) if at != "open_app" else _pick(rng, ["Settings", "Chrome", "Phone", "Messages"]))
            for c in e.calls:
                if validate_call(c, idx):
                    raise AssertionError(f"androidcontrol call invalid {c}")
            out.append((e, {"episode_id": ep["episode_id"], "step": i, "action_type": at, "app": app}))
    return out


def split_episode(episode_id: int, mod: int = 8) -> str:
    """Episodes are wholly train or wholly eval, never split by step."""
    return "eval" if int(hashlib.sha256(str(episode_id).encode()).hexdigest()[:8], 16) % mod == 0 else "train"


__all__ = ["synthetic", "from_odyssey", "from_android_control", "split_episode", "to_planner_row", "android_context"]

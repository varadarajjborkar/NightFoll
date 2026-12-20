"""Evaluation sets for the teacher A/B test, none of them shown to the teacher or used for training.

1. Sealed suite: the `test` split of evals/commands/suite.v1.jsonl (evals workstream, 206 rows, whole template families).
   `load_suite_rows` converts suite rows to the unified planner row. The `dev` split is the planner dev set (baseline and tuning).
2. Held-out phrasing: `heldout_phrasing` writes requests the way people say them, from templates written by hand for this test
   (not derived from nf_commands and never produced by a model), over apps that neither nf_commands nor the teacher prompt use.

CLI (run on the Mac, ship the output dir with the job):
    python -m nf_train.ab_data --suite evals/commands/suite.v1.jsonl --out ~/nightfoll-data/datasets/ab
"""

from __future__ import annotations

import argparse
import json
import os
import random
from typing import Any

from .common import read_jsonl, write_jsonl
from .toolcalls import tool_index, validate_call, ToolCall

# apps and sites not present in nf_commands or in the teacher prompt
HELD_APPS = ["Bear", "Things", "Sublime Text", "Affinity Photo", "GIMP", "Audacity", "OBS Studio", "Kindle", "Pocket Casts", "Zotero",
             "Ghostty", "Raycast", "Alfred", "1Password", "Lightroom", "Blender", "DaVinci Resolve", "Anki"]
HELD_SITES = ["lobste.rs", "arstechnica.com", "goodreads.com", "imdb.com", "stackoverflow.com", "weather.com"]
HELD_FILES = ["~/Documents/tax-2025.pdf", "~/Desktop/trip-notes.txt", "~/Downloads/invoice-march.pdf", "~/Pictures/beach.jpg"]
HELD_QUERIES = ["quarterly budget", "passport scan", "lecture slides", "wifi password"]
HELD_DEVICES = ["Sony headphones", "kitchen speaker", "MacBook speakers", "USB headset"]


def _t(name: str, **a: Any) -> list[dict[str, Any]]:
    return [{"name": name, "arguments": a}]


# (domain, template with {a} {n} {s} {f} {q} {d}, builder(app, n, site, file, query, device) -> calls)
TEMPLATES: list[tuple[str, str, Any]] = [
    ("apps", "fire up {a}", lambda a, n, s, f, q, d: _t("app_open", app=a)),
    ("apps", "i need {a} on screen", lambda a, n, s, f, q, d: _t("app_open", app=a)),
    ("apps", "shut {a} down", lambda a, n, s, f, q, d: _t("app_quit", app=a)),
    ("apps", "i'm done with {a}, get rid of it", lambda a, n, s, f, q, d: _t("app_quit", app=a)),
    ("apps", "jump over to {a}", lambda a, n, s, f, q, d: _t("app_focus", app=a)),
    ("apps", "tuck {a} out of the way", lambda a, n, s, f, q, d: _t("app_hide", app=a)),
    ("apps", "what's currently running on here", lambda a, n, s, f, q, d: _t("app_list_running")),
    ("audio", "it's way too loud, take it down by {n}", lambda a, n, s, f, q, d: _t("audio_change_volume", delta=-n)),
    ("audio", "give me {n} more volume", lambda a, n, s, f, q, d: _t("audio_change_volume", delta=n)),
    ("audio", "volume to {n} percent", lambda a, n, s, f, q, d: _t("audio_set_volume", percent=n)),
    ("audio", "how loud is it right now", lambda a, n, s, f, q, d: _t("audio_get_volume")),
    ("audio", "silence the speakers", lambda a, n, s, f, q, d: _t("audio_mute", muted=True)),
    ("audio", "bring the sound back", lambda a, n, s, f, q, d: _t("audio_mute", muted=False)),
    ("audio", "route the sound to the {d}", lambda a, n, s, f, q, d: _t("audio_set_output_device", device=d)),
    ("display", "the screen is too bright, drop it {n} points", lambda a, n, s, f, q, d: _t("display_change_brightness", delta=-n)),
    ("display", "set my brightness to {n}", lambda a, n, s, f, q, d: _t("display_set_brightness", percent=n)),
    ("display", "switch to the dark look", lambda a, n, s, f, q, d: _t("display_set_dark_mode", enabled=True)),
    ("display", "go back to the light theme", lambda a, n, s, f, q, d: _t("display_set_dark_mode", enabled=False)),
    ("system", "turn the wifi off", lambda a, n, s, f, q, d: _t("system_toggle", feature="wifi", enabled=False)),
    ("system", "bluetooth on please", lambda a, n, s, f, q, d: _t("system_toggle", feature="bluetooth", enabled=True)),
    ("display", "how bright is my screen at the moment", lambda a, n, s, f, q, d: _t("display_get_brightness")),
    ("display", "am i on the dark theme right now", lambda a, n, s, f, q, d: _t("display_get_dark_mode")),
    ("system", "is the wifi switched on", lambda a, n, s, f, q, d: _t("system_get_toggle", feature="wifi")),
    ("browser", "hop to the tab on the right", lambda a, n, s, f, q, d: _t("browser_tab_switch", relative="next")),
    ("system", "take a picture of my screen", lambda a, n, s, f, q, d: _t("system_screenshot", target="screen")),
    ("system", "show me the sound settings", lambda a, n, s, f, q, d: _t("settings_open", pane="sound")),
    ("browser", "go to {s}", lambda a, n, s, f, q, d: _t("browser_open_url", url=s)),
    ("browser", "open a fresh tab", lambda a, n, s, f, q, d: _t("browser_tab_new")),
    ("browser", "refresh the page", lambda a, n, s, f, q, d: _t("browser_reload")),
    ("media", "pause the music", lambda a, n, s, f, q, d: _t("media_play_pause")),
    ("media", "skip this song", lambda a, n, s, f, q, d: _t("media_next")),
    ("media", "play the last track again", lambda a, n, s, f, q, d: _t("media_previous")),
    ("files", "find my {q} file", lambda a, n, s, f, q, d: _t("file_search", query=q)),
    ("files", "pull up {f}", lambda a, n, s, f, q, d: _t("file_open", path=f)),
    ("files", "show {f} in the file manager", lambda a, n, s, f, q, d: _t("file_reveal", path=f)),
    ("ui", "press {k}", None),  # filled below (needs a chord)
    ("multi", "open {a} and then turn the volume down {n}", lambda a, n, s, f, q, d: _t("app_open", app=a) + _t("audio_change_volume", delta=-n)),
    ("multi", "mute everything and lock the screen", lambda a, n, s, f, q, d: _t("audio_mute", muted=True) + _t("system_lock")),
]
CHORDS = [("command c", "copy"), ("command v", "paste"), ("command shift 4", "the screenshot shortcut")]
CLARIFY = ["make it better", "do the thing from before", "fix it", "turn it down", "open that", "close it"]
NO_TOOL = ["what's two plus two", "tell me a joke", "who wrote moby dick", "thanks, that's all"]


def heldout_phrasing(n: int = 400, seed: int = 4242) -> list[dict[str, Any]]:
    rng = random.Random(seed)
    idx = tool_index()
    rows, seen = [], set()
    tries = 0
    while len(rows) < n and tries < n * 40:
        tries += 1
        r = rng.random()
        a, nn, s, f, q, d = (rng.choice(HELD_APPS), rng.choice([5, 10, 15, 20, 30]), rng.choice(HELD_SITES), rng.choice(HELD_FILES),
                              rng.choice(HELD_QUERIES), rng.choice(HELD_DEVICES))
        if r < 0.08:
            utt, target, domain = rng.choice(CLARIFY), {"kind": "clarify", "text": ""}, "clarify"
        elif r < 0.12:
            utt, target, domain = rng.choice(NO_TOOL), {"kind": "no_tool", "text": ""}, "no_tool"
        else:
            domain, tpl, build = rng.choice(TEMPLATES)
            if build is None:
                chord, label = rng.choice(CHORDS)
                utt, calls = f"hit {label}", _t("ui_key", chord=chord)
            else:
                utt, calls = tpl.format(a=a, n=nn, s=s, f=f, q=q, d=d), build(a, nn, s, f, q, d)
            for c in calls:
                bad = validate_call(ToolCall(c["name"], c["arguments"]), idx)
                if bad:
                    raise AssertionError(f"heldout template bug {utt!r}: {bad}")
            target = {"kind": "calls", "calls": calls}
        key = utt.casefold() + json.dumps(target, sort_keys=True)
        if key in seen:
            continue
        seen.add(key)
        rows.append({"id": f"held-{len(rows):04d}", "source": "heldout-phrasing", "category": domain, "domain": domain,
                     "platform": "macos" if rng.random() < 0.5 else "windows", "context": {"frontmost_app": rng.choice(HELD_APPS)},
                     "messages": [{"role": "user", "content": utt}], "tools": "nightfoll", "target": target, "split": "test"})
    return rows


def load_suite_rows(path: str, split: str | None = None) -> list[dict[str, Any]]:
    """evals/commands/suite.v1.jsonl rows -> unified planner rows. split: 'test' (sealed), 'dev', or None for all."""
    out = []
    for r in read_jsonl(path):
        if split and r.get("split") != split:
            continue
        if r.get("expect") == "call":
            target = {"kind": "calls", "calls": [{"name": c["tool"], "arguments": c.get("args", {})} for c in r["calls"]]}
        else:
            target = {"kind": "clarify", "text": ""}
        plat = r.get("platform", "any")
        out.append({"id": f"suite-{r['id']}", "source": "evals-suite-v1", "category": r.get("family", ""), "domain": r.get("domain", ""),
                    "platform": plat if plat in ("macos", "windows") else "generic", "context": r.get("context") or {},
                    "messages": [{"role": "user", "content": r["text"]}], "tools": "nightfoll", "target": target, "split": r.get("split", "dev"),
                    "unordered": bool(r.get("unordered"))})
    return out


def main(argv=None) -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--suite", required=True, help="path to evals/commands/suite.v1.jsonl (git show origin/ws/evals:... > file)")
    ap.add_argument("--out", required=True)
    ap.add_argument("--n-heldout", type=int, default=400)
    a = ap.parse_args(argv)
    out = os.path.expanduser(a.out)
    os.makedirs(out, exist_ok=True)
    sealed, dev = load_suite_rows(a.suite, "test"), load_suite_rows(a.suite, "dev")
    held = heldout_phrasing(a.n_heldout)
    write_jsonl(os.path.join(out, "sealed_test.jsonl"), sealed)
    write_jsonl(os.path.join(out, "dev.jsonl"), dev)
    write_jsonl(os.path.join(out, "heldout_phrasing.jsonl"), held)
    from .data_plan import utterance_hash

    hs = sorted({utterance_hash(r["messages"][-1]["content"]) for r in sealed + held})
    with open(os.path.join(out, "exclude_hashes.txt"), "w") as f:
        f.write("\n".join(hs) + "\n")
    print(json.dumps({"sealed_test": len(sealed), "dev": len(dev), "heldout_phrasing": len(held), "out": out}))


if __name__ == "__main__":
    main()

"""Contract tests for spec/os_terms/{macos,windows}.json.

Run from the repo root:  python3 -m unittest discover -s spec/tests -v
Needs the `jsonschema` package; the schema checks are skipped without it.
"""
import json
import re
import unittest
from collections import defaultdict
from pathlib import Path

try:
    from jsonschema import Draft202012Validator
except ImportError:  # pragma: no cover
    Draft202012Validator = None

ROOT = Path(__file__).resolve().parents[2]
TOOLS = {t["name"]: t for t in json.loads((ROOT / "spec" / "tools.json").read_text())["tools"]}
FILES = {"macos": ROOT / "spec" / "os_terms" / "macos.json", "windows": ROOT / "spec" / "os_terms" / "windows.json"}
DATA = {p: json.loads(f.read_text()) for p, f in FILES.items()}
MODS = {"cmd", "command", "shift", "option", "opt", "alt", "ctrl", "control", "win", "super", "fn"}
KEY = re.compile(r"^([a-z0-9`.,;/\[\]=\-\\']|f([1-9]|1[0-9]|20)|space|tab|esc|escape|enter|return|delete|backspace|home|end|left|right|up|down|prtsc|pageup|pagedown|comma|period)$")
KINDS = {"part", "app", "pane", "key", "folder", "action", "setting", "widget"}
# A spoken word two non-pane terms may both list on purpose (the user could mean either, so
# the lookup shows both lines).
SHARED = {"task manager", "force quit", "spotlight", "control center", "control centre", "mission control", "dock",
          "snap", "snip", "spaces", "desktops", "launchpad", "search bar", "taskbar", "trash", "bin", "settings",
          "action center", "action centre", "icloud", "select all", "undo", "new folder", "hidden files",
          "show hidden files", "rename a file", "copy and paste", "copy paste", "clipboard", "pasteboard", "mute",
          "screenshot", "screen capture", "screen shot", "print screen", "lock screen", "lockscreen", "emoji picker",
          "emojis", "symbols", "show desktop", "full screen", "system settings", "control panel", "preferences",
          "windows settings", "sidebar", "favorites", "favourites", "downloads folder", "downloads stack",
          "dock folder downloads", "my downloads", "download folder", "login items", "startup items", "do not disturb",
          "wifi", "bluetooth", "airplane mode", "capture region", "find in page", "brightness settings"}


def chord_ok(chord):
    parts = chord.lower().replace(" ", "").split("+")
    if chord.endswith("++"):
        return False
    if chord in ("win", "super"):
        return True
    keys = [p for p in parts if p not in MODS]
    return len(keys) == 1 and bool(KEY.match(keys[0])) and all(p in MODS for p in parts[:-1] or [])


class OsTerms(unittest.TestCase):
    def each(self):
        for plat, d in DATA.items():
            for t in d["terms"]:
                yield plat, t

    def test_shape_and_style(self):
        for plat, d in DATA.items():
            self.assertEqual(d["platform"], plat)
            ids = [t["id"] for t in d["terms"]]
            self.assertEqual(len(ids), len(set(ids)), plat)
            names = [t["name"].lower() for t in d["terms"]]
            self.assertEqual(len(names), len(set(names)), plat)
        for plat, t in self.each():
            for k in ("id", "name", "kind", "core", "synonyms", "what", "where", "tools"):
                self.assertIn(k, t, (plat, t.get("id")))
            self.assertIn(t["kind"], KINDS, t["id"])
            self.assertTrue(t["tools"], t["id"])
            for s in t["synonyms"]:
                self.assertEqual(s, s.lower(), (plat, t["id"], s))
                self.assertEqual(s, s.strip(), (plat, t["id"], s))
            self.assertEqual(len(t["synonyms"]), len(set(t["synonyms"])), (plat, t["id"]))
            self.assertLessEqual(len(t["what"]), 260, t["id"])
        for f in FILES.values():
            text = f.read_text()
            self.assertNotIn("\u2014", text)
            self.assertTrue(text.endswith("}\n") and not text.endswith("\n\n"))
            self.assertFalse(any(l != l.rstrip() for l in text.splitlines()))

    def test_core_size(self):
        for plat, d in DATA.items():
            n = sum(1 for t in d["terms"] if t["core"])
            self.assertTrue(12 <= n <= 20, (plat, n))
            self.assertGreaterEqual(len(d["terms"]), 80, plat)

    def test_core_terms_have_a_short_brief(self):
        for plat, t in self.each():
            if t["core"]:
                self.assertTrue(0 < len(t.get("brief", "")) <= 230, (plat, t["id"], len(t.get("brief", ""))))

    def test_synonyms_do_not_collide_by_accident(self):
        for plat, d in DATA.items():
            seen = defaultdict(list)
            for t in d["terms"]:
                for s in [t["name"].lower()] + t["synonyms"]:
                    seen[s].append(t["id"])
            kind = {t["id"]: t["kind"] for t in d["terms"]}
            bad = {s: ids for s, ids in seen.items() if len(set(ids)) > 1 and s not in SHARED
                   and not any(kind[i] in ("pane", "setting") for i in ids)}
            self.assertEqual(bad, {}, plat)

    def test_chords_are_ui_key_chords(self):
        for plat, t in self.each():
            for k in t.get("keys", []):
                self.assertTrue(chord_ok(k["chord"]), (plat, t["id"], k))
            for c in t["tools"]:
                if c["tool"] == "ui_key":
                    self.assertTrue(chord_ok(c["args"]["chord"]), (plat, t["id"], c))
            for fc in t.get("fast", {}).get("calls", []):
                self.assertIn(fc["tool"], ("ui_key", "app_open", "control_center", "menubar_click"))
                if fc["tool"] == "ui_key":
                    self.assertTrue(chord_ok(fc["args"]["chord"]))

    @unittest.skipIf(Draft202012Validator is None, "jsonschema is not installed")
    def test_every_example_call_is_a_valid_spec_call(self):
        for plat, t in self.each():
            calls = [(c["tool"], c["args"]) for c in t["tools"]]
            calls += [(c["tool"], c["args"]) for c in t.get("fast", {}).get("calls", [])]
            for tool, args in calls:
                self.assertIn(tool, TOOLS, (plat, t["id"], tool))
                self.assertIn(plat, TOOLS[tool]["platforms"])
                errs = list(Draft202012Validator(TOOLS[tool]["input_schema"]).iter_errors(args))
                self.assertEqual(errs, [], (plat, t["id"], tool, args))

    def test_fast_names_are_listed_synonyms(self):
        for plat, t in self.each():
            f = t.get("fast")
            if f:
                for n in f["names"]:
                    self.assertIn(n, [t["name"].lower()] + t["synonyms"], (plat, t["id"], n))


if __name__ == "__main__":
    unittest.main()

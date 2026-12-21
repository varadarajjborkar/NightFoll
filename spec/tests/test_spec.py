"""Contract tests for spec/versions/tools.0.3.2.json (the computer contract) for 0.4.0 (versions/tools.0.4.0.json) for 0.5.0 (versions/tools.0.5.0.json) and for 0.6.0 (spec/tools.json).

Run from the repo root:  python3 -m unittest discover -s spec/tests -v
Needs the `jsonschema` package; the tests are skipped without it.
"""
import copy
import json
import unittest
from pathlib import Path

try:
    from jsonschema import Draft202012Validator
except ImportError:  # pragma: no cover
    Draft202012Validator = None

ROOT = Path(__file__).resolve().parents[2]
NEW = json.loads((ROOT / "spec" / "versions" / "tools.0.3.2.json").read_text())
V040 = json.loads((ROOT / "spec" / "versions" / "tools.0.4.0.json").read_text())
V050 = json.loads((ROOT / "spec" / "versions" / "tools.0.5.0.json").read_text())
V060 = json.loads((ROOT / "spec" / "tools.json").read_text())
OLD = json.loads((ROOT / "spec" / "versions" / "tools.0.2.0.json").read_text())
NEW_BY = {t["name"]: t for t in NEW["tools"]}
OLD_BY = {t["name"]: t for t in OLD["tools"]}
STABLE_KEYS = ("type", "enum", "default", "minimum", "maximum")
NEW_PARAMS = {
    "ui_click": {"modifiers", "hold_ms"},
    "ui_move": {"ref", "x", "y", "hold_ms", "modifiers"},
    "ui_drag": {"from_ref", "from_x", "from_y", "to_ref", "to_x", "to_y", "path", "button", "modifiers", "duration_ms", "hold_ms"},
    "ui_scroll": {"x", "y"},
    "ui_key": {"hold_ms"},
}


def check(tool, args):
    """Return the list of schema errors for a call (empty when valid)."""
    v = Draft202012Validator(NEW_BY[tool]["input_schema"])
    return [e.message for e in v.iter_errors(args)]


V030 = json.loads((ROOT / "spec" / "versions" / "tools.0.3.0.json").read_text())
V031 = json.loads((ROOT / "spec" / "versions" / "tools.0.3.1.json").read_text())
V031_BY = {t["name"]: t for t in V031["tools"]}
GUI_TOOLS = ["menu_select", "menu_list", "menubar_click", "control_center"]


@unittest.skipIf(Draft202012Validator is None, "jsonschema is not installed")
class Patch032(unittest.TestCase):
    """0.3.2 adds four macOS-only tools and only describes settings_open more fully."""

    def test_only_gui_tools_added_at_the_end(self):
        self.assertEqual(V031["version"], "0.3.1")
        self.assertEqual([t["name"] for t in NEW["tools"]][:52], [t["name"] for t in V031["tools"]])
        self.assertEqual([t["name"] for t in NEW["tools"]][52:], GUI_TOOLS)
        for name in GUI_TOOLS:
            self.assertEqual(NEW_BY[name]["platforms"], ["macos"])
            self.assertEqual(NEW_BY[name]["risk"], "safe")

    def test_existing_tools_unchanged_except_the_settings_open_text(self):
        for name, old in V031_BY.items():
            new = NEW_BY[name]
            if name == "settings_open":
                self.assertEqual(old["input_schema"]["required"], new["input_schema"]["required"])
                self.assertEqual(old["input_schema"]["properties"]["pane"]["type"], new["input_schema"]["properties"]["pane"]["type"])
                self.assertEqual(old["input_schema"]["properties"]["pane"]["default"], new["input_schema"]["properties"]["pane"]["default"])
                self.assertNotIn("enum", new["input_schema"]["properties"]["pane"])
            else:
                self.assertEqual(old, new, name)

    def test_gui_calls(self):
        good = [
            ("menu_select", {"path": ["File"]}),
            ("menu_select", {"path": ["Edit", "Find", "Find..."], "app": "Safari"}),
            ("menu_list", {}),
            ("menu_list", {"scope": "extras"}),
            ("menu_list", {"path": ["View"]}),
            ("menubar_click", {"item": "control_center"}),
            ("control_center", {"action": "open"}),
            ("control_center", {"action": "toggle", "item": "airdrop", "enabled": True}),
            ("control_center", {"action": "list", "keep_open": True}),
            ("settings_open", {"pane": "privacy_screen_recording"}),
        ]
        for tool, args in good:
            self.assertEqual(check(tool, args), [], (tool, args))
        bad = [
            ("menu_select", {}),
            ("menu_select", {"path": []}),
            ("menu_select", {"path": ["a", "b", "c", "d", "e", "f", "g"]}),
            ("menubar_click", {}),
            ("control_center", {"action": "explode"}),
            ("control_center", {"item": "wifi"}),
            ("control_center", {"action": "open", "extra": 1}),
        ]
        for tool, args in bad:
            self.assertNotEqual(check(tool, args), [], (tool, args))

    def test_wifi_off_through_control_center_asks(self):
        rule = NEW_BY["control_center"]["risk_rules"][0]
        self.assertEqual(rule["risk"], "confirm")
        self.assertEqual(rule["when"]["item"], {"equals": "wifi"})
        self.assertEqual(rule["when"]["enabled"], {"equals": False})


@unittest.skipIf(Draft202012Validator is None, "jsonschema is not installed")
class Patch031(unittest.TestCase):
    """0.3.1 only relaxes the risk rule of ui_key (user decision 2026-12-19)."""

    def test_only_the_ui_key_rule_changed(self):
        self.assertEqual(V030["version"], "0.3.0")
        self.assertEqual([t["name"] for t in V030["tools"]], [t["name"] for t in V031["tools"]])
        for old, new in zip(V030["tools"], V031["tools"]):
            if old["name"] == "ui_key":
                self.assertEqual(old["input_schema"], new["input_schema"])
                self.assertNotEqual(old.get("risk_rules"), new.get("risk_rules"))
                o = {k: v for k, v in old.items() if k != "risk_rules"}
                n = {k: v for k, v in new.items() if k != "risk_rules"}
                self.assertEqual(o, n)
            else:
                self.assertEqual(old, new, old["name"])
        self.assertEqual({k: v for k, v in V030.items() if k not in ("tools", "version")},
                         {k: v for k, v in V031.items() if k not in ("tools", "version")})

    def test_chords_after_the_decision(self):
        chords = set(V031_BY["ui_key"]["risk_rules"][0]["when"]["chord"]["in"])
        old = set(V030["tools"][[t["name"] for t in V030["tools"]].index("ui_key")]["risk_rules"][0]["when"]["chord"]["in"])
        self.assertEqual(old - chords, {"cmd+q", "command+q", "ctrl+q", "alt+f4", "cmd+delete", "cmd+backspace"})
        self.assertEqual(chords - old, set())
        self.assertIn("cmd+shift+delete", chords)  # empty Trash still asks
        for c in ("cmd+q", "alt+f4", "cmd+delete"):
            self.assertNotIn(c, chords)

    def test_every_030_call_is_still_valid(self):
        v = {t["name"]: Draft202012Validator(t["input_schema"]) for t in V031["tools"]}
        for t in V030["tools"]:
            self.assertEqual(t["input_schema"], V031_BY[t["name"]]["input_schema"])


@unittest.skipIf(Draft202012Validator is None, "jsonschema is not installed")
class SpecContract(unittest.TestCase):
    def test_versions(self):
        self.assertEqual(NEW["version"], "0.3.2")
        self.assertEqual(OLD["version"], "0.2.0")
        self.assertEqual(len(OLD["tools"]), 50)
        self.assertEqual(len(NEW["tools"]), 56)

    def test_names_unique_and_schemas_valid(self):
        names = [t["name"] for t in NEW["tools"]]
        self.assertEqual(len(names), len(set(names)))
        for t in NEW["tools"]:
            Draft202012Validator.check_schema(t["input_schema"])
            self.assertIs(t["input_schema"].get("additionalProperties"), False, t["name"])
            self.assertIn(t["risk"], ("safe", "confirm"))
            self.assertTrue(set(t["platforms"]) <= {"macos", "windows"})

    def test_only_two_tools_added(self):
        self.assertEqual(set(NEW_BY) - set(OLD_BY), {"ui_move", "ui_drag", *GUI_TOOLS})
        self.assertEqual(set(OLD_BY) - set(NEW_BY), set())

    def test_changes_are_additive(self):
        for name, old in OLD_BY.items():
            new = NEW_BY[name]
            self.assertEqual(old["risk"], new["risk"], name)
            self.assertEqual(old["platforms"], new["platforms"], name)
            self.assertEqual(old["idempotent"], new["idempotent"], name)
            oprops, nprops = old["input_schema"]["properties"], new["input_schema"]["properties"]
            for p, odef in oprops.items():
                self.assertIn(p, nprops, f"{name}.{p} was removed")
                for key in STABLE_KEYS:
                    self.assertEqual(odef.get(key), nprops[p].get(key), f"{name}.{p}.{key} changed")
            self.assertLessEqual(set(new["input_schema"]["required"]), set(old["input_schema"]["required"]), name)
            self.assertEqual(set(nprops) - set(oprops), NEW_PARAMS.get(name, set()), name)

    def test_old_calls_still_validate(self):
        """Every 0.2.0 call in the command suite is valid against 0.3.0."""
        suite = ROOT / "evals" / "commands" / "suite.v1.jsonl"
        n = 0
        for line in suite.read_text().splitlines():
            row = json.loads(line)
            for c in row.get("calls") or []:
                if c["tool"] in OLD_BY:
                    self.assertEqual(check(c["tool"], c["args"]), [], (row["id"], c))
                    n += 1
        self.assertGreater(n, 500)

    def test_new_parameters_accept_valid_calls(self):
        good = [
            ("ui_click", {"ref": "e3", "modifiers": ["cmd"]}),
            ("ui_click", {"x": 10, "y": 20.5, "modifiers": ["shift", "alt"], "hold_ms": 800}),
            ("ui_move", {"x": 100, "y": 200, "hold_ms": 1200}),
            ("ui_move", {"ref": "e9", "hold_ms": 500, "modifiers": ["ctrl"]}),
            ("ui_drag", {"from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4}),
            ("ui_drag", {"from_ref": "e1", "to_ref": "e2", "button": "right", "duration_ms": 900, "hold_ms": 300}),
            ("ui_drag", {"from_x": 1, "from_y": 2, "to_x": 9, "to_y": 9, "path": [{"x": 3, "y": 3}, {"x": 5, "y": 4}], "modifiers": ["option"]}),
            ("ui_scroll", {"dy": 5, "x": 400, "y": 300}),
            ("ui_scroll", {"dx": -80, "ref": "e2"}),
            ("ui_key", {"chord": "space", "hold_ms": 2000}),
        ]
        for tool, args in good:
            self.assertEqual(check(tool, args), [], (tool, args))

    def test_new_parameters_reject_bad_calls(self):
        bad = [
            ("ui_click", {"modifiers": ["hyper"], "x": 1, "y": 1}),
            ("ui_click", {"x": 1, "y": 1, "hold_ms": 10001}),
            ("ui_click", {"x": 1, "y": 1, "hold_ms": -1}),
            ("ui_move", {"x": 1, "y": 1, "hold_ms": 60000}),
            ("ui_move", {"x": 1, "y": 1, "speed": 3}),
            ("ui_drag", {"from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4, "duration_ms": 10001}),
            ("ui_drag", {"from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4, "button": "back"}),
            ("ui_drag", {"from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4, "path": [{"x": 1}]}),
            ("ui_drag", {"from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4, "path": [[1, 2]]}),
            ("ui_drag", {"x": 1, "y": 2, "to_x": 3, "to_y": 4}),
            ("ui_key", {"chord": "a", "hold_ms": 11000}),
            ("ui_scroll", {"dy": 1.5}),
        ]
        for tool, args in bad:
            self.assertNotEqual(check(tool, args), [], (tool, args))

    def test_time_limits_are_capped_everywhere(self):
        for name, t in NEW_BY.items():
            for p, d in t["input_schema"]["properties"].items():
                if p.endswith("_ms"):
                    self.assertEqual(d.get("maximum"), 10000, f"{name}.{p}")
                    self.assertEqual(d.get("minimum"), 0, f"{name}.{p}")

    def test_path_is_bounded(self):
        path = NEW_BY["ui_drag"]["input_schema"]["properties"]["path"]
        self.assertEqual(path["maxItems"], 200)

    def test_conventions_and_risk_rules(self):
        conv = NEW["conventions"]
        for key in ("coordinates", "modifiers", "holds", "risk_rules"):
            self.assertIn(key, conv)
        self.assertEqual(conv["modifiers"]["values"], NEW_BY["ui_click"]["input_schema"]["properties"]["modifiers"]["items"]["enum"])
        for name, t in NEW_BY.items():
            for r in t.get("risk_rules", []):
                self.assertEqual(r["risk"], "confirm", name)
                self.assertTrue(r["reason"])
                for arg, cond in r["when"].items():
                    self.assertIn(arg, t["input_schema"]["properties"], f"{name}: rule on unknown arg {arg}")
                    self.assertTrue(set(cond) <= {"equals", "in", "ends_with_any", "present"}, cond)
        self.assertIn("risk_rules", NEW_BY["app_quit"])
        self.assertIn("risk_rules", NEW_BY["file_open"])

    def test_examples_file(self):
        path = ROOT / "spec" / "examples" / "0.3.0_new_tools.jsonl"
        if not path.exists():
            self.skipTest("examples file not written yet")
        rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
        self.assertGreaterEqual(len(rows), 40)
        self.assertLessEqual(len(rows), 60)
        seen = {}
        for r in rows:
            self.assertTrue(r["text"].strip())
            self.assertTrue(r["calls"])
            for c in r["calls"]:
                self.assertIn(c["tool"], NEW_BY, r["id"])
                self.assertEqual(check(c["tool"], c["args"]), [], (r["id"], c))
                key = c["tool"]
                seen[key] = seen.get(key, 0) + 1
                for p in c["args"]:
                    seen[f"{key}.{p}"] = seen.get(f"{key}.{p}", 0) + 1
        for tool, params in NEW_PARAMS.items():
            if tool in ("ui_move", "ui_drag"):
                self.assertGreaterEqual(seen.get(tool, 0), 3, tool)
            for p in params:
                self.assertGreaterEqual(seen.get(f"{tool}.{p}", 0), 3, f"{tool}.{p}")
        self.assertGreaterEqual(seen.get("ui_click.modifiers", 0), 3)


if __name__ == "__main__":
    unittest.main()


@unittest.skipIf(Draft202012Validator is None, "jsonschema is not installed")
class Spec040(unittest.TestCase):
    """0.4.0 adds the Android tools and nothing else (promoted 2026-12-21)."""

    def test_version_and_shape(self):
        self.assertEqual(V040["version"], "0.4.0")
        self.assertNotIn("status", V040)
        self.assertEqual(len(V040["tools"]), 60)
        for t in V040["tools"]:
            Draft202012Validator.check_schema(t["input_schema"])
            self.assertIs(t["input_schema"].get("additionalProperties"), False, t["name"])
            self.assertTrue(set(t["platforms"]) <= {"macos", "windows", "android"}, t["name"])

    def test_every_032_tool_is_unchanged_except_the_android_platform(self):
        by = {t["name"]: t for t in V040["tools"]}
        for old in NEW["tools"]:
            new = dict(by[old["name"]])
            self.assertEqual(new["platforms"][: len(old["platforms"])], old["platforms"], old["name"])
            self.assertLessEqual(set(new["platforms"]) - set(old["platforms"]), {"android"})
            new["platforms"] = old["platforms"]
            self.assertEqual(new, old, old["name"])

    def test_the_new_tools_are_android_only(self):
        added = [t for t in V040["tools"] if t["name"] not in {o["name"] for o in NEW["tools"]}]
        self.assertEqual(sorted(t["name"] for t in added),
                         ["app_list_installed", "device_info", "device_nav", "ui_swipe"])
        for t in added:
            self.assertEqual(t["platforms"], ["android"])


BOUND = ["ui_click", "ui_move", "ui_drag", "ui_scroll", "ui_swipe", "ui_type", "ui_key"]


@unittest.skipIf(Draft202012Validator is None, "jsonschema is not installed")
class Spec050(unittest.TestCase):
    """0.5.0 (state-bound actions) only adds an optional state_id and result fields."""

    def test_version_and_shape(self):
        self.assertEqual(V050["version"], "0.5.0")
        self.assertEqual(len(V050["tools"]), 60)
        for t in V050["tools"]:
            Draft202012Validator.check_schema(t["input_schema"])
            self.assertIs(t["input_schema"].get("additionalProperties"), False, t["name"])

    def test_only_state_id_is_added_to_the_acting_tools(self):
        old = {t["name"]: t for t in V040["tools"]}
        self.assertEqual([t["name"] for t in V050["tools"]], [t["name"] for t in V040["tools"]])
        for t in V050["tools"]:
            o = copy.deepcopy(old[t["name"]])
            n = copy.deepcopy(t)
            if t["name"] in BOUND:
                sid = n["input_schema"]["properties"].pop("state_id")
                self.assertEqual(sid["type"], "string")
                self.assertEqual(n["input_schema"]["properties"].pop("continues")["type"], "boolean")
                self.assertNotIn("state_id", n["input_schema"].get("required", []))
            else:
                self.assertNotIn("state_id", n["input_schema"]["properties"], t["name"])
            self.assertEqual(n, o, t["name"])

    def test_every_0_4_0_call_is_still_valid(self):
        by = {t["name"]: t for t in V050["tools"]}
        for name in BOUND:
            v = Draft202012Validator(by[name]["input_schema"])
            v.validate({"chord": "enter"} if name == "ui_key" else {"text": "x"} if name == "ui_type"
                       else {"direction": "up"} if name == "ui_swipe" else {})
            if name == "ui_click":
                v.validate({"x": 1, "y": 2, "state_id": "st-1"})

    def test_error_codes_and_result_contract(self):
        self.assertEqual(V050["error_codes"], V040["error_codes"])
        self.assertIn("outcome", V050["result_shape"])
        self.assertIn("state_id", V050["result_shape"])
        self.assertIn("state_binding", V050["conventions"])
        for k, v in V040["result_shape"].items():
            self.assertEqual(V050["result_shape"][k], v)


@unittest.skipIf(Draft202012Validator is None, "jsonschema is not installed")
class Spec060(unittest.TestCase):
    """0.6.0 adds window_arrange (macOS) and changes nothing else."""

    def test_version_and_shape(self):
        self.assertEqual(V060["version"], "0.6.0")
        self.assertEqual(len(V060["tools"]), 61)
        for t in V060["tools"]:
            Draft202012Validator.check_schema(t["input_schema"])
            self.assertIs(t["input_schema"].get("additionalProperties"), False, t["name"])

    def test_only_window_arrange_is_added_and_everything_else_is_identical(self):
        old = {t["name"]: t for t in V050["tools"]}
        added = [t for t in V060["tools"] if t["name"] not in old]
        self.assertEqual([t["name"] for t in added], ["window_arrange"])
        self.assertEqual(added[0]["platforms"], ["macos"])
        for t in V060["tools"]:
            if t["name"] in old:
                self.assertEqual(t, old[t["name"]], t["name"])
        for k in ("error_codes", "result_shape", "conventions"):
            self.assertEqual(V060[k], V050[k], k)

    def test_calls(self):
        t = {x["name"]: x for x in V060["tools"]}["window_arrange"]
        v = Draft202012Validator(t["input_schema"])
        for ok in [
            {"windows": [{"app": "Comet"}, {"app": "WhatsApp"}]},
            {"windows": [{"app": "Comet"}, {"app": "WhatsApp"}], "ratios": [70, 30], "direction": "columns"},
            {"ratios": [2, 1]},
            {"windows": [{"app": "WhatsApp"}], "position": "left"},
            {"windows": [{"app": "Comet"}], "adjust": "bigger", "step": 15},
            {"position": "right"},
            {"windows": [{"app": "A"}, {"app": "B"}, {"app": "C"}, {"app": "D"}], "direction": "grid"},
            {"windows": [{"app": "A"}, {"app": "B"}, {"app": "C"}], "direction": "main_left", "ratios": [60, 40]},
            {"windows": [{"app": "Comet"}], "percent": 60},
            {"which": "left", "adjust": "smaller"},
            {"direction": "rows"},
        ]:
            self.assertEqual(list(v.iter_errors(ok)), [], ok)
        for bad in [
            {"windows": []},
            {"windows": [{"title": "x"}]},
            {"ratios": [0, 1]},
            {"position": "middle"},
            {"adjust": "huge"},
            {"step": 80},
            {"direction": "diagonal"},
            {"windows": [{"app": "A"}] * 5},
            {"percent": 100},
            {"percent": 0},
            {"which": "middle"},
            {"unknown": 1},
        ]:
            self.assertNotEqual(list(v.iter_errors(bad)), [], bad)

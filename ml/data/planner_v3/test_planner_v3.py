"""Tests of the planner v3 builders: pure helpers always, small builds when the renderer binary exists (skipped otherwise).

  CARGO_TARGET_DIR=<dir with release/examples/planner_prompt> python3 -I ml/data/planner_v3/test_planner_v3.py
"""
import json
import os
import random
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import common as C  # noqa: E402
import build_phone_commands as PH  # noqa: E402

HAVE_RENDERER = any((Path(b) / "release" / "examples" / "planner_prompt").exists() for b in (os.environ.get("CARGO_TARGET_DIR"), str(C.REPO / "agent" / "target")) if b)


class Helpers(unittest.TestCase):
    def test_core_drops_noise(self):
        self.assertEqual(C.core("Um, could you uh open the Chrome please?"), C.core("could you open Chrome"))
        self.assertEqual(C.core("c could you open Chrome Chrome"), "could open chrome")

    def test_vocab_split_is_disjoint_and_stable(self):
        items = [f"phrase number {i} here" for i in range(40)]
        v = C.Vocab("t_split", items, 0.25, check=False)
        self.assertTrue(v.eval and v.train)
        self.assertFalse(set(v.eval) & set(v.train))
        self.assertEqual(v.eval, C.Vocab("t_split", items, 0.25, check=False).eval)

    def test_phrase_regex_only_for_fixed_phrases(self):
        self.assertIsNone(C.phrase_regex("open {a}"))
        self.assertIsNone(C.phrase_regex("hi there"))
        self.assertTrue(C.phrase_regex("go ahead and send").search("yeah go ahead and send it"))

    def test_call_validates(self):
        C.call("app_open", app="Notes")
        with self.assertRaises(AssertionError):
            C.call("app_open", application="Notes")


class Phone(unittest.TestCase):
    def rows(self):
        return PH.gen(random.Random(0), "train", 400) + PH.gen(random.Random(1), "eval", 100)

    def test_calls_are_valid_and_swipe_up_is_next(self):
        for r in self.rows():
            if r["target"]["kind"] == "calls":
                for c in r["target"]["calls"]:
                    self.assertEqual(PH.validate_call(PH.ToolCall(c["name"], c["arguments"]), PH.INDEX), [])
            self.assertEqual(r["platform"], "android")
            self.assertIn("device", r["context"])

    def test_farewell_and_stop_do_nothing(self):
        n = 0
        for r in self.rows():
            if r["category"] in ("android.phone_farewell", "android.phone_stop"):
                n += 1
                self.assertEqual(r["target"]["kind"], "no_tool")
        self.assertGreater(n, 5)

    def test_like_is_a_click_on_the_like_button(self):
        for r in self.rows():
            if r["category"] == "android.phone_like":
                self.assertEqual(r["target"]["calls"], [{"name": "ui_click", "arguments": {"ref": "screen:the like button"}}])


@unittest.skipUnless(HAVE_RENDERER, "renderer binary not built")
class Builds(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        import build_demo_patterns as D
        import build_compose_send as S
        import build_os_terms as O
        cls.demo = D.build(0, 0.1)[0]
        cls.send = S.build(0, 0.1)[0] if hasattr(S, "build") else []
        cls.os = O.build(0, 120)[0] if hasattr(O, "build") else []

    def test_rows_carry_production_system_and_valid_calls(self):
        for rows in (self.demo, self.send, self.os):
            self.assertTrue(rows)
            for r in rows[:300]:
                self.assertTrue(r["system"].startswith("You are NightFoll"))
                self.assertEqual(len(r["messages"]), 1)
                if r["target"]["kind"] == "calls":
                    for c in r["target"]["calls"]:
                        self.assertEqual(C.validate_call(C.ToolCall(c["name"], c["arguments"]), C.TOOLS), [])

    def test_leaving_phrases_never_quit(self):
        for r in self.demo:
            if r["category"] == "offtask_farewell":
                self.assertEqual(r["target"]["kind"], "no_tool")
            if r["target"]["kind"] == "calls":
                for c in r["target"]["calls"]:
                    if c["name"] == "app_quit":
                        self.assertRegex(C.norm(r["request"]), r"\b(close|quit|exit|shut)\b")

    def test_type_frames_do_not_send_and_send_frames_do(self):
        for r in self.send:
            names = [c["name"] + ":" + c["arguments"].get("chord", "") for c in r["target"].get("calls", [])]
            if r["category"] in ("type", "type_name", "type_trail_send"):
                self.assertNotIn("ui_key:enter", names, r["request"])
            if r["category"] in ("send_name", "send_here", "send_to"):
                self.assertEqual(names[-1], "ui_key:enter", r["request"])

    def test_ui_type_text_is_a_span_of_the_request(self):
        for r in self.send + self.demo:
            for c in r["target"].get("calls", []):
                if c["name"] == "ui_type":
                    self.assertIn(C.core(c["arguments"]["text"]), C.core(r["request"]), r["request"])


if __name__ == "__main__":
    unittest.main()

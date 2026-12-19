"""Smoke test for build.py: needs the context_render example binary (skipped when absent).

  python3 -I ml/data/context_block/test_build.py
"""
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build  # noqa: E402


def helper():
    tgt = Path(os.environ.get("CARGO_TARGET_DIR", build.REPO / "agent" / "target"))
    return tgt / "release" / "examples" / "context_render"


@unittest.skipUnless(helper().exists(), "context_render example not built")
class BuildTest(unittest.TestCase):
    def test_small_build_is_clean(self):
        with tempfile.TemporaryDirectory() as d:
            a = type("A", (), dict(out=d, n_states=300, n_plain=60, seed=1, plain_from=None, helper=str(helper()), no_hide=False))()
            s = build.build(a)
            self.assertEqual(s["state_overlap_train_test"], 0)
            self.assertEqual(s["sealed_43_text_overlap_in_train_val"], 0)
            self.assertGreater(s["splits"]["test"], 0)
            rows = [json.loads(x) for n in ("train.jsonl", "val.jsonl", "sealed_states_test.jsonl") for x in open(Path(d) / n)]
            sealed = {build.norm(r["text"]) for r in map(json.loads, open(build.ROWS43))}
            for r in rows:
                self.assertEqual(build.validate_target(r["target"]), [])
                self.assertTrue(r["messages"][0]["content"].endswith("[request]\n" + r["request"].strip()))
                if r["split"] != "test":
                    self.assertNotIn(build.norm(r["request"]), sealed)
            kinds = {r["family"] for r in rows}
            self.assertTrue({"win-other-unique", "tab-other-ambiguous", "plain-empty"} <= kinds)


if __name__ == "__main__":
    unittest.main()

"""Every turn of every wide family: the right run is judged right, the wrong run is not.

    python3 evals/demo_variants/test_wide.py                 the dev families in git
    python3 evals/demo_variants/test_wide.py FAMILIES.py     another family file
"""
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import wide_gen  # noqa: E402

SOURCE = sys.argv.pop(1) if len(sys.argv) > 1 and sys.argv[1].endswith(".py") and __name__ == "__main__" else None


class Wide(unittest.TestCase):
    def test_scripted_runs(self):
        families = wide_gen.load(SOURCE)
        if SOURCE is None:
            self.assertEqual(len(families), 12)
        for name, fn in families:
            cases, scripts = wide_gen.build(name, "t", fn)
            with self.subTest(family=name):
                if SOURCE is None:
                    self.assertEqual(len(cases), 8)
                self.assertTrue(all(1 <= len(c["turns"]) <= 5 for c in cases))
            for case, world, t in scripts:
                with self.subTest(case=case, say=t["say"]):
                    good = wide_gen.verdict(world, t["expect"], t["ok"])
                    self.assertEqual(good["outcome"], "right", good)
                    if "goal" in t["expect"] and "reply" not in t["expect"]:  # doing nothing is never enough
                        self.assertNotEqual(wide_gen.verdict(world, t["expect"], [])["outcome"], "right")
                    self.assertNotEqual(wide_gen.verdict(world, t["expect"], t["bad"])["outcome"], "right")


if __name__ == "__main__":
    unittest.main()

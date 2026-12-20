import json
import sys

from nf_train import slot_eval, ui_tars_eval


def test_smart_resize_matches_official_values():
    assert ui_tars_eval.smart_resize(1080, 1920) == (1092, 1932)
    assert ui_tars_eval.smart_resize(40, 40) == (280, 280)  # below min_pixels: scaled up to 100 * 28 * 28
    h, w = ui_tars_eval.smart_resize(4000, 6000)
    assert h % 28 == 0 and w % 28 == 0 and h * w <= ui_tars_eval.MAX_PIXELS


def test_parse_click_formats_and_mapping():
    assert ui_tars_eval.parse_click("Action: click(point='<point>197 525</point>')") == (197.0, 525.0)
    assert ui_tars_eval.parse_click("Thought: x\nAction: click(start_box='(177,549)')") == (177.0, 549.0)
    assert ui_tars_eval.parse_click("Action: scroll(point='<point>1 2</point>', direction='down')") is None
    assert ui_tars_eval.map_to_norm((966.0, 546.0), (1092, 1932)) == (500.0, 500.0)


def test_slot_stub_and_buckets():
    slot_eval.install_data_stub()
    from slotread.data.aguvis import ACTIONS, SDIR  # noqa: F401  (the stub, not the repo)

    assert ACTIONS[0] == "click" and len(ACTIONS) == 11
    assert slot_eval.bucket(0.0005) == "tiny" and slot_eval.bucket(0.005) == "small" and slot_eval.bucket(0.03) == "medium" and slot_eval.bucket(0.2) == "large"


def test_compare_pairs_and_buckets(tmp_path):
    rows = [{"id": f"r{i}", "image": "x.png", "width": 100, "height": 100, "instruction": "i", "bbox_norm": [0.1, 0.1, 0.1 + (0.01 if i < 5 else 0.5), 0.1 + (0.01 if i < 5 else 0.5)], "platform": "web", "source": "s"} for i in range(10)]
    data = tmp_path / "d.jsonl"
    data.write_text("\n".join(json.dumps(r) for r in rows) + "\n")
    ref = {"per_row": [{"id": f"r{i}", "hit": i % 2 == 0} for i in range(10)], "sec_per_sample": 0.1}
    cand = {"per_row": [{"id": f"r{i}", "hit": True} for i in range(10)], "sec_per_sample": 0.2, "parse_fail_rate": 0.0}
    (tmp_path / "ref.json").write_text(json.dumps(ref))
    (tmp_path / "cand.json").write_text(json.dumps(cand))
    out = slot_eval.compare([str(data)], ("ref", str(tmp_path / "ref.json")), [("cand", str(tmp_path / "cand.json"))])
    assert "| cand | 10 | 100.0" in out and "+50.0 (10); 0/5" in out and "tiny (n)" in out

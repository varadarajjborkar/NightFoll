import json

from nf_train import forgetting as F


def test_probe_files_are_complete():
    names, arc, off = F._rows("names.jsonl"), F._rows("arc.jsonl"), F._rows("offtask.jsonl")
    assert len(names) >= 140 and {r["label"] for r in names} == {"website", "app", "both"}
    assert len({r["name"].lower() for r in names}) == len(names)
    assert len(arc) == 200 and all(r["answer"] in r["choices"] for r in arc)
    assert len(off) == 50 and sum(1 for r in off if r["expect"]) >= 40


def test_parsers_and_mcnemar():
    assert F.parse_name("Website.") == "website" and F.parse_name("both") == "both" and F.parse_name("It is an app") == "app" and F.parse_name("hmm") == "none"
    assert F.parse_letter("C. foo") == "C" and F.parse_letter("") == "none"
    assert F.mcnemar_exact([1, 1, 1, 0], [1, 1, 1, 0])[2] == 1.0
    n10, n01, p = F.mcnemar_exact([1] * 12, [0] * 12)
    assert (n10, n01) == (12, 0) and p < 0.001


def test_compare_flags_forgetting():
    ref = {"names": [{"id": str(i), "ok": 1} for i in range(100)]}
    arm = {"names": [{"id": str(i), "ok": int(i >= 5)} for i in range(100)]}
    d = F.compare(ref, arm, "x")["names"]
    assert d["forgetting"] and round(d["diff_points"]) == -5


def test_run_probe_cpu(tiny_dir, tokenizer, monkeypatch):
    from nf_train.generate import load_for_eval

    model, proc = load_for_eval(tiny_dir, None, "float32", "cpu")
    full = F._rows
    monkeypatch.setattr(F, "_rows", lambda n: full(n)[:4])
    res = F.run_probe(model, proc, bs=4)
    assert len(res["names"]) == 4 and len(res["arc"]) == 4 and len(res["offtask"]) == 4
    assert json.dumps(F.summarize_probe(res))


def test_bakeoff_run_and_compare_cpu(tiny_dir, tmp_path, monkeypatch):
    import torch

    from nf_train import bakeoff, nf_commands
    from nf_train.common import write_jsonl
    from nf_train.generate import load_for_eval

    rows = [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(6, 1))]
    for r in rows:
        r["split"] = "val"
    write_jsonl(tmp_path / "s.jsonl", rows)
    monkeypatch.setattr(bakeoff, "load_any", lambda base, adapter, dtype, quant: load_for_eval(tiny_dir, None, "float32", "cpu"))
    monkeypatch.setattr(torch.cuda, "is_available", lambda: False)
    out = tmp_path / "c.json"
    res = bakeoff.run("tiny", tiny_dir, "none", {"sealed": str(tmp_path / "s.jsonl")}, str(out), batch_size=2, limit=4, probe=False)
    assert res["sets"]["sealed"]["summary"]["n"] == 4
    txt = bakeoff.compare(res, res, [res])
    assert "tiny" in txt and "p=1.000" in txt

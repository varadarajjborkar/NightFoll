import importlib
import os
import sys
import time
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))


@pytest.fixture()
def R(tmp_path, monkeypatch):
    monkeypatch.setenv("NF_WORK", str(tmp_path / "work"))
    monkeypatch.setenv("NF_TEMP", str(tmp_path / "tmp"))
    monkeypatch.setenv("NF_REPO", str(HERE.parents[1]))
    monkeypatch.setenv("NF_INPUT", str(tmp_path / "input"))
    sys.modules.pop("runner", None)
    return importlib.import_module("runner")


def test_stage_marker_skip_and_failure(R):
    env = dict(os.environ)
    assert R.stage("ok1", "echo hi", env) == 0
    assert (Path(R.DONE) / "ok1").exists()
    R.stage("ok1", "exit 3", env)  # skipped: done marker
    with pytest.raises(R.Fail):
        R.stage("bad", "echo boom; exit 3", env)
    assert R.STATUS["stages"]["bad"]["rc"] == 3 and "boom" in R.STATUS["stages"]["bad"]["tail"]
    assert R.stage("opt", "exit 2", env, optional=True) == 2


def test_lanes_fail_fast_kills_siblings(R):
    jobs = importlib.import_module("jobs")
    env = dict(os.environ)
    t = time.time()
    with pytest.raises(R.Fail):
        jobs.lanes(R, {"a": [("slow", "sleep 60", env, 100)], "b": [("quick_fail", "sleep 1; exit 5", env, 100)]})
    assert time.time() - t < 20  # the sleeping sibling was killed, not waited for


def test_parallel_and_status(R):
    env = dict(os.environ)
    R.parallel([("p1", "sleep 1", env), ("p2", "echo x", env)])
    assert (Path(R.DONE) / "p1").exists() and (Path(R.DONE) / "p2").exists()
    assert (Path(R.WORK) / "status.json").exists()


def test_planner_config_for_arms(R, tmp_path):
    jobs = importlib.import_module("jobs")
    d = tmp_path / "d"
    d.mkdir()
    a = jobs.planner_cfg(None, R, "armA", 3000, None, str(d), str(d))
    b = jobs.planner_cfg(None, R, "armB", 3000, str(d / "t.jsonl"), str(d), str(d))
    assert abs(sum(a["data"]["weights"].values()) - 1) < 1e-9 and abs(sum(b["data"]["weights"].values()) - 1) < 1e-9
    assert a["data"]["total"] == b["data"]["total"] and a["train"] == b["train"] and a["lora"] == b["lora"]
    assert "teacher" in b["data"]["sources"] and "teacher" not in a["data"]["sources"]


def test_ground_job_builds_commands(R, tmp_path, monkeypatch):
    jobs = importlib.import_module("jobs")
    for name in ("osatlas_macos", "uground_8k"):
        d = tmp_path / "input" / "datasets" / "u" / f"nfdata-{name}" / name
        d.mkdir(parents=True)
        (d / f"{name}.jsonl").write_text("{}\n")
    calls = []
    monkeypatch.setattr(R, "pip_install", lambda env, extra="": None)
    monkeypatch.setattr(R, "stage", lambda name, cmd, env, **kw: calls.append((name, cmd, env.get("CUDA_VISIBLE_DEVICES"))) or 0)

    class E:
        train = "/repo/ml/train"
        env = {}
        ngpu = 2

    jobs.ground(R, E())
    names = [c[0] for c in calls]
    assert names == ["prep_ground", "ground_sft"]
    prep = calls[0][1]
    assert "osatlas_macos.jsonl:" in prep and "uground_8k.jsonl:" in prep and "screen2ax" not in prep
    sft = calls[1]
    assert "torchrun --standalone --nproc_per_node 2" in sft[1] and "train.resume=true" in sft[1] and sft[2] == "0,1"

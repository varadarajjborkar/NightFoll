"""CPU test of the whole loop with the tiny random model: build frozen set, seal, run, keep and revert."""

import json
import random

import pytest
import yaml
from PIL import Image, ImageDraw

import build_frozen_set
import frozen_eval
import run as ar
from nf_train.common import read_jsonl, write_jsonl
from nf_train.data_ground import frozen_holdout


def make_rows(tmp_path, n=240):
    rng = random.Random(0)
    rows = []
    (tmp_path / "img").mkdir()
    for i in range(n):
        w, h = 320, 200
        img = Image.new("RGB", (w, h), (235, 235, 235))
        x0, y0 = rng.randint(10, 100), rng.randint(10, 60)
        ImageDraw.Draw(img).rectangle([x0, y0, x0 + 80, y0 + 40], fill=(30, 90, 200))
        p = tmp_path / "img" / f"{i}.png"
        img.save(p)
        rows.append({"id": f"g{i}", "image": f"img/{i}.png", "width": w, "height": h, "instruction": f"button {i}", "bbox": [x0, y0, x0 + 80, y0 + 40],
                     "platform": "macos" if i % 2 else "windows", "app": f"app{i}", "source": "synthetic"})
    write_jsonl(tmp_path / "all.jsonl", rows)
    return rows


@pytest.fixture()
def world(tiny_dir, tmp_path):
    rows = make_rows(tmp_path)
    held = [r for r in rows if frozen_holdout(r["platform"], r["app"], r["id"])]
    train = [r for r in rows if not frozen_holdout(r["platform"], r["app"], r["id"])]
    assert len(held) >= 4
    write_jsonl(tmp_path / "train.jsonl", train)
    frozen = tmp_path / "frozen"
    import sys

    sys.argv = ["x", "--task", "ground", "--data", str(tmp_path / "all.jsonl"), "--root", str(tmp_path), "--n", "6", "--out", str(frozen)]
    build_frozen_set.main()
    base = {"task": "ground", "base_model": tiny_dir,
            "data": {"root": str(tmp_path), "train": [str(tmp_path / "train.jsonl")], "val_frac": 0.0, "max_samples": 40, "max_pixels": 100_000, "scale_jitter": 0.0},
            "lora": {"r": 4, "alpha": 8},
            "train": {"lr": 1e-3, "per_device_batch": 2, "grad_accum": 1, "dtype": "float32", "workers": 0, "logging_steps": 1, "attn": "eager"},
            "preflight": {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}}
    (tmp_path / "base.yaml").write_text(yaml.safe_dump(base))
    exp = tmp_path / "exp"
    exp.mkdir()
    common = ["--task", "ground", "--work", str(tmp_path / "work"), "--frozen-dir", str(frozen), "--base-config", str(tmp_path / "base.yaml"),
              "--exp-dir", str(exp), "--budget-s", "12", "--overhead-s", "300", "--eval-dtype", "float32", "--eval-timeout-s", "300"]
    return tmp_path, frozen, exp, common


def tsv(tmp_path):
    return ar.read_results(tmp_path / "work" / "results.tsv")


def test_frozen_set_is_whole_held_out_apps(world):
    tmp, frozen, _, _ = world
    rows = list(read_jsonl(frozen / "ground_val.jsonl"))
    assert rows and all(frozen_holdout(r["platform"], r["app"], r["id"]) for r in rows)
    assert all((frozen / "images" / r["image"]).exists() for r in rows)


def test_seal_detects_tampering(world, tmp_path):
    _, frozen, _, _ = world
    ar.main(["seal", "--frozen-dir", str(frozen)])
    ar.main(["verify", "--frozen-dir", str(frozen)])
    seal = frozen / ar.SEAL_NAME
    d = json.loads(seal.read_text())
    key = next(iter(d["code"]))
    d["code"][key] = "0" * 64
    seal.write_text(json.dumps(d))
    with pytest.raises(SystemExit) as e:
        ar.main(["verify", "--frozen-dir", str(frozen)])
    assert e.value.code == 2
    ar.main(["seal", "--frozen-dir", str(frozen)])
    (frozen / "ground_val.jsonl").write_text((frozen / "ground_val.jsonl").read_text() + "\n")
    (frozen / "extra.txt").write_text("x")
    with pytest.raises(SystemExit):
        ar.main(["verify", "--frozen-dir", str(frozen)])


def test_leak_check_blocks_metric(world, tmp_path):
    _, frozen, _, _ = world
    first = json.loads(next(iter(open(frozen / "ground_val.jsonl"))))
    ids = tmp_path / "ids.txt"
    ids.write_text(first["id"] + "\n")
    with pytest.raises(SystemExit) as e:
        frozen_eval.main(["--task", "ground", "--base", "none", "--adapter", "none", "--train-ids", str(ids), "--out", str(tmp_path / "m.json"), "--frozen-dir", str(frozen)])
    assert e.value.code == 4
    ids.write_text(f"app:{first['platform']}:{first['app']}\n")
    with pytest.raises(SystemExit):
        frozen_eval.main(["--task", "ground", "--base", "none", "--adapter", "none", "--train-ids", str(ids), "--out", str(tmp_path / "m.json"), "--frozen-dir", str(frozen)])


def test_loop_baseline_keep_revert(world):
    tmp, frozen, exp, common = world
    ar.main(["seal", "--frozen-dir", str(frozen)])
    # 1. baseline with empty overrides
    ar.main(["run", "-m", "baseline", *common])
    rows = tsv(tmp)
    assert [r["status"] for r in rows] == ["baseline"] and rows[0]["metric"] != ""
    assert (tmp / "work" / "best" / "ground" / "adapter" / "adapter_config.json").exists()
    assert int(rows[0]["steps"]) >= 1
    ids = (tmp / "work" / "runs" / rows[0]["run_id"] / "out" / "train_ids.txt").read_text().split()
    assert not any(frozen_holdout(r["platform"], r["app"], r["id"]) for r in read_jsonl(tmp / "all.jsonl") if r["id"] in ids)
    # 2. a worse-or-equal run with an impossible bar is discarded and the file is restored
    (exp / "experiment_ground.yaml").write_text("train: {lr: 5.0e-4}\n")
    ar.main(["run", "-m", "lr up", "--min-delta", "10", *common])
    assert tsv(tmp)[-1]["status"] == "discard"
    assert yaml.safe_load((exp / "experiment_ground.yaml").read_text()) == {}
    assert not list((tmp / "work" / "runs" / tsv(tmp)[-1]["run_id"] / "out").glob("adapter"))
    # 3. the same config again is refused, a forbidden key is refused
    (exp / "experiment_ground.yaml").write_text("train: {lr: 5.0e-4}\n")
    with pytest.raises(SystemExit):
        ar.main(["run", "-m", "dup", *common])
    (exp / "experiment_ground.yaml").write_text("train: {max_runtime_s: 1}\n")
    with pytest.raises(SystemExit):
        ar.main(["run", "-m", "forbidden", *common])
    (exp / "experiment_ground.yaml").write_text("data: {train: [/etc/passwd]}\n")
    with pytest.raises(SystemExit):
        ar.main(["run", "-m", "forbidden", *common])
    # 4. a keep (bar below the best) replaces the best config
    (exp / "experiment_ground.yaml").write_text("lora: {r: 8, alpha: 16}\n")
    ar.main(["run", "-m", "rank 8", "--min-delta", "-1", *common])
    assert tsv(tmp)[-1]["status"] == "keep"
    assert yaml.safe_load((tmp / "work" / "best" / "ground" / "experiment.yaml").read_text()) == {"lora": {"r": 8, "alpha": 16}}
    assert yaml.safe_load((exp / "experiment_ground.yaml").read_text()) == {"lora": {"r": 8, "alpha": 16}}
    ar.main(["status", "--task", "ground", "--work", str(tmp / "work")])


def test_time_budget_is_respected(world):
    tmp, frozen, exp, common = world
    ar.main(["seal", "--frozen-dir", str(frozen)])
    ar.main(["run", "-m", "baseline", *common])
    r = tsv(tmp)[0]
    assert 11 <= float(r["train_s"]) <= 60  # budget 12 s plus the final partial step and save

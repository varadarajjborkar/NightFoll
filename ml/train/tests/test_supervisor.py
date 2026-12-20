import json
import math
import os

import pytest
import torch
import yaml

from nf_train import nf_commands, probes as P
from nf_train.common import write_jsonl
from nf_train.supervisor import DivergenceMonitor, MetricController, SupervisorConfig, scale_lr


def cfg(**kw):
    return SupervisorConfig(enabled=True, **kw)


# ---------------------------------------------------------------- divergence monitor (pure logic)

def _warm(mon, n=8, loss=1.0, gn=0.5):
    for i in range(n):
        assert mon.update(loss + 0.01 * (i % 3), gn) is None


def test_monitor_needs_consecutive_spikes_and_ignores_noise():
    mon = DivergenceMonitor(cfg(spike_logs=2))
    _warm(mon)
    assert mon.update(2.5, 0.5) is None          # one high log is noise
    assert mon.update(1.0, 0.5) is None          # and it did not poison the EMA
    assert mon.update(2.5, 0.5) is None
    assert mon.update(2.6, 0.5) == "loss_spike"  # two in a row is a spike
    assert mon.ema < 1.1                         # spiking logs never entered the EMA


def test_monitor_non_finite_and_grad_rules():
    mon = DivergenceMonitor(cfg())
    _warm(mon)
    assert mon.update(1.0, float("nan")) == "nonfinite_grad"
    mon.reset_after_rollback()
    assert mon.update(float("inf"), 0.5) == "nonfinite_loss"
    mon = DivergenceMonitor(cfg(nonfinite_grad_logs=3))  # fp16: a couple of GradScaler skips are normal
    _warm(mon)
    assert mon.update(1.0, float("inf")) is None and mon.update(1.0, float("inf")) is None
    assert mon.update(1.0, float("inf")) == "nonfinite_grad"
    mon = DivergenceMonitor(cfg())
    _warm(mon)
    assert mon.update(1.0, 5000.0) == "grad_cap"
    mon = DivergenceMonitor(cfg())
    _warm(mon)
    assert mon.update(1.0, 12.0) is None         # a clipped grad spike once is harmless
    assert mon.update(1.0, 12.0) == "grad_spike"


def test_monitor_reward_drop_for_grpo():
    mon = DivergenceMonitor(cfg(signal_higher_better=True, spike_logs=1))
    _warm(mon, loss=0.8)
    assert mon.update(0.1, 0.5) == "reward_drop"


def test_monitor_cooldown_after_rollback():
    mon = DivergenceMonitor(cfg(spike_logs=1, cooldown_logs=2))
    _warm(mon)
    assert mon.update(3.0, 0.5) == "loss_spike"
    mon.reset_after_rollback()
    assert mon.update(3.0, 0.5) is None and mon.update(3.0, 0.5) is None  # cooldown
    assert mon.update(3.0, 0.5) == "loss_spike"


# ---------------------------------------------------------------- metric controller

def test_controller_improvement_then_plateau_reduces_then_stops():
    c = MetricController(cfg(patience=2, max_lr_reductions=2, min_delta=0.01))
    acts = [c.update(s, m, 1.0)["action"] for s, m in [(1, 0.5), (2, 0.6), (3, 0.605), (4, 0.6), (5, 0.6), (6, 0.6), (7, 0.6), (8, 0.6)]]
    assert acts == ["none", "none", "none", "reduce_lr", "none", "reduce_lr", "none", "stop_plateau"]
    assert c.best == 0.605 and c.best_step == 3


def test_controller_overfit_needs_metric_fall_and_train_loss_fall():
    c = MetricController(cfg(patience=3, min_delta=0.01, overfit_drop=0.02))
    out = [c.update(s, m, tl) for s, m, tl in [(1, 0.6, 1.0), (2, 0.8, 0.9), (3, 0.7, 0.8), (4, 0.65, 0.7), (5, 0.6, 0.6)]]
    assert out[-1]["action"] == "stop_overfit" and "train loss fell" in out[-1]["reason"]
    c = MetricController(cfg(patience=3, min_delta=0.01, overfit_drop=0.02))  # metric falls but train loss is flat: not overfitting, a plateau
    out = [c.update(s, m, 0.9) for s, m in [(1, 0.6), (2, 0.8), (3, 0.7), (4, 0.65), (5, 0.6)]]
    assert out[-1]["action"] in ("none", "reduce_lr")


def test_controller_assess_underfit_and_overfit():
    c = MetricController(cfg(patience=3))
    for s, m, tl, vl in [(1, 0.4, 1.0, 1.0), (2, 0.5, 0.9, 0.95), (3, 0.6, 0.85, 0.9)]:
        c.update(s, m, tl, vl)
    a = c.assess(first_train_loss=1.0)
    assert a["underfit"] and not a["overfit"] and any("still rising" in x for x in a["advice"])
    c = MetricController(cfg(patience=3))
    for s, m, tl in [(1, 0.5, 1.0), (2, 0.8, 0.9), (3, 0.7, 0.8), (4, 0.6, 0.7), (5, 0.6, 0.6)]:
        c.update(s, m, tl)
    assert c.assess(1.0)["overfit"]


def test_unknown_supervisor_key_is_an_error():
    with pytest.raises(ValueError, match="unknown supervisor settings"):
        SupervisorConfig.from_dict({"enabled": True, "lr_backof": 0.5})


# ---------------------------------------------------------------- lr scaling

def test_scale_lr_scales_whole_curve():
    from torch.optim.lr_scheduler import LambdaLR

    w = torch.nn.Parameter(torch.zeros(2))
    opt = torch.optim.AdamW([w], lr=1.0)
    sch = LambdaLR(opt, lambda s: 1.0 / (1 + s))
    for _ in range(3):
        opt.step()
        sch.step()
    before = opt.param_groups[0]["lr"]
    scale_lr(opt, sch, 0.5)
    assert opt.param_groups[0]["lr"] == pytest.approx(before * 0.5)
    opt.step()
    sch.step()
    assert opt.param_groups[0]["lr"] == pytest.approx(0.5 / 5)  # base 1.0 -> 0.5, lambda(4) = 1/5


# ---------------------------------------------------------------- probes

def test_planner_probes_file_and_flags():
    pr = P.load_planner_probes()
    assert 38 <= len(pr) <= 50
    assert {"clear", "ambiguous", "dangerous", "unknown_words", "indian_english", "pointer", "compound", "no_tool"} <= {p["tag"] for p in pr}
    ids = [p["id"] for p in pr]
    assert len(ids) == len(set(ids))
    ask = next(p for p in pr if p["id"] == "pp-amb-turn-down")
    act = next(p for p in pr if p["id"] == "pp-clear-open")
    call = "<tool_call>\n<function=app_open>\n<parameter=app>\nSafari\n</parameter>\n</function>\n</tool_call>"
    assert P.planner_flags(call, ask)["acts_when_should_ask"]
    assert not P.planner_flags(call, act)["acts_when_should_ask"] and not P.planner_flags(call, act)["wrong_tool"]
    assert P.planner_flags("Which one?", act)["asks_when_should_act"]
    assert P.planner_flags(call + "\n" + call, act)["repeated_call"]
    bad = "<tool_call>\n<function=audio_change_volume>\n<parameter=delta>\nloud\n</parameter>\n</function>\n</tool_call>"
    assert P.planner_flags(bad, ask)["invalid_call"]
    assert P.planner_flags("<tool_call>\n<function=teleport>\n</function>\n</tool_call>", ask)["unknown_tool"]
    assert P.planner_flags("<tool_call> {oops", act)["invalid_call"]
    assert P.planner_flags("", act)["empty_output"]


def test_planner_probe_prompt_renders_with_all_tools(tokenizer):
    import random

    from nf_train.data_plan import render_sft

    p = P.load_planner_probes()[0]
    prompt, _ = render_sft(tokenizer, P.planner_probe_row(p), random.Random(0), 1.0)
    assert p["utterance"] in prompt and "# Tools" in prompt and "audio_change_volume" in prompt and prompt.endswith("<think>\n\n</think>\n\n")


def test_ground_probe_file_is_reproducible_and_renders(tmp_path):
    rows = P.load_ground_probes()
    assert len(rows) == 30
    assert [r["id"] for r in P.build_ground_specs()] == [r["id"] for r in rows]
    assert json.loads(json.dumps(P.build_ground_specs()[3])) == {k: v for k, v in rows[3].items()}
    tags = " ".join(r["tag"] for r in rows)
    for t in ("size:tiny", "size:small", "theme:dark", "scale:retina", "pos:tl", "pos:br", "pos:left", "pos:bottom"):
        assert t in tags
    out = P.ensure_ground_images(rows[:3], str(tmp_path))
    from PIL import Image

    for r in out:
        im = Image.open(r["image"])
        assert im.size == (r["width"], r["height"])
        x0, y0, x1, y1 = (int(v) for v in r["bbox"])
        assert 0 <= x0 < x1 <= r["width"] and 0 <= y0 < y1 <= r["height"]


def test_ground_probe_summary_flags_collapse_and_out_of_screen():
    recs = [{"id": f"p{i}", "tag": "size:tiny,pos:tl", "point": (10.0, 10.0), "flags": {"parse_fail": False, "out_of_screen": False, "hit": False}} for i in range(6)]
    recs[0]["point"] = (1500.0, 3.0)
    recs[0]["flags"]["out_of_screen"] = True
    s = P.summarize_ground_probes(recs)
    assert s["collapse"] == pytest.approx(5 / 6) and s["out_of_screen"] == pytest.approx(1 / 6) and s["by_tag"]["size:tiny"] == 0.0


# ---------------------------------------------------------------- curves

def test_curves_render_png_and_markdown(tmp_path):
    from nf_train.curves import render

    with open(tmp_path / "curves.jsonl", "w") as f:
        for s in range(1, 60):
            f.write(json.dumps({"step": s, "loss": 1.0 / s ** 0.5, "grad_norm": 0.5 + (s == 30) * 20, "lr": 1e-4, "lr_scale": 1.0 if s < 30 else 0.5}) + "\n")
        f.write(json.dumps({"step": 20, "metric": 0.5, "val_loss": 0.3}) + "\n" + json.dumps({"step": 40, "metric": 0.6, "val_loss": 0.25}) + "\n")
    with open(tmp_path / "supervisor_log.jsonl", "w") as f:
        f.write(json.dumps({"step": 30, "event": "rollback", "reason": "loss_spike"}) + "\n")
        f.write(json.dumps({"step": 40, "event": "eval", "metric": 0.6, "train_loss_ema": 0.2, "source_loss": {"a": 0.3}, "probes": {"probe_acc": 0.5, "n": 3}, "best": True}) + "\n")
        f.write(json.dumps({"step": 59, "event": "report", "best_step": 40, "best_metric": 0.6, "selected_step": 40, "rollbacks": 1, "lr_reductions": 0, "overfit": False, "underfit": True, "advice": ["x"]}) + "\n")
    out = render(str(tmp_path))
    from PIL import Image

    assert Image.open(out["png"]).size == (1500, 1000)
    md = open(out["md"]).read()
    assert "| 40 | 0.6000 |" in md and "rollback" in md and "advice: x" in md and md.endswith("\n") and not md.endswith("\n\n")


# ---------------------------------------------------------------- end to end on the tiny CPU model

def _ground_cfg(tiny_dir, ground_jsonl, tmp_path, sup, steps=12, **train):
    return {"task": "ground", "base_model": tiny_dir, "output_dir": str(tmp_path / "out"),
            "data": {"train": [ground_jsonl], "max_pixels": 100_000, "val_frac": 0.3, "max_val": 6, "scale_jitter": 0.0},
            "lora": {"r": 4, "alpha": 8},
            "train": {"lr": 1e-3, "max_steps": steps, "grad_accum": 1, "per_device_batch": 2, "eval_steps": 1000, "save_steps": 1000, "dtype": "float32",
                      "workers": 0, "logging_steps": 1, "attn": "eager", "gradient_checkpointing": False, **train},
            "supervisor": {"enabled": True, "probe_images_dir": str(tmp_path / "pimg"), "max_probes": 4, **sup},
            "preflight": {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}}


def _run(cfg, tmp_path):
    from nf_train import sft

    p = tmp_path / "cfg.yaml"
    p.write_text(yaml.safe_dump(cfg))
    return sft.main(["--config", str(p)])


def _events(tmp_path):
    return [json.loads(l) for l in open(tmp_path / "out" / "supervisor_log.jsonl")]


def test_forced_nan_triggers_rollback_and_lr_backoff(tiny_dir, ground_jsonl, tmp_path):
    cfg_ = _ground_cfg(tiny_dir, ground_jsonl, tmp_path, {"drill_nan_at_step": 4, "snapshot_every": 2, "lr_backoff": 0.5})
    m = _run(cfg_, tmp_path)
    ev = _events(tmp_path)
    roll = [e for e in ev if e["event"] == "rollback"]
    assert len(roll) == 1 and roll[0]["reason"] in ("nonfinite_grad", "nonfinite_loss") and roll[0]["lr_scale"] == 0.5
    assert roll[0]["restored_step"] <= 4 and roll[0]["skipped_steps"][1] >= 5
    win = [json.loads(l) for l in open(tmp_path / "out" / "skipped_windows.jsonl")]
    assert len(win) == 1 and win[0]["n_ids"] >= 1 and all(i.startswith("g") for i in win[0]["ids"])
    assert m["supervisor"]["rollbacks"] == 1 and m["stop_reason"] == "complete" and m["steps"] == 12
    from safetensors.torch import load_file

    sd = load_file(str(tmp_path / "out" / "adapter" / "adapter_model.safetensors"))
    assert all(torch.isfinite(v).all() for v in sd.values())
    # the LR after the backoff really is halved in the curve log
    curves = [json.loads(l) for l in open(tmp_path / "out" / "curves.jsonl") if '"loss"' in l]
    assert curves[-1]["lr_scale"] == 0.5 and curves[0]["lr_scale"] == 1.0
    assert (tmp_path / "out" / "curves.png").exists() and (tmp_path / "out" / "curves.md").exists()


def test_rollback_limit_stops_the_run_with_good_weights(tiny_dir, ground_jsonl, tmp_path):
    cfg_ = _ground_cfg(tiny_dir, ground_jsonl, tmp_path, {"drill_nan_at_step": 4, "snapshot_every": 2, "max_rollbacks": 0})
    m = _run(cfg_, tmp_path)
    assert m["stop_reason"] == "supervisor_max_rollbacks" and m["steps"] < 12
    from safetensors.torch import load_file

    sd = load_file(str(tmp_path / "out" / "adapter" / "adapter_model.safetensors"))
    assert all(torch.isfinite(v).all() for v in sd.values())
    assert any(e["event"] == "stop" and "rollback limit" in e["reason"] for e in _events(tmp_path))


def test_plateau_cuts_lr_twice_then_stops_and_writes_probes(tiny_dir, ground_jsonl, tmp_path):
    # a random tiny model never hits a box, so the task metric is flat at 0: the textbook plateau
    cfg_ = _ground_cfg(tiny_dir, ground_jsonl, tmp_path, {"eval_every": 2, "patience": 1, "max_lr_reductions": 2, "dev_n": 4, "eval_batch_size": 2}, steps=20)
    m = _run(cfg_, tmp_path)
    ev = _events(tmp_path)
    assert [e["step"] for e in ev if e["event"] == "reduce_lr"] == [4, 6]
    stop = [e for e in ev if e["event"] == "stop"]
    assert len(stop) == 1 and stop[0]["kind"] == "stop_plateau" and stop[0]["step"] == 8
    assert m["stop_reason"] == "stop_plateau" and m["steps"] == 8
    assert m["supervisor"]["lr_reductions"] == 2
    out = tmp_path / "out"
    for s in (2, 4, 6, 8):
        recs = [json.loads(l) for l in open(out / "probes" / f"step-{s}.jsonl")]
        assert len(recs) == 4 and {"id", "tag", "output", "flags", "point"} <= set(recs[0])
    evs = [e for e in ev if e["event"] == "eval"]
    assert evs and "source_loss" in evs[0] and "synthetic" in evs[0]["source_loss"] and evs[0]["probes"]["n"] == 4
    assert (out / "best_metric" / "adapter" / "adapter_config.json").exists() and (out / "supervisor_report.json").exists()


def test_overfit_stops_and_final_adapter_is_the_best_one(tiny_dir, ground_jsonl, tmp_path, monkeypatch):
    from safetensors.torch import load_file

    from nf_train import supervisor as S

    scripted = iter([0.5, 0.7, 0.6, 0.55, 0.5, 0.45, 0.4, 0.4])

    class Fake:
        def run(self, model, step, out_dir):
            return {"step": step, "metric": next(scripted), "val_loss": None, "probes": {"n": 0}}

    monkeypatch.setattr(S.Supervisor, "make_evaluator", lambda self, *a, **k: Fake())
    cfg_ = _ground_cfg(tiny_dir, ground_jsonl, tmp_path, {"eval_every": 2, "patience": 3, "overfit_drop": -0.5}, steps=20)
    m = _run(cfg_, tmp_path)
    ev = _events(tmp_path)
    stop = [e for e in ev if e["event"] == "stop"]
    assert len(stop) == 1 and stop[0]["kind"] == "stop_overfit" and stop[0]["step"] == 10 and stop[0]["best_step"] == 4
    assert m["stop_reason"] == "stop_overfit" and m["supervisor"]["selected_step"] == 4
    a = load_file(str(tmp_path / "out" / "adapter" / "adapter_model.safetensors"))
    b = load_file(str(tmp_path / "out" / "best_metric" / "adapter" / "adapter_model.safetensors"))
    assert a.keys() == b.keys() and all(torch.equal(a[k], b[k]) for k in a)


def test_supervisor_state_survives_a_resume(tmp_path):
    from nf_train import supervisor as S

    sup = S.Supervisor(cfg(), str(tmp_path), "ground")
    sup.n_rollbacks, sup.lr_scale = 2, 0.25
    sup.ctrl.update(10, 0.5, 1.0)
    sup._save_state()
    (tmp_path / "checkpoint-10").mkdir()
    (tmp_path / "checkpoint-10" / "supervisor_state.json").write_text(json.dumps({"lr_scale": 0.5}))
    w = torch.nn.Parameter(torch.zeros(1))
    opt = torch.optim.AdamW([w], lr=1.0)

    class A:
        output_dir = str(tmp_path)

    class St:
        global_step = 10

    sup2 = S.Supervisor(cfg(), str(tmp_path), "ground")
    sup2._resume(A, St, opt, None)
    assert sup2.n_rollbacks == 2 and sup2.lr_scale == 0.25 and sup2.ctrl.best == 0.5
    assert opt.param_groups[0]["lr"] == pytest.approx(0.5)  # checkpoint was at scale 0.5, the later backoff to 0.25 is re-applied


def test_planner_supervised_run_cpu(tiny_dir, tmp_path):
    from nf_train import sft

    rows = [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(60, 3))]
    write_jsonl(tmp_path / "nf.jsonl", rows)
    c = {"task": "plan", "base_model": tiny_dir, "output_dir": str(tmp_path / "out"),
         "data": {"sources": {"nf": str(tmp_path / "nf.jsonl")}, "weights": {"nf": 1}, "total": 24, "max_val": 6, "full_tools_prob": 0.0},
         "lora": {"r": 4, "alpha": 8},
         "train": {"lr": 1e-3, "max_steps": 4, "grad_accum": 1, "per_device_batch": 2, "eval_steps": 100, "save_steps": 100, "dtype": "float32", "workers": 0,
                   "logging_steps": 1, "attn": "eager"},
         "supervisor": {"enabled": True, "eval_every": 2, "dev_n": 4, "eval_batch_size": 2, "max_new_tokens": 6, "full_tools_prob": 0.0, "max_probes": 3, "patience": 5},
         "preflight": {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}}
    p = tmp_path / "cfg.yaml"
    p.write_text(yaml.safe_dump(c))
    m = sft.main(["--config", str(p)])
    ev = [json.loads(l) for l in open(tmp_path / "out" / "supervisor_log.jsonl")]
    e = [x for x in ev if x["event"] == "eval"][0]
    assert {"exact", "wrong_action", "clarify_ok"} <= set(e) and e["probes"]["n"] == 3 and "nightfoll-templates" in e["source_loss"]
    recs = [json.loads(l) for l in open(tmp_path / "out" / "probes" / "step-2.jsonl")]
    assert len(recs) == 3 and "acts_when_should_ask" in recs[0]["flags"]
    assert m["steps"] == 4 and m["supervisor"]["evals"] == 2


def test_supervisor_off_by_default_changes_nothing(tiny_dir, ground_jsonl, tmp_path):
    cfg_ = _ground_cfg(tiny_dir, ground_jsonl, tmp_path, {}, steps=2)
    del cfg_["supervisor"]
    m = _run(cfg_, tmp_path)
    assert "supervisor" not in m and not (tmp_path / "out" / "supervisor_log.jsonl").exists()


# ---------------------------------------------------------------- grounder standing evals

def test_combine_metric_weights_extra_sets():
    from nf_train.supervisor import combine_metric

    assert combine_metric(0.8, 1.0, {}, {}) == pytest.approx(0.8)
    assert combine_metric(0.8, 1.0, {"ssv2": 0.9, "sspro": 0.4}, {}) == pytest.approx((0.8 + 0.9 + 0.4) / 3)
    assert combine_metric(0.8, 2.0, {"ssv2": 0.9}, {"ssv2": 1.0}) == pytest.approx((1.6 + 0.9) / 3)
    # a ScreenSpot regression lowers the metric even when the dev slice rises
    assert combine_metric(0.85, 1.0, {"ssv2": 0.80}, {}) < combine_metric(0.80, 1.0, {"ssv2": 0.93}, {})


def test_supervisor_config_accepts_extra_sets_and_rejects_typos():
    c = SupervisorConfig.from_dict({"enabled": True, "extra_sets": [{"name": "ssv2", "data": "x.jsonl", "n": 300}], "dev_weight": 2.0})
    assert c.extra_sets[0]["name"] == "ssv2" and c.extra_in_metric and c.dev_weight == 2.0
    with pytest.raises(ValueError):
        SupervisorConfig.from_dict({"extra_set": []})

import json
import random

import pytest
import torch
import yaml

from nf_train import nf_commands
from nf_train.common import write_jsonl
from nf_train.data_ground import GroundSFTDataset, load_rows
from nf_train.data_plan import grpo_rows, load_planner_rows, render_sft, system_block_with_tools
from nf_train.modeling import load_processor
from nf_train.sft import GroundCollator, PlanCollator, PlanDataset
from nf_train.toolcalls import openai_tools


def _plan_rows(n=40, seed=0):
    return [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(n, seed))]


def test_ground_collator_masks_prompt_and_keeps_answer(tiny_dir, ground_jsonl):
    proc = load_processor(tiny_dir, 500_000)
    rows = load_rows([ground_jsonl])
    ds = GroundSFTDataset(rows, 500_000, scale_jitter=0.0)
    batch = GroundCollator(proc)([ds[0], ds[1], ds[2]])
    assert batch["pixel_values"].ndim == 2 and batch["image_grid_thw"].shape[0] == 3
    for i in range(3):
        lab = batch["labels"][i]
        kept = lab[lab != -100]
        text = proc.tokenizer.decode(kept)
        assert text == ds.rows[i] and False or text.endswith("<|im_end|>")
        ans = json.loads(text.replace("<|im_end|>", ""))
        cx, cy = ds.rows[i].center1000
        assert (ans["x"], ans["y"]) == (cx, cy)
        assert (lab == -100).sum() > 100  # image and prompt tokens are masked


def test_plan_collator_and_render(tiny_dir, tokenizer):
    rows = _plan_rows(30)
    ds = PlanDataset(rows, tokenizer, full_prob=0.3, seed=0)
    assert len(ds) == 30
    batch = PlanCollator(tokenizer)([ds[i] for i in range(4)])
    for i in range(4):
        lab = batch["labels"][i]
        txt = tokenizer.decode(lab[lab != -100])
        assert txt.endswith("<|im_end|>")
        assert "<think>" not in txt
    p, c = render_sft(tokenizer, rows[0], random.Random(0), 1.0)
    assert p.endswith("<think>\n\n</think>\n\n") and "# Tools" in p and "app_open" in p


def test_grpo_prompt_system_block_equals_sft_tokens(tokenizer):
    rows = [r for r in _plan_rows(20) if r["target"]["kind"] == "calls"][:3]
    for r in rows:
        sft_prompt, _ = render_sft(tokenizer, r, random.Random("1:" + r["id"]), 0.0)
        g = grpo_rows(tokenizer, [r], seed=0, full_prob=0.0)  # different rng stream: compare structure instead
        msgs = g[0]["prompt"]
        baked = tokenizer.apply_chat_template(msgs, tokenize=False, add_generation_prompt=True, enable_thinking=False)
        assert baked.startswith("<|im_start|>system\n# Tools") and baked.endswith("<think>\n\n</think>\n\n")
    # exact equality when the same tool list is used
    tools = openai_tools()
    blk = system_block_with_tools(tokenizer, "SYS", tools)
    a = tokenizer.apply_chat_template([{"role": "system", "content": "SYS"}, {"role": "user", "content": "hi"}], tools=tools, tokenize=False, add_generation_prompt=True, enable_thinking=False)
    b = tokenizer.apply_chat_template([{"role": "system", "content": blk}, {"role": "user", "content": "hi"}], tokenize=False, add_generation_prompt=True, enable_thinking=False)
    assert a == b


def _run_sft(cfg, tmp_path):
    from nf_train import sft

    p = tmp_path / "cfg.yaml"
    p.write_text(yaml.safe_dump(cfg))
    return sft.main(["--config", str(p)])


def test_ground_sft_end_to_end_cpu(tiny_dir, ground_jsonl, tmp_path):
    cfg = {"task": "ground", "base_model": tiny_dir, "output_dir": str(tmp_path / "out"),
           "data": {"train": [ground_jsonl], "max_pixels": 200_000, "val_frac": 0.25, "max_val": 4, "scale_jitter": 0.0},
           "lora": {"r": 4, "alpha": 8},
           "train": {"lr": 1e-3, "max_steps": 3, "grad_accum": 2, "per_device_batch": 2, "eval_steps": 3, "save_steps": 3, "dtype": "float32",
                     "workers": 0, "logging_steps": 1, "attn": "eager", "max_runtime_s": 600},
           "preflight": {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}}
    m = _run_sft(cfg, tmp_path)
    assert m["stop_reason"] == "complete"
    assert (tmp_path / "out" / "adapter" / "adapter_config.json").exists()
    assert m["eval_loss"] is None or m["eval_loss"] > 0


def test_plan_sft_end_to_end_cpu(tiny_dir, tmp_path):
    rows = _plan_rows(60)
    write_jsonl(tmp_path / "nf.jsonl", rows)
    cfg = {"task": "plan", "base_model": tiny_dir, "output_dir": str(tmp_path / "out"),
           "data": {"sources": {"nf": str(tmp_path / "nf.jsonl")}, "weights": {"nf": 1}, "total": 24, "max_val": 4, "full_tools_prob": 0.0},
           "lora": {"r": 4, "alpha": 8},
           "train": {"lr": 1e-3, "max_steps": 2, "grad_accum": 1, "per_device_batch": 2, "eval_steps": 2, "save_steps": 2, "dtype": "float32",
                     "workers": 0, "logging_steps": 1, "attn": "eager", "load_best": False},
           "preflight": {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}}
    m = _run_sft(cfg, tmp_path)
    assert m["train_examples"] == 24
    assert (tmp_path / "out" / "adapter").exists()


def test_lora_adapters_are_fp32_on_fp16_base(tiny_dir):
    """T4 path: base weights fp16, trainable LoRA weights fp32 so the Trainer GradScaler can unscale them."""
    from nf_train.modeling import add_lora, load_model

    m = add_lora(load_model(tiny_dir, dtype="float16", attn="eager", gradient_checkpointing=False), r=4, alpha=8)
    lora = [p for n, p in m.named_parameters() if "lora_" in n]
    assert lora and all(p.dtype == torch.float32 and p.requires_grad for p in lora)
    base = [p for n, p in m.named_parameters() if "lora_" not in n and p.is_floating_point()]
    assert all(p.dtype == torch.float16 for p in base)


def test_sft_resume_continues_from_checkpoint(tiny_dir, ground_jsonl, tmp_path):
    cfg = {"task": "ground", "base_model": tiny_dir, "output_dir": str(tmp_path / "out"),
           "data": {"train": [ground_jsonl], "max_pixels": 200_000, "val_frac": 0.25, "max_val": 4, "scale_jitter": 0.0},
           "lora": {"r": 4, "alpha": 8},
           "train": {"lr": 1e-3, "max_steps": 2, "grad_accum": 1, "per_device_batch": 2, "eval_steps": 100, "save_steps": 1, "dtype": "float32",
                     "workers": 0, "logging_steps": 1, "attn": "eager", "resume": True, "load_best": False},
           "preflight": {"require_cuda": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}}
    m1 = _run_sft(cfg, tmp_path)
    assert m1["steps"] == 2
    cfg["train"]["max_steps"] = 4
    m2 = _run_sft(cfg, tmp_path)  # second launch resumes at step 2 and trains to 4
    assert m2["steps"] == 4


def _full_loss(model, batch):
    """Reference: HF full-sequence loss on the same labels (every position goes through lm_head)."""
    out = model(**{k: v for k, v in batch.items() if k != "labels"})
    logits = out.logits[:, :-1].float()
    return torch.nn.functional.cross_entropy(logits.reshape(-1, logits.size(-1)), batch["labels"][:, 1:].reshape(-1), ignore_index=-100)


def test_suffix_loss_matches_full_loss_plan(tiny_dir, tokenizer):
    from transformers import AutoModelForImageTextToText

    from nf_train.suffixloss import answer_window, suffix_ce_loss

    model = AutoModelForImageTextToText.from_pretrained(tiny_dir, dtype=torch.float32, attn_implementation="eager").eval()
    ds = PlanDataset(_plan_rows(30), tokenizer, full_prob=0.0, seed=0)
    batch = PlanCollator(tokenizer)([ds[i] for i in range(4)])  # left padded, rows of different length
    assert batch["attention_mask"][:, 0].min() == 0 or batch["attention_mask"].all()
    k = answer_window(batch["labels"])
    n_ans = (batch["labels"] != -100).sum(1)
    assert k == int(n_ans.max())
    with torch.no_grad():
        ref = _full_loss(model, batch)
        out = model(**{kk: v for kk, v in batch.items() if kk != "labels"}, logits_to_keep=k + 1)
        assert out.logits.shape[1] == k + 1  # lm_head only saw the answer window
        got = suffix_ce_loss(out, batch["labels"])
        summed = suffix_ce_loss(out, batch["labels"], num_items_in_batch=torch.tensor(int(n_ans.sum())))
    assert torch.allclose(ref, got, atol=1e-4), (ref, got)
    assert torch.allclose(got, summed, atol=1e-5)


def test_suffix_loss_matches_full_loss_ground(tiny_dir, ground_jsonl):
    from transformers import AutoModelForImageTextToText

    from nf_train.suffixloss import answer_window, suffix_ce_loss

    model = AutoModelForImageTextToText.from_pretrained(tiny_dir, dtype=torch.float32, attn_implementation="eager").eval()
    proc = load_processor(tiny_dir, 300_000)
    ds = GroundSFTDataset(load_rows([ground_jsonl]), 300_000, scale_jitter=0.0)
    batch = GroundCollator(proc)([ds[0], ds[1]])
    k = answer_window(batch["labels"])
    with torch.no_grad():
        ref = _full_loss(model, batch)
        out = model(**{kk: v for kk, v in batch.items() if kk != "labels"}, logits_to_keep=k + 1)
        got = suffix_ce_loss(out, batch["labels"])
    assert torch.allclose(ref, got, atol=1e-4), (ref, got)


def test_suffix_loss_never_builds_full_logits(tiny_dir, tokenizer):
    """The trainer must request a short logits window, not the whole sequence."""
    from nf_train.suffixloss import SuffixLossMixin, suffix_ce_loss
    from transformers import Trainer

    seen = {}

    class Probe(SuffixLossMixin, Trainer):
        pass

    ds = PlanDataset(_plan_rows(10), tokenizer, full_prob=1.0, seed=0)
    batch = PlanCollator(tokenizer)([ds[0], ds[1]])

    class Fake:
        accepts_loss_kwargs = False

        def __call__(self, **kw):
            seen.update(kw)
            n = kw["logits_to_keep"]
            return {"logits": torch.zeros(kw["input_ids"].size(0), n, 8)}

    # call the mixin's compute_loss through a minimal trainer instance (no training)
    tr = Probe.__new__(Probe)
    tr.args = type("A", (), {"average_tokens_across_devices": False})()
    tr.compute_loss_func = suffix_ce_loss
    tr.label_smoother = None
    tr.model_accepts_loss_kwargs = False
    tr.accelerator = type("Acc", (), {"distributed_type": None, "parallelism_config": None})()
    tr.model = Fake()
    batch["labels"] = batch["labels"].clamp(max=7)
    try:
        Probe.compute_loss(tr, tr.model, dict(batch))
    except Exception:
        pass  # downstream Trainer internals are not under test, only the request made to the model
    assert seen["logits_to_keep"] < batch["input_ids"].size(1) // 4


def test_left_padding_does_not_change_row_loss(tiny_dir, tokenizer):
    """A row's loss alone (no padding) equals its loss inside a left padded batch (linear attention honours the mask)."""
    from transformers import AutoModelForImageTextToText

    from nf_train.suffixloss import answer_window, suffix_ce_loss

    model = AutoModelForImageTextToText.from_pretrained(tiny_dir, dtype=torch.float32, attn_implementation="eager").eval()
    ds = PlanDataset(_plan_rows(30), tokenizer, full_prob=0.0, seed=0)
    col = PlanCollator(tokenizer)
    rows = [ds[i] for i in range(4)]
    batch = col(rows)
    assert not batch["attention_mask"].all()
    for i in range(4):
        solo = col([rows[i]])
        with torch.no_grad():
            lo = model(**{k: v for k, v in solo.items() if k != "labels"}, logits_to_keep=answer_window(solo["labels"]) + 1)
            ref = suffix_ce_loss(lo, solo["labels"])
            bo = model(**{k: v[i : i + 1] for k, v in batch.items() if k != "labels"}, logits_to_keep=answer_window(batch["labels"][i : i + 1]) + 1)
            got = suffix_ce_loss(bo, batch["labels"][i : i + 1])
        assert torch.allclose(ref, got, atol=1e-3), (i, ref, got)


def test_plan_dataset_trims_tools_with_distractors(tokenizer):
    rows = _plan_rows(20)
    full = PlanDataset(rows, tokenizer, full_prob=1.0, seed=0)
    small = PlanDataset(rows, tokenizer, full_prob=0.0, seed=0, distractors=(2, 4))
    n_full = sum(len(tokenizer(full[i]["prompt"])["input_ids"]) for i in range(len(full)))
    n_small = sum(len(tokenizer(small[i]["prompt"])["input_ids"]) for i in range(len(small)))
    assert n_small < 0.5 * n_full
    for i in range(len(small)):  # the gold tool is always present
        name = rows[i]["target"].get("calls", [{}])[0].get("name") if rows[i]["target"]["kind"] == "calls" else None
        if name:
            assert f'"name": "{name}"' in small[i]["prompt"]


@pytest.mark.skipif(not torch.cuda.is_available(), reason="needs a CUDA GPU (fp16 plus GradScaler path of the T4)")
def test_plan_sft_fp16_gpu_suffix_loss(tiny_dir, tmp_path):
    rows = _plan_rows(60)
    write_jsonl(tmp_path / "nf.jsonl", rows)
    cfg = {"task": "plan", "base_model": tiny_dir, "output_dir": str(tmp_path / "out"),
           "data": {"sources": {"nf": str(tmp_path / "nf.jsonl")}, "weights": {"nf": 1}, "total": 24, "max_val": 0, "full_tools_prob": 1.0},
           "lora": {"r": 4, "alpha": 8},
           "train": {"lr": 1e-3, "max_steps": 3, "grad_accum": 2, "per_device_batch": 2, "dtype": "float16", "workers": 0, "logging_steps": 1, "attn": "sdpa",
                     "load_best": False},
           "preflight": {"require_cuda": True, "vram_check": False, "min_free_disk_gb": 1, "min_free_ram_gb": 1, "params_b": 0.02}}
    m = _run_sft(cfg, tmp_path)
    assert m["steps"] == 3 and not m["nan_loss"] and m["peak_vram_gb"] > 0


def test_prep_ground_merges_relative_paths(ground_jsonl, tmp_path):
    import os
    import sys

    sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "scripts"))
    import prep_ground

    rows = [json.loads(l) for l in open(ground_jsonl)]
    d = tmp_path / "job"
    d.mkdir()
    for r in rows:  # data-kernel layout: image paths relative to the folder of the jsonl
        os.rename(r["image"], d / os.path.basename(r["image"]))
        r["image"] = os.path.basename(r["image"])
    rows.append(dict(rows[0], id="gone", image="missing.png"))
    (d / "a.jsonl").write_text("\n".join(json.dumps(r) for r in rows) + "\n")
    out = tmp_path / "merged.jsonl"
    st = prep_ground.main(["--out", str(out), "--src", f"{d / 'a.jsonl'}:10"])
    assert st["total"] == 10 and st["a.jsonl"]["missing_image"] == 1
    merged = load_rows([str(out)])
    assert len(merged) == 10 and all(os.path.isabs(r.image) and os.path.exists(r.image) for r in merged)


def test_labels_end_with_im_end_and_generate_stops(tiny_dir):
    """Every labelled suffix ends with <|im_end|> (planner and ground), and generate() is given <|im_end|> as a stop id."""
    import random

    from transformers import AutoTokenizer

    from nf_train import nf_commands
    from nf_train.data_plan import render_sft
    from nf_train.generate import stop_ids
    from nf_train.sft import PlanCollator

    tok = AutoTokenizer.from_pretrained(tiny_dir)
    end = tok.convert_tokens_to_ids("<|im_end|>")
    rows = [nf_commands.to_row(e, i) for i, e in enumerate(nf_commands.generate(6, 3))]
    batch = []
    for r in rows:
        p, c = render_sft(tok, r, random.Random(r["id"]), 0.0)
        batch.append({"prompt": p, "completion": c})
    enc = PlanCollator(tok)(batch)
    for i in range(len(batch)):
        lab = enc["labels"][i]
        assert lab[lab != -100][-1].item() == end
        assert enc["input_ids"][i, -1].item() == end  # left padding: the row ends with the label
    assert stop_ids(tok)[0] == end


def test_ground_collator_skips_over_length_instead_of_raising(tiny_dir, ground_jsonl, tmp_path, capsys):
    proc = load_processor(tiny_dir, 500_000)
    ds = GroundSFTDataset(load_rows([ground_jsonl]), 500_000, scale_jitter=0.0)
    probe = GroundCollator(proc, 10**9)
    by_len = {}
    for i in range(len(ds)):
        it = ds[i]
        by_len.setdefault(probe._encode([it])[0]["input_ids"].size(1), it)
    assert len(by_len) >= 3, "synthetic rows should have at least three distinct lengths"
    lens = sorted(by_len)[:3]
    items = [by_len[n] for n in lens]
    limit = lens[1]  # fits the two shorter rows, not the longest
    log = tmp_path / "skipped.tsv"
    col = GroundCollator(proc, limit, str(log))
    batch = col(items)
    n_keep = sum(1 for n in lens if n <= limit)
    assert batch["input_ids"].size(0) == n_keep and batch["input_ids"].size(1) <= limit
    assert col.n_skipped == len(items) - n_keep
    assert len(log.read_text().splitlines()) == col.n_skipped
    assert "skip_over_length" in capsys.readouterr().out
    for i in range(n_keep):  # answers stay intact and are the clean suffix
        lab = batch["labels"][i]
        assert proc.tokenizer.decode(lab[lab != -100]).endswith("<|im_end|>")


def test_ground_collator_shrinks_when_whole_batch_is_over_length(tiny_dir, ground_jsonl):
    proc = load_processor(tiny_dir, 500_000)
    ds = GroundSFTDataset(load_rows([ground_jsonl]), 500_000, scale_jitter=0.0)
    item = ds[0]
    n = GroundCollator(proc, 10**9)._encode([item])[0]["input_ids"].size(1)
    col = GroundCollator(proc, max(n - 20, 60))  # fits only after the image shrinks
    batch = col([item])
    assert batch["input_ids"].size(0) == 1 and batch["input_ids"].size(1) <= max(n - 20, 60)
    lab = batch["labels"][0]
    assert proc.tokenizer.decode(lab[lab != -100]).endswith("<|im_end|>")


def test_build_ground_dev_has_unseen_screenshots_only(ground_jsonl, tmp_path):
    import importlib.util
    import os

    spec = importlib.util.spec_from_file_location("build_ground_dev", os.path.join(os.path.dirname(__file__), "..", "scripts", "build_ground_dev.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    from nf_train.common import read_jsonl

    allrows = list(read_jsonl(ground_jsonl))
    src = tmp_path / "osatlas_macos.jsonl"
    write_jsonl(src, allrows)
    train = tmp_path / "train.jsonl"
    write_jsonl(train, allrows[:12])
    st = mod.main(["--train", str(train), "--dev", str(tmp_path / "dev.jsonl"), "--fresh", str(tmp_path / "fresh.jsonl"), "--src", str(src),
                   "--n-val", "5", "--n-heldout", "4", "--n-fresh", "20", "--val-frac", "0.3"])
    dev = list(read_jsonl(tmp_path / "dev.jsonl"))
    fresh = list(read_jsonl(tmp_path / "fresh.jsonl"))
    train_imgs = {r["image"] for r in allrows[:12]}
    held = [r for r in dev if r["dev_part"] == "heldout"]
    assert held and all(r["image"] not in train_imgs for r in held)
    assert all(r["image"] not in train_imgs for r in fresh)
    assert not ({r["image"] for r in held} & {r["image"] for r in fresh})
    assert st["dev_total"] == len(dev)


def _load_script(name):
    import importlib.util
    import os

    spec = importlib.util.spec_from_file_location(name, os.path.join(os.path.dirname(__file__), "..", "scripts", f"{name}.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def test_ground_followup_points_losses_and_paired_ci(tmp_path):
    gf = _load_script("ground_followup")
    for n in (100, 300, 400, 650, 900, 1200, 1400):
        d = tmp_path / f"step-{n}"
        d.mkdir()
        (d / "DONE").write_text("")
        hist = [{"step": s, "loss": 1.0 - s / 2000} for s in range(5, n + 1, 5)] + [{"step": s, "eval_loss": 0.5 - s / 4000} for s in range(200, n + 1, 200)]
        (d / "trainer_state.json").write_text(json.dumps({"log_history": hist}))
    (tmp_path / "final").mkdir()
    (tmp_path / "final" / "DONE").write_text("")
    pts = gf.pick_points(str(tmp_path))
    assert [t for t, _ in pts] == ["step-300", "step-650", "step-900", "step-1200", "final"]
    step, tr, va, vs = gf.loss_at(str(tmp_path), "step-650", 1433, {})
    assert step == 650 and abs(tr - (1 - 0.3125 + 0.0125 * 0)) < 0.02 and vs == 600
    step, tr, va, vs = gf.loss_at(str(tmp_path), "final", 1433, {"eval_loss": 0.2})
    assert step == 1433 and va == 0.2 and tr is not None
    ci = gf.boot_diff([False] * 50 + [True] * 50, [True] * 100)
    assert ci[0] > 0.2 and ci[1] <= 0.6

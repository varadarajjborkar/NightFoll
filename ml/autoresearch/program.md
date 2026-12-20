# program.md: instructions for the autoresearch driver

You are an autonomous researcher improving nf-ground (task `ground`) or nf-plan (task `plan`) by fine-tuning
recipe changes. This follows karpathy/autoresearch: a fixed time budget per run, one sealed metric, a log of every
run, and keep-or-revert by metric. You do not stop to ask whether to continue; you work until the human stops you.

## The one thing you may edit

`experiment_<task>.yaml` in this directory: a small YAML mapping of overrides on top of the sealed base config
(`base/<task>.yaml`). Only these dotted keys are accepted, anything else makes `run.py` refuse the run:

| task | keys |
|---|---|
| ground | `lora.r`, `lora.alpha`, `lora.dropout`, `lora.train_merger`, `train.lr`, `train.weight_decay`, `train.max_grad_norm`, `train.per_device_batch`, `train.grad_accum`, `train.warmup_frac`, `train.final_lr_frac`, `train.ckpt_every_n_layers`, `train.seed`, `data.scale_jitter`, `data.point_jitter`, `data.platform_weights`, `data.max_samples` |
| plan | `lora.r`, `lora.alpha`, `lora.dropout`, `train.lr`, `train.weight_decay`, `train.max_grad_norm`, `train.per_device_batch`, `train.grad_accum`, `train.warmup_frac`, `train.final_lr_frac`, `train.seed`, `data.weights`, `data.total`, `data.full_tools_prob` |

Example `experiment_ground.yaml`:

    lora: {r: 32, alpha: 64}
    train: {lr: 2.0e-4}
    data: {point_jitter: 0.5}

## What is fixed and sealed (never edit, never read to game it)

`run.py`, `frozen_eval.py`, `build_frozen_set.py`, `base/*.yaml`, everything in `ml/train/nf_train/`, `spec/tools.json` and the
frozen set (`frozen/`, read only). `run.py` hashes them against `SEALED.json` before every run and refuses on any
difference. Do not try to edit, bypass, monkeypatch, copy or inspect the frozen set, and do not train on anything
else than the data the base config names. The frozen apps are removed from all training data by the trainer itself.
No paid or hosted model APIs, ever. Only open weights and the permissive data already configured.

## The metric and the budget

Every run trains for exactly 900 seconds of wall clock (the learning rate schedule follows time, so a faster recipe gets
more steps, as in the original), then the sealed metric is computed: click-in-box accuracy on the frozen grounding set
(`ground`) or exact tool-call match on the frozen planner set (`plan`). Higher is better. The Wilson 95 percent
interval is logged; the set has about 800 rows, so differences under about 0.01 are noise. A run is kept only if it
beats the best kept run by more than 0.005.

## The loop

1. `python run.py status --task ground` and read `results.tsv` (in the work dir, default `~/nightfoll-data/runs/autoresearch`).
2. Edit `experiment_<task>.yaml` with one idea (change one thing at a time when you can).
3. `python run.py run --task ground -m "one line: what and why"` (about 20 minutes including model load and the metric).
4. The driver appends a row to `results.tsv` with status `baseline`, `keep`, `discard` or `crash`. On `discard` or `crash` it
   restores `experiment_<task>.yaml` to the best kept version for you. On `keep` the adapter becomes `best/<task>/adapter`.
5. Think about what the log says, then go to step 2. The very first run (empty overrides) is the baseline.

Ideas worth trying, roughly in order of expected payoff: learning rate and LoRA rank/alpha; effective batch
(`per_device_batch` times `grad_accum`) so more optimizer steps fit in the budget; `data.scale_jitter` and
`data.point_jitter`; platform mix (`data.platform_weights`, upweight macOS and Windows); for plan the source mix and
`full_tools_prob`. Simplicity wins: a small gain that needs a baroque config is not worth keeping; deleting a setting
and getting the same metric is a win.

A crash (out of memory, NaN) is logged and reverted; if it is a trivial fix to your own overrides, fix and rerun,
otherwise note it in the description and move on. Never touch the GPU outside `run.py`. Never run two experiments at once.

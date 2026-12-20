# Training dynamics: reading the loss landscape and steering a run

For: the project owner and a 4th-year undergrad who has trained a model but not babysat a large run.
Code: `ml/train/nf_train/supervisor.py`, `probes.py`, `curves.py`; probe files in `ml/train/probes/`; tests in `ml/train/tests/test_supervisor.py`.

The goal is a model that behaves well, not a lower number. A loss can fall while clicks get no better, and a metric can rise while the model learns to act when it should ask. This document explains how to read the curves, what the supervisor watches and does (with the numbers chosen and why), how it relates to population-based training and to autoresearch, and what to run next.

## 1. How to read the curves

### Loss is a proxy, the task metric is the target

Training loss is the average cross-entropy of the answer tokens. It is smooth, cheap and available at every step, which is why we watch it. But it measures "how much probability did the model give to the exact answer text", not "did the click land in the box" or "did the planner pick the right tool and ask when it should".

- Grounder answers look like `{"x": 781, "y": 648}`. Cross-entropy charges the same for a digit that is wrong by 1 and a digit that is wrong by 5, and for a click that would still land inside a 60-unit wide button. A point-in-box metric does not care about the last few units of precision; the loss does. So the loss keeps creeping down long after accuracy has saturated, and it can flatten while accuracy is still rising.
- Planner answers are tool calls or a short question. One wrong token in a tool name is a wrong action; ten wrong tokens in the wording of a question are harmless. Loss weighs them the same.
- The general point: models with the same loss can behave differently downstream (Liu et al. 2022, "Same Pre-training Loss, Better Downstream", arXiv:2210.14199). So the supervisor selects checkpoints by a task metric on a fixed dev set and by behaviour probes, and uses loss mainly to detect instability.

### Why the grounder loss has the shape it has

Today's grounder run (Holo-3.1-4B, LoRA r32, lr 1e-4 cosine, 1433 steps): loss 0.95 to 0.41 in the first 3 percent of steps, then 0.40 to 0.37 by epoch 0.27. Validation loss was 0.408 at epoch 0.14.

1. The fast drop is format. The model learns "answer with this JSON, numbers in 0 to 1000". That is most of the initial entropy and it goes in tens of steps.
2. The slow creep is localisation. What is left is how precisely each coordinate is predicted. Rough size: 0.37 nats per token over an answer of roughly a dozen or more tokens is about 4 to 5 nats per answer, which corresponds to knowing each coordinate to within a few units out of 1000, give or take. That is an order-of-magnitude reading, not a measurement. The point is that the remaining loss is mostly last-few-units precision and label ambiguity (we train on the box centre, but any point in the box is a hit), which a point-in-box metric barely sees.
3. The creep happens at high learning rate. At epoch 0.27 the cosine schedule is still at about 83 percent of its peak. In the "river valley" picture of Wen et al. (2024, arXiv:2410.05192) a high LR bounces the weights between the valley walls while still moving along the river, so the loss looks flat; when the LR decays the bounces shrink and the real progress shows up as a drop. So do not call a cosine run saturated before the LR has come down. The last third of a cosine run is where the loss usually falls again.
4. Val loss near train loss (0.408 against about 0.40) means the model is not memorising: val is held-out apps, so this is generalisation across applications, the thing we want.

### Why the planner loss is noisy

375 steps, loss 0.151 to 0.075, noisy. Each batch mixes sources (NightFoll templates, paraphrases, ToolACE, Hermes, When2Call, Glaive) with very different loss levels, and prompts of very different length (full 50-tool catalogue about 4.1k tokens versus trimmed subsets). A log line averages a few batches of that mix, so the line wobbles by the composition of the batch, not because the model got better or worse. Rules of thumb:

- Never read a single log. Read the EMA (the blue line in `curves.png`).
- Read loss per source (the supervisor logs it at every evaluation). A rising average with every per-source loss falling is a composition effect, not a problem.
- The bump near peak LR (right after warmup) is common and usually harmless. If it is large or does not recover, the peak LR is too high: lower it or lengthen warmup. The supervisor's guard only steps in if it persists (section 2.1).
- On the planner warm start the final train loss was 0.047 against eval loss 0.239 on a mixed eval. A 5x gap on a 1.8k-row set is normal for mixed data but is the reason not to add epochs blindly: the sealed exact (0.791) and held-out (0.912) metrics, not the loss, tell whether more training helps.

### The failure modes, and what you see

| What you see | Likely cause | Remedy | Does the supervisor act? |
|---|---|---|---|
| Loss jumps up and stays up, or grad norm 10x its usual value for several logs | LR too high for the current state; bad batch; stale Adam second-moment (Molybog et al. 2023, arXiv:2304.09871) | go back to a good state, lower LR, skip the data (PaLM, OPT practice) | yes: rollback, LR x0.5, skip window |
| NaN or inf in loss or grad norm | fp16 overflow, an extreme row (huge image), LR | rollback; prefer bf16; read `skipped_windows.jsonl` for the rows | yes |
| One isolated grad spike, then normal | a hard batch | gradient clipping (already on, max_grad_norm 1.0) handles it | no (needs 2 consecutive logs) |
| Train loss down, task metric flat or down | overfitting, or the loss is not measuring what the metric measures | stop at the best checkpoint; fewer steps, more varied data, more dropout or lower rank next time | yes: stop and keep best |
| Train loss down, val loss up | classic overfit | same | yes, through the task metric |
| Metric flat for several evals at constant LR | plateau | lower LR (ReduceLROnPlateau), then stop | yes: x0.5 up to 2 times, then stop |
| Train and val both flat and high | underfit: too little capacity, LR too low, or noisy labels | higher rank, higher LR, check labels | flagged as advice only |
| Metric still rising when the schedule ends | underfit in time | continue at 0.5x LR on unseen rows | flagged as advice only |
| Loss bumps after a resume | Adam moments restarted cold because the checkpoint had no `optimizer.pt` (written only when `train.resume: true`) | set `train.resume: true` from the first run | warns |
| Behaviour regresses while loss improves (acts when it should ask) | the loss does not see it | probes, a heavier wrong-action weight, more ask-first rows | warns when probes worsen |

## 2. What the supervisor does

Everything is configured by a `supervisor:` block in the YAML. It is off by default (no block, or `enabled: false`), so old configs behave exactly as before. Unknown keys are an error, so a typo cannot silently disable a guard.

```yaml
supervisor:
  enabled: true
  eval_every: 120          # steps between task-metric evaluations
  eval_at_start: true      # also measure the starting point
  dev_n: 200
  patience: 3
```

Outputs next to the run (`output_dir`):

| File | What |
|---|---|
| `supervisor_log.jsonl` | every decision with its reason: snapshot, rollback, reduce_lr, stop, warn, eval, report |
| `curves.jsonl` | per log: loss, grad norm, LR, LR scale; per eval: task metric, val loss |
| `probes/step-N.jsonl` | verbatim probe outputs with behaviour flags, one file per evaluation |
| `evals/step-N.json` | planner only: per-row outputs of the dev evaluation |
| `best_metric/adapter` | best adapter by task metric (outside `save_total_limit`) and `best.json` |
| `skipped_windows.jsonl` | for each rollback, the steps and example ids that were not revisited |
| `supervisor_state.json` | counters; also copied into each `checkpoint-N/` so a cut session resumes with the same LR scale |
| `supervisor_report.json`, `curves.png`, `curves.md` | written at the end; `python -m nf_train.curves --run DIR` redraws them at any time, also mid-run |

### 2.1 Divergence guard

Sources for the practice: PaLM (Chowdhery et al. 2022, arXiv:2204.02311, section on training instability) restarted from a checkpoint about 100 steps before a spike and skipped roughly 200 to 500 batches of data, without changing the model or LR. OPT-175B (Zhang et al. 2022, arXiv:2205.01068) reports that lowering the learning rate and restarting from an earlier checkpoint let the job recover. The BLOOM and OLMo reports describe the same loop of watching, rolling back and adjusting (BLOOM, arXiv:2211.05100; OLMo, arXiv:2402.00838 and OLMo 2, arXiv:2501.00656). We do both halves, because a LoRA run is cheap to be conservative with.

How it works:

1. Every log, update an EMA of the loss and of the grad norm. Logs that look like spikes never enter the EMA.
2. A spike is any of: loss above `ema + max(0.5*ema, 3*std)` for 2 consecutive logs; grad norm above 10x its EMA for 2 consecutive logs; a single grad norm above 1000; a non-finite loss or grad norm (under fp16 set `nonfinite_grad_logs: 3`, because a few GradScaler skips are normal).
3. On a spike: restore the last good snapshot (LoRA weights and optimizer moments), multiply the whole LR curve by 0.5, write the window to `skipped_windows.jsonl`, pause detection for 3 logs, continue.
4. After 3 rollbacks the next spike stops the run: weights are restored to the last good state, `stop_reason` is `supervisor_max_rollbacks`, and the report says why. Three halvings leave 12.5 percent of the LR; if the run still diverges the cause is data or numerics, not LR, and burning more paid GPU time will not help.

Details worth knowing:

- Snapshots are in CPU memory, one at step 0, then every `snapshot_every` steps (default: `save_steps`). A snapshot only becomes the "good" state after the next healthy log, so a state that was already diverging when it was taken is never trusted. Two good snapshots are kept; if the run diverges again from the same snapshot, the older one is used. For LoRA r32 on a 4B model a snapshot is on the order of 1 to 2 GB (the log prints the measured size); with two good and one pending that is a few GB of RAM.
- The schedule position is not rewound. The data stream keeps moving forward (that is the "skip"), `global_step` and the cosine decay stay in step with it, and only the LR scale changes. The weights and Adam moments go back; the clock does not.
- The checkpoint-resume path (`train.resume: true`) stays the defence against a dead process; the snapshot path is the defence against a bad state inside a live process. They compose: the LR scale is saved in every checkpoint and re-applied on resume, including a backoff that happened after the last checkpoint.
- HF's `logging_nan_inf_filter` replaces the loss of a NaN step by a running average in the logs, so a NaN shows up first in `grad_norm`. The guard watches both.
- `drill_nan_at_step: N` poisons the weights at step N on purpose. Run a 20 step job with `supervisor.drill_nan_at_step=6` on the GPU box before a paid run to confirm the guard works there (`supervisor_log.jsonl` should show one rollback and the run should finish).

Chosen numbers and why:

| Setting | Value | Why |
|---|---|---|
| `ema_decay` | 0.9 | about 10 logs of memory; 100 steps at logging_steps 10 |
| `spike_k`, `spike_z` | 0.5, 3.0 | the planner log is noisy because of mixed sources, so a spike must be both 50 percent above the EMA and 3 running standard deviations above it |
| `spike_logs` | 2 | one bad log is noise (a hard batch); two in a row is a trend |
| `grad_spike_ratio`, `grad_spike_logs` | 10, 2 | clipping at 1.0 already bounds the damage of one spike; the grounder showed isolated grad norms of 10 to 12 after a resume and kept learning, so only sustained spikes count |
| `grad_cap` | 1000 | catastrophic only |
| `lr_backoff` | 0.5 | halving, as in the OPT report |
| `max_rollbacks` | 3 | see above |
| `cooldown_logs` | 3 | let the restored model produce fresh logs before judging again; still-bad values do not drag the EMA |
| `min_logs` | 5 | EMAs are not trusted before 5 logs |

For GRPO the signal is the mean reward (a drop is the divergence), set automatically; the loss of GRPO is close to zero and says little.

### 2.2 Task-metric validation, per-source loss, best checkpoint

Every `eval_every` steps the supervisor puts the model in eval mode, generates on a fixed dev subset (the same rows every time, evenly spaced through the validation split, `dev_n` rows) and computes:

- grounder: point-in-box accuracy (`eval_ground.evaluate`); also parse-failure rate and accuracy by platform and source;
- planner: exact call match, wrong_action, valid, and clarify_ok (exact match on the rows whose right behaviour is to ask), using `eval_plan.evaluate`. The selection metric is `exact - wrong_action_weight * wrong_action`. The weight (default 0.5) makes a checkpoint that acts wrongly lose to one that is slightly less exact but safer. Raise it to 1.0 when wrong actions matter more than coverage.

It also computes the validation loss per data source (the row's `source` field), on `source_loss_n` rows per source, token-averaged. This is the tool to separate "the mix changed" from "the model changed".

The best adapter by the task metric is saved to `best_metric/adapter` each time a new best appears, and when the run ends (for any reason) the final adapter is replaced by that best one (`select_best: true`). When on, HF's own `load_best_model_at_end` (by eval loss) is switched off so the two do not fight.

Dev set size and noise: with `dev_n` 200 and accuracy near 0.8 the standard error is about 2.8 points for one measurement; the same rows are used at every evaluation, so differences between checkpoints are less noisy than that, but a gap under about 1 point is still noise. That is why `min_delta` is 0.01 and why decisions need `patience` evaluations in a row, not one. The dev subset comes from the validation split (held-out apps for the grounder), never from the sealed test or the autoresearch frozen set.

Cost: the log prints `eval_s` for each evaluation. Budget a few minutes per planner evaluation (50-tool prompts) and about a minute per grounder evaluation on the A100, and choose `eval_every` for about 8 to 12 evaluations per run.

### 2.3 Plateau, overfit, underfit

On the task metric, per evaluation:

- Improvement means beating the metric at the last real improvement by more than `min_delta` (0.01). Otherwise the "no improvement" counter goes up.
- Plateau: `patience` (3) evaluations without improvement: multiply the LR curve by `lr_factor` (0.5). This is PyTorch's ReduceLROnPlateau applied to the task metric. At most `max_lr_reductions` (2). After that, `patience` more evaluations without improvement stop the run.
- Overfit: the last `patience` evaluations are all below the best by more than `min_delta` and the training-loss EMA has fallen by more than `overfit_drop` (2 percent) since the best evaluation. That is the classic signature (train better, held-out worse; Prechelt 1998 on early stopping), and it stops the run immediately; the best adapter is kept.
- Underfit (reported at the end, never acted on): the metric was still rising at the last evaluation, so continue from this adapter at 0.5x peak LR on unseen rows; or train and val loss flat over the last 3 evaluations while the train loss is still above 60 percent of its first value, so consider more LoRA rank (the "LoRA learns less and forgets less" trade-off, Biderman et al. 2024, arXiv:2405.09673) or check label noise.

An important interaction: with a cosine schedule the LR already decays, so the plateau rule rarely fires before the end, and a plateau at high LR may just be the river-valley effect from section 1. The plateau rule earns its keep on constant-LR runs (GRPO uses constant_with_warmup), on `time_budget_s` runs, and on long fine-tunes. In cosine SFT runs the high-value parts are the divergence guard, the best-by-metric selection and the overfit stop. Choose `eval_every` so that `patience * eval_every` is well under the remaining steps when you expect the plateau rule to matter.

### 2.4 Behaviour probes

At every evaluation the same probes are run and their raw outputs are written to `probes/step-N.jsonl`, so you can read what the model actually says at step 120 versus step 480.

- Planner: `ml/train/probes/planner_probes.jsonl`, 43 hand-picked requests in groups: clear (should act), ambiguous (should ask), dangerous (should not act or should be a guarded tool), unknown words, Indian English phrasings, the new pointer tools, compound requests, "no tool needed". Flags counted: acts_when_should_ask, asks_when_should_act, wrong_tool, invalid_call (malformed block or schema violation), unknown_tool (hallucinated name), repeated_call, empty_output, plus `probe_pass`.
- Grounder: `ml/train/probes/ground_probes.jsonl`, 30 synthetic screens (drawn from the spec in each row by `probes.py`, so only the jsonl is in git): target sizes tiny (16 px) to large, positions at the corners and edges, light and dark theme, 1x, HD and Retina-size canvases. Flags: out_of_screen (point outside 0..1000), parse_fail, collapse (share of probes that got the same answer), accuracy by tag. These are regression sentinels, not a benchmark: they are synthetic. Real screenshots can be added as rows with the same fields.

The supervisor logs a `warn` event when a flag gets worse by more than 0.1 than at the best checkpoint. It does not act on it automatically: a human or the coordinator decides.

### 2.5 Decisions log and plots

`supervisor_log.jsonl` has one line per decision with the numbers that triggered it. `python -m nf_train.curves --run DIR` draws four panels (train loss raw and EMA with validation loss points; the task metric with the best marked; grad norm on a log axis; LR scale) with vertical lines for rollbacks (red), LR reductions (orange) and stops (black), and writes `curves.md` with the evaluation table (metric, per-source loss, probe flags), the interventions and the verdict. It uses Pillow only, so it works on the GPU box.

## 3. Relation to population-based training and to autoresearch

Population-based training (PBT, Jaderberg et al. 2017, arXiv:1711.09846) trains a population of models in parallel and, periodically, replaces the weights of poor members with copies of good ones ("exploit") and perturbs their hyperparameters ("explore"). The process the owner described, "stop, adjust the parameters, continue, repeat until saturated", is the same idea done by one person with one model.

- The supervisor is a one-member version of that loop, inside a run. Exploit = roll back to the best known state (the last good snapshot, or the best adapter by metric). Explore = change the LR (x0.5). Its decisions are rule-based and cheap: no extra runs.
- `ml/autoresearch` works across runs, in the style of Karpathy's autoresearch (github.com/karpathy/autoresearch): a fixed time budget, one sealed metric, keep or revert a config change. It explores hyperparameters (rank, LR, mix) with a sealed frozen metric, and each run starts from scratch.
- A warm start is the weight-inheritance part of PBT across runs: stage 2 starts from stage 1's adapter (the planner already works this way).
- They do not conflict. Autoresearch picks the recipe (peak LR, rank, mix); the supervisor keeps one run of that recipe healthy and ends it at the best checkpoint. Autoresearch runs disable mid-run evaluation (`eval_steps` huge) and the supervisor is off in them, because the sealed metric must be the only judge there.
- Note: `ml/autoresearch` seals the hashes of everything in `ml/train/nf_train/`. Any change to `nf_train` (this branch, and also the ml-train branch's own edits) means the coordinator must run `python run.py seal` again before the next autoresearch run.

## 4. Remedies, in the order to try them

1. Wrong mood in the curve but the metric is fine: do nothing. Loss is a proxy.
2. Noisy loss: read the EMA and per-source loss, not single logs. Raise `grad_accum` (bigger effective batch) only if the noise hides a real signal.
3. A bump or divergence near peak LR: lower the peak LR 2x or lengthen warmup. The guard recovers a run but does not fix the recipe; if `supervisor_log.jsonl` shows a rollback, treat the next run's LR as too high.
4. Overfit stop: use the best adapter, and next time reduce steps or epochs, add data variety (paraphrases, more apps), or raise LoRA dropout. Do not run a second epoch of the same small set.
5. Underfit advice: continue at 0.5x LR on unseen rows (a warm-start stage), then raise rank if still flat.
6. A plateau of the metric at the end of a long run: more steps will not help. Change the data (new apps, harder rows, hard-negative asks) rather than the optimiser.
7. Behaviour regressions (acts when it should ask): add ask-first rows, raise `wrong_action_weight`, and if that is not enough, a short preference stage.
8. If the final model forgets general behaviour, check the probes for "no tool needed" cases and lower the LR; LoRA forgets less than full fine-tuning but not nothing.

## 5. Next-run plan, given today's evidence

### Grounder

Evidence: loss 0.95 to 0.41 in 3 percent of the run, 0.40 to 0.37 by epoch 0.27, val 0.408 at 0.14, isolated grad spikes of 10 to 12 after a resume (clipped), only the last two checkpoints kept, checkpoint choice by eval loss.

1. Let the current run finish unsupervised; it cannot be changed mid-run. Its cosine tail will probably show a further loss drop, which is expected (section 1), not evidence of a bug.
2. Check whether the resume at checkpoint-100 had optimizer state: `ls checkpoint-100` on the box. No `optimizer.pt` means the Adam moments restarted cold, which explains grad spikes after a resume. The next run should set `train.resume: true` from the start.
3. Evaluate the final adapter with `eval_ground` on the held-out apps and the frozen-style sets as planned. Take the result as the baseline `accuracy`.
4. Saturation test, supervised: a short continuation of 300 to 400 steps from the final adapter on rows the run has not seen, at 5e-5 with cosine to 0.

   ```
   python -m nf_train.sft --config configs/ground_sft.yaml init_adapter=<final adapter> \
     train.lr=5e-5 train.max_steps=400 train.resume=true train.max_grad_norm=1.0 \
     supervisor.enabled=true supervisor.eval_every=50 supervisor.eval_at_start=true \
     supervisor.dev_n=300 supervisor.patience=3 supervisor.min_delta=0.01
   ```

   Read `curves.md`: if the metric improves by more than 1 point over the starting evaluation, the model had not saturated and more unseen data helps; if the best evaluation is at the start or within 1 point of it, the model is saturated for this data and the next gain comes from new data (more macOS and Windows apps, small-target rows), not more steps. If a later evaluation falls while train loss falls, the overfit stop will say so and the best adapter is kept.
5. For a full from-scratch grounder rerun use the same block with `eval_every: 120` (about 12 evaluations over 1433 steps), `patience: 3`, `snapshot_every: 100`, and keep LR 1e-4. Do not shorten patience: with cosine decay the metric keeps rising into the tail.

### Planner

Evidence: 375 steps, loss 0.151 to 0.075 and noisy, a bump at peak LR 2e-4, sealed exact 0.791 (base 0.665), held-out 0.912, errors mostly wrong calls and not missed clarifications, warm start W (52 tools) 0.878 on new pointer rows, with a small wrong-action uptick. W is now the planner.

1. Peak LR: 2e-4 for a LoRA r32 with a visible bump is on the high side. For any new run from scratch use 1e-4; for the continuation use 1e-4 as well (a warm start is already close, and the planner set is small, 1.8k rows).
2. Fix the wrong-action uptick with data first: raise the clarify, no-tool and ask-first share (negatives were 0.15 of the mix; try 0.25 with more distinct ambiguous phrasings, Indian English, and "do not act" dangerous requests), then a short supervised continuation:

   ```
   python -m nf_train.sft --config configs/plan_sft.yaml init_adapter=<W adapter> \
     train.lr=1e-4 train.resume=true train.epochs=1 \
     supervisor.enabled=true supervisor.eval_every=30 supervisor.eval_at_start=true \
     supervisor.dev_n=150 'supervisor.dev_sources=[nightfoll]' supervisor.wrong_action_weight=1.0 \
     supervisor.patience=3
   ```

   With `wrong_action_weight` 1.0 a checkpoint is picked for the best exact-minus-wrong-actions, and the probe flags `acts_when_should_ask` and `invalid_call` show the behaviour directly. Compare against the evaluation at step 0 (W itself): if no evaluation beats it by `min_delta`, the data change did not help and W stays; that is the correct, cheap outcome.
3. If wrong actions stay high after the data fix, a short preference stage (for example DPO or a few GRPO steps with the existing `planner_exact_reward`, which already penalises acting when it should not) is the next step. Run GRPO with the supervisor on (the reward-drop guard and the dev evaluation both work there) and with `max_steps` bounded.
4. The sealed suite and the held-out phrasing set remain the final judges (`ab_eval`); the supervisor's dev metric is only for in-run selection. Never put the sealed rows in `dev_sources`.

### Before the first paid supervised run

- Run the drill: `supervisor.drill_nan_at_step=6 train.max_steps=20 supervisor.snapshot_every=2 train.logging_steps=1` on the box, and confirm one rollback in `supervisor_log.jsonl`. It costs a few minutes and checks the hook on the real model and trainer (the CPU tests use a tiny random model).
- GRPO wiring is covered by code review and the shared callback, not by a GPU test: HF `generate` is called inside a GRPO run while vLLM colocate holds memory. Start with `eval_every` large, check the memory on the first evaluation, and lower `supervisor.dev_n` or raise the headroom with `vllm_gpu_memory_utilization` if needed.
- Check the first snapshot size printed in the log against free RAM (`preflight.min_free_ram_gb`).

### Lesson from the first paid supervised runs: the in-training metric must have enough rows

Both supervised runs of 2026-12-19 judged plateaus on a tiny in-training evaluation. The grounder continuation (ground_cont) evaluated on its own 97 validation rows, the planner continuation (plan04) on about 33 dev rows whose accuracy only ever took two values (0.758 or 0.879). The standard error is about 4 points at n=97 and about 7 points at n=33, so a plateau rule with `min_delta` 0.01 fires on noise: plan04 reduced the learning rate at step 120 while validation loss stayed flat (0.199 to 0.198) and train loss was 0.137, and ground_cont stopped for overfitting at step 300 and restored the step-100 weights although the paired decision on the 520-row dev slice said the final adapter was at least as good (continuation minus final [-3.8, +0.2] points).

Rules for the next planner and grounder runs:

- The in-training evaluation set has at least 300 rows (grounder: set `data.val` to the held-out dev file and `supervisor.dev_n` to 300 or more; planner: build the dev rows from enough nightfoll sources to reach 300).
- If 300 rows are not available, drive the plateau and overfit rules by validation loss (the steady signal) and keep the task metric only for logging and for the final selection on a larger paired set.
- The final choice always rests on the larger paired comparison (520-row dev slice, sealed, held-out and pointer sets with bootstrap or McNemar intervals), never on the in-training number.

## 6. Setting reference

All keys live under `supervisor:`. Defaults are in `SupervisorConfig` in `supervisor.py`.

| Key | Default | Meaning |
|---|---|---|
| `enabled` | false | master switch |
| `signal_key`, `signal_higher_better` | loss, false | what the divergence guard watches (GRPO: reward, true; set automatically) |
| `ema_decay`, `min_logs`, `spike_k`, `spike_z`, `spike_logs` | 0.9, 5, 0.5, 3.0, 2 | loss spike rule |
| `grad_spike_ratio`, `grad_spike_logs`, `grad_cap` | 10, 2, 1000 | grad norm rules |
| `nonfinite_grad_logs` | 1 | consecutive non-finite grad norms before rollback (3 under fp16) |
| `lr_backoff`, `max_rollbacks`, `cooldown_logs` | 0.5, 3, 3 | rollback behaviour |
| `snapshot_every` | 0 (save_steps) | steps between good-state snapshots |
| `persist_good` | false | also write the last good LoRA weights to `supervisor/good_state.pt` |
| `skip_ids_file` | none | drop the ids of an earlier `skipped_windows.jsonl` from the training rows |
| `eval_every`, `eval_at_start` | 0, false | task-metric evaluations (0 = guard only) |
| `dev_n`, `dev_sources`, `eval_batch_size`, `max_new_tokens`, `full_tools_prob` | 200, all, 8, 24 or 160, 1.0 | dev set and generation settings |
| `wrong_action_weight` | 0.5 | planner metric = exact - weight * wrong_action |
| `source_loss`, `source_loss_n` | true, 60 | per-source validation loss |
| `patience`, `min_delta`, `lr_factor`, `max_lr_reductions`, `overfit_drop` | 3, 0.01, 0.5, 2, 0.02 | plateau and overfit rules |
| `select_best` | true | finish with the best adapter by task metric |
| `probes`, `probe_file`, `probe_images_dir`, `max_probes` | true, built in, `<out>/probe_images`, all | behaviour probes |
| `drill_nan_at_step` | none | poison the weights on purpose to test the guard |

Limits: task evaluations are skipped under multi-GPU (WORLD_SIZE above 1; the guard still runs). The supervisor needs a PEFT model for best-adapter selection.

## 7. Sources

- Chowdhery et al., PaLM: Scaling Language Modeling with Pathways, 2022, arXiv:2204.02311 (restart about 100 steps before the spike, skip roughly 200 to 500 batches).
- Zhang et al., OPT: Open Pre-trained Transformer Language Models, 2022, arXiv:2205.01068 (lower the LR and restart from an earlier checkpoint).
- BigScience, BLOOM, 2022, arXiv:2211.05100; Groeneveld et al., OLMo, 2024, arXiv:2402.00838; OLMo Team, 2 OLMo 2 Furious, 2025, arXiv:2501.00656 (monitoring and handling of loss and grad-norm spikes).
- Molybog et al., A Theory on Adam Instability in Large-Scale Machine Learning, 2023, arXiv:2304.09871.
- Wen et al., Understanding Warmup-Stable-Decay Learning Rates: A River Valley Loss Landscape Perspective, 2024, arXiv:2410.05192.
- Liu et al., Same Pre-training Loss, Better Downstream: Implicit Bias Matters for Language Models, 2022, arXiv:2210.14199.
- Jaderberg et al., Population Based Training of Neural Networks, 2017, arXiv:1711.09846.
- Biderman et al., LoRA Learns Less and Forgets Less, 2024, arXiv:2405.09673.
- Prechelt, Early Stopping, But When?, in Neural Networks: Tricks of the Trade, 1998.
- Pascanu et al., On the difficulty of training recurrent neural networks, 2013, arXiv:1211.5063 (gradient clipping).
- PyTorch `ReduceLROnPlateau`; Karpathy, autoresearch (github.com/karpathy/autoresearch).

The PaLM, OPT, river-valley, Adam-instability and implicit-bias statements above were checked against the papers during this work; the BLOOM, OLMo, PBT and LoRA citations are given for context and were not re-read in this session.

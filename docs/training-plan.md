# Training plan: nf-ground and nf-plan

Owner: ml-train workstream. Status: plan with estimates; measured numbers from the smoke test are in section 7 and replace the
estimates in section 5 when they differ. Open weights and permissive data only; no paid API anywhere, not even as a teacher.

## 1. Models and stack

| Model | Base | Stages |
|---|---|---|
| nf-ground | Hcompany/Holo-3.1-4B (Apache-2.0) | LoRA SFT, then GRPO with a click-in-box reward |
| nf-plan | LoyalAI/Underdog-Poodle-4B (decision of the user, see licence note below); Qwen3.5-9B only as a gated alternative (not in the current budget, see section 5) | untouched-baseline eval, LoRA SFT, then GRPO with an exact tool-call reward |
| nf-ground-small | Holo-3.1-0.8B | not trained in this budget; used as the Mac fallback as is |

Licence note: Underdog-Poodle-4B is CC BY-NC 4.0 (Qwen3.5-4B post-trained for tool calling by Loyal AI, base Apache-2.0; commercial use needs
a licence from the authors). NightFoll is an experimental learning project, so the user accepted non-commercial weights here;
any derived nf-plan adapter and merged model inherits CC BY-NC 4.0 and must carry the attribution and the NOTICE of both. The
self-reported BFCL-V4 is 65.3 against 56.8 for Qwen3.5-4B. Its config, tokenizer and chat template were diffed against Qwen3.5-4B and are
byte for byte identical (Qwen3_5ForConditionalGeneration, `<tool_call><function=...><parameter=...>` XML), so `nf_train.toolcalls`
renders and parses it unchanged and the same LoRA targets, fla and causal-conv1d stack apply. It was trained to think by default; we
train and serve with thinking off (`<think>` closed in the prompt) for latency, which the baseline eval measures in the same mode.
The DFlash speculative draft LoyalAI/Underdog-Poodle-4B-DFlash (vLLM 0.31+) can speed serving later; not used in training.
loyal-6gb (Apache-2.0) as a data-generation teacher is on hold until the user decides.

Stack (pinned in `ml/train/pyproject.toml`): torch 2.14.0, transformers 5.25.1, TRL 1.20.0 (GRPOTrainer, vLLM colocate),
PEFT 0.22.0, flash-linear-attention 0.6.2 (0.4.2 lacks grouped value heads and breaks generate; 0.5.0 emitted garbage, fla issue 792), causal-conv1d through the
`kernels` hub package (no wheel exists for torch 2.14), liger-kernel 0.8.7, vLLM 0.35.0. LoRA on the language model only
(attention, Gated DeltaNet projections, MLP), vision tower frozen. bf16 weights, no QLoRA (quantized base hurts Gated DeltaNet
layers and saves memory we do not need on a 48 GB card).

Hardware: g6e.xlarge (L40S 48 GB, 4 vCPU, 32 GB RAM, $2.235/h) for every real run; g6.xlarge (L4 24 GB, $0.966/h) for the smoke test only.
The account has exactly 4 vCPU of G capacity, so one instance at a time. gp3 100 GB is about $0.0124/h; S3 and ssm are cents.

## 2. Data contract (stable; the data workstream converts into it)

All files are JSONL, one JSON object per line, UTF-8. Paths in `image` are relative to the dataset `root` given in the config
(absolute paths also work). Rows that fail validation are skipped and counted, never fatal. Breaking changes need a new field, not a new meaning.

### 2.1 Grounding row (`nf_train.data_ground`, loader `load_rows`)

    {"id": "unique string",
     "image": "relative/or/absolute/path.jpg",
     "width": 2432, "height": 1686,                  # size of the image file as stored (needed with pixel boxes)
     "instruction": "click the Save button",         # one natural language target, never a list
     "bbox": [x0, y0, x1, y1],                       # pixels of the stored image, OR
     "bbox_norm": [x0, y0, x1, y1],                  # fractions in [0, 1] (one of the two, bbox_norm wins)
     "platform": "macos|windows|linux|web|android|ios",
     "app": "application or site name",              # used for the held-out split; "" falls back to the row id
     "source": "dataset name",
     "split": "train|val|test"}                      # optional, default train

Rules: the box is the clickable target; training clicks its center, reward and metrics count any click inside it. Images are capped to
1,003,520 pixels (about 980x1024) in training, in the frozen metric and in serving, so the cap never changes labels. `app` matters:
validation holds out whole apps (hash of platform and app), and 1 app in 20 (`data_ground.frozen_holdout`) is sealed away for the
autoresearch metric and dropped from every training run automatically. A source with no app information must set `app` to something
coarse (for example the website or the screenshot id of the session), never leave one app for the whole dataset.
Eval sets (ScreenSpot-v2, ScreenSpot-Pro, UI-Vision) use the same format with `split: "test"` and are never trained on.

### 2.2 Planner row (`nf_train.data_plan`, loader `load_planner_rows`)

    {"id": "unique string", "source": "nightfoll-templates|toolace|hermes|when2call|glaive|...",
     "platform": "macos|windows|generic", "context": {...},                 # active app, selection, etc, rendered into the system prompt
     "messages": [{"role": "user|assistant|tool", "content": "text"}, ...],   # history, last turn is user or tool
     "tools": "nightfoll" | [OpenAI function dicts],                          # "nightfoll" means the 50 tools in spec/tools.json
     "target": {"kind": "calls", "calls": [{"name": "app_open", "arguments": {"name": "Safari"}}]}
             | {"kind": "clarify|no_tool", "text": "..."},
     "split": "train|val"}

The SFT completion is the rendered Qwen tool-call XML (or the text reply). The exact-match reward compares tool name and normalized
arguments in order. Open-set rows are converted by `data_plan.py` converters; sealed evals-workstream utterances are excluded by hash.
The frozen planner set is made of `nightfoll-templates` rows with unseen target signatures (`build_frozen_set.py --task plan`).

## 3. Data mix

| Stage | Data | Size used | Notes |
|---|---|---|---|
| ground SFT | GroundCUA (MIT), OS-Atlas macOS slice (Apache-2.0), Screen2AX Task/Element/Tree (Apache-2.0), AgentNet win/mac steps (MIT) | 24,000 rows | platform weights macos 0.45, windows 0.35, web 0.10, linux 0.05, android 0.05; scale jitter 0.3 |
| ground GRPO | same pool, after the difficulty filter (pass rate strictly between 0 and 1 over 6 to 8 samples) | up to 6,000 prompts | click-in-box reward |
| ground eval only | ScreenSpot-v2, ScreenSpot-Pro, UI-Vision, held-out macOS and Windows apps, frozen autoresearch set | about 800 frozen, a few thousand for the final eval | never trained on |
| plan SFT | arm A: NightFoll templates 0.50, paraphrases by an open model 0.15, ToolACE 0.10, Hermes function calling 0.07, When2Call 0.10, Glaive 0.08. Arm B: templates 0.30 plus teacher rows 0.20 (section 6) | 8,000 rows, 2 epochs | 25 percent of NightFoll rows carry all 50 tools |
| plan GRPO | NightFoll templates and paraphrases, difficulty filtered | up to 3,000 prompts | exact tool-call reward, wrong-action penalty |

## 4. Hyperparameters (starting points; autoresearch tunes the ones in `ml/autoresearch/program.md`)

| | ground SFT | ground GRPO | plan SFT | plan GRPO |
|---|---|---|---|---|
| LoRA | r 64, alpha 128, dropout 0.05 | continues the SFT adapter | r 32, alpha 64, dropout 0.05 | continues the SFT adapter |
| LR | 1e-4 cosine, 3 percent warmup | 1e-5 constant | 2e-4 cosine | 1e-5 constant |
| Batch | 2 x 8 accumulation = 16 | 4 prompts x 8 generations per step | 4 x 4 = 16 | 8 prompts x 8 generations |
| Length | 1,003,520 px image, completion about 12 tokens | max completion 32 | up to 6,144 tokens | max completion 160 |
| Schedule | 1 epoch | 300 steps, beta 0, DAPO loss, epsilon 0.2 and 0.28, group-normalized advantages | 2 epochs | 250 steps, same loss |
| Memory | gradient checkpointing every layer, sdpa attention | vLLM colocate 0.30 of the card, sleep mode | same as ground | same as ground |

## 5. Stages, GPU hours and dollars

Prices: g6e.xlarge $2.235/h, g6.xlarge $0.966/h, billed per second. The order matters: autoresearch runs first on the base model
(cheap, 15 minute runs), then one final SFT and one GRPO per model use the winning recipe. This avoids a throwaway first SFT.
Hours below are estimates from FLOP counts at about 25 percent utilization of the L40S and are replaced by the smoke-test
measurements in section 7 (rescaled L4 to L40S) before any real run is approved.

| # | Stage | Instance | GPU hours | Dollars |
|---|---|---|---|---|
| 0 | Smoke test (cap 90 min, measured, section 7) | g6.xlarge | at most 1.5 | at most 1.45 |
| 1 | nf-ground autoresearch: about 12 runs x 22 min (15 min budget plus load and sealed metric) | g6e | 4.4 | 9.8 |
| 2 | nf-ground final SFT, 24k rows | g6e | 3.0 | 6.7 |
| 3 | nf-ground eval (ScreenSpot-v2, Pro, UI-Vision, held-out) | g6e | 0.5 | 1.1 |
| 4 | nf-ground difficulty filter (vLLM, 8 samples per prompt) | g6e | 0.5 | 1.1 |
| 5 | nf-ground GRPO, 300 steps | g6e | 1.7 | 3.8 |
| 6 | nf-ground final eval, merge, FP8 and GGUF export | g6e | 0.7 | 1.6 |
| 7 | nf-plan arm 0: untouched Poodle-4B on sealed test, dev and held-out phrasing (the score to beat) | g6e | 0.3 | 0.7 |
| 8 | nf-plan autoresearch: about 8 runs x 20 min (on the arm A recipe, public data plus templates) | g6e | 2.7 | 6.0 |
| 9 | Teacher data: loyal-6gb on a patched llama.cpp, 16 slots, about 8,000 candidate rows (section 6) | g6e | 2.0 | 4.5 |
| 10 | A/B arm A SFT: public sets plus templates, 8k rows x 2 epochs (this is the plan SFT) | g6e | 2.0 | 4.5 |
| 11 | A/B arm B SFT: same recipe, 20 percent of rows from the teacher | g6e | 2.0 | 4.5 |
| 12 | A/B eval of arms A and B on the three unseen sets | g6e | 0.5 | 1.1 |
| 13 | nf-plan GRPO on the winning arm, 200 steps | g6e | 1.8 | 4.0 |
| 14 | nf-plan final eval and export | g6e | 0.5 | 1.1 |
| 15 | Storage, S3, SSM, data transfer (EBS 100 GB for about 30 h, S3 under 50 GB) | | | 1.5 |
| 16 | Contingency (about 10 percent: one crashed run per stage, reruns) | | | 5.0 |
| | Total including the smoke test at its cap | about 22.6 g6e hours | about 50.5 + 1.5 + 5.0 + 1.45 = about 58.5 |
| | Reserve left of the $64 target | | | about 5.5. Qwen3.5-9B planner SFT (about $7.6) does not fit unless stages 8 or 13 are cut or the reserve and unspent contingency add up |

The $70 account budget keeps a further $6 of safety. `infra/aws/launch.sh` refuses any launch that would push the ledger past
`NF_BUDGET_USD`; every real run (stages 1 to 14) needs the coordinator's go-ahead and `--allow-train`.

Cost guards: a 15 minute autoresearch run costs about $0.56 of GPU, so a crash costs at most the load time; the instance-side
watchdog stops the box on a max-runtime cap or 20 minutes of idle GPU; `infra/aws/guard.sh` is the external deadline; the ledger is
settled with measured cost by `infra/aws/cost.sh`.

## 6. Planner A/B test: with and without the teacher (decided by data, not by taste)

Question: does adding teacher-written examples (LoyalAI/loyal-6gb, Apache-2.0, ternary Qwen3.8-27B, BFCL v3 76.2 self-reported) to the
planner data beat the public sets plus our templates? The user wants it decided on unseen examples.

Arms (same base Underdog-Poodle-4B, same LoRA recipe, seed 0, 8,000 rows, 2 epochs, same tool-subset sampling; `configs/ab_armA.yaml`,
`configs/ab_armB.yaml`):

- Arm 0: untouched Poodle-4B (baseline, thinking off, full 50-tool catalogue).
- Arm A: NightFoll templates 0.50, paraphrases 0.15, ToolACE 0.10, Hermes 0.07, When2Call 0.10, Glaive 0.08.
- Arm B: arm A with 0.20 of the mass moved from templates to teacher rows (templates 0.30, teacher 0.20). Row count and epochs are equal;
  `tokens_seen` of both runs is logged and the job flags a mismatch above 10 percent (`budget_check.txt`).

Teacher data (`nf_train/teacher_gen.py`): the teacher writes 5 spoken requests per call, in a random style (terse, polite, filler words,
Indian English, ASR-garbled, rambling, indirect, number words), with the gold tool calls; 80 percent call rows, 12 percent clarify, 8 percent
no-tool. It runs on a local llama-server only (any other endpoint is refused). Kept rows pass: JSON parse; every call valid against the
spec; render then parse round trip equal to the gold; every spoken slot present in the utterance; no duplicate utterance or target;
no near duplicate of any evaluation row (exact normalized hash, 70 percent shared word trigrams, or word-set Jaccard above 0.8). The
sealed rows are used only inside this local filter, never sent to the teacher. Reject counts are reported by the job.

Unseen evaluation (none of it trained on or shown to the teacher; their utterance hashes are excluded from every training set by
`exclude_hashes_file`, which fails loudly when empty):

1. Sealed test: the 206 `test` rows of `evals/commands/suite.v1.jsonl` (suite 1.1.0, byte-identical sealed split; spec 0.2.0 with 50 tools) (whole template families, held-out slot values).
2. Held-out phrasing: 274 requests from 39 hand-written templates in `nf_train/ab_data.py`, written without the teacher and not derived from
   `nf_commands`, over 18 apps and 6 sites that no training or teacher prompt uses, plus clarify and no-tool rows.
3. The dev split of the suite (871 rows, suite 1.1.0) as a third, lower-stakes view (tuning data of the evals workstream, so not sealed).

Report per arm and set: exact match, tool accuracy, argument accuracy (given the right tools), clarify rate, no-tool rate, wrong-action
rate, each with a 95 percent bootstrap CI (2,000 resamples), and exact match by tool family. `python -m nf_train.ab_eval compare` writes the table.

Decision rule, fixed before any run: pick B only if on the sealed test the CI of B's exact match lies strictly above A's CI AND B's
wrong-action rate is not higher than A's; otherwise pick A (simpler). If B wins sealed but not on the held-out phrasing set, the report
flags a possible style effect for review. The paired bootstrap of B minus A is printed as supporting evidence.

Teacher cost estimate (needs the coordinator's go-ahead, job `infra/aws/jobs/teacher.sh`): one g6e.xlarge, steps: build the patched
llama.cpp with CUDA (about 12 min on 4 vCPU), download the 6.16 GB GGUF (2 min), generation. Each request has a static 1.2k-token
prefix (KV cache reused) and writes about 450 tokens; about 2,500 requests give 8,000 rows after about 35 percent rejection, so about
1.1M generated tokens. Memory-bound decode on the L40S allows about 2,000 tokens/s in theory at 16 parallel slots; assuming 25 percent
(ternary dequantisation and the rotation patch are unmeasured) gives about 500 tokens/s, so about 40 minutes. Total about 1.3 to 2.0 h:
**$2.9 to $4.5**, reserved at $4.5 in the table. The job caps generation at 75 minutes and keeps what passed. A probe of 8 requests runs first and
reports reject reasons and tokens/s before the long run, so a bad rate shows up in the first 10 minutes.

## 7. Smoke test measurements

(filled in after the run)

## 8. Evaluation and promotion

- Grounding: click-in-box accuracy on ScreenSpot-v2, ScreenSpot-Pro and UI-Vision (public eval sets), the frozen autoresearch
  set and held-out macOS and Windows apps, always at the serving pixel cap. Promote only if the held-out macOS score beats the base model.
- Planner: exact tool-call match, wrong-action rate and clarify rate on the frozen set and on the evals workstream's sealed suite. The untouched Poodle-4B score (stage 7, `python -m nf_train.eval_plan --base LoyalAI/Underdog-Poodle-4B`, full 50-tool catalogue, thinking off) is the baseline; the adapter ships only if it beats it.
- Each stage uploads only the final adapter, metrics and logs to S3; datasets and intermediate checkpoints never leave the instance.

## 9. Laptop GPU fallback (free)

RTX 4060 Laptop, 8 GB VRAM, 16 GB RAM with about 7.8 GB inside WSL2. The 4B models do not train there (bf16 weights alone are about 8 GB, and
there is no QLoRA path for Qwen3.5 or Gated DeltaNet). It is used for:

- (a) a free pipeline smoke test with Holo-3.1-0.8B: a few SFT steps and a few GRPO steps (HF generate, no vLLM), gradient checkpointing, images
  capped at 401,408 pixels. Configs `ml/train/configs/laptop_smoke_ground.yaml` and `laptop_smoke_ground_grpo.yaml`, driver
  `infra/laptop/train_smoke.sh` (written, not yet run; its ssh quoting is untested). It proves the code end to end even when AWS has no capacity.
- (b) later, real training of the 0.8B Mac-fallback grounder (same recipe, smaller images and batch 1).

Rules: the GPU also serves the model host (llama-server, about 3.9 GB VRAM), so training runs only with it stopped
(`schtasks /End /TN nightfoll-model-host`, then `schtasks /Run /TN nightfoll-model-host`); the script always restarts it. Windows available RAM must be at least
3 GB at the start, and the run is stopped if it falls under 2 GB. The run is a `systemd-run --user` unit with `MemoryMax=6500M`; never `wsl --shutdown`.
The data stays in `~/nightfoll-data` on the laptop (the data workstream downloads there). The progress file records when the GPU is taken and given back.

## 10. Deploy and test

After training (all steps run on the GPU host except the copy and the tests):

1. Merge the LoRA: `python export/merge_lora.py --base <base> --adapter <runs/.../adapter> --out merged/<name>`.
2. Export GGUF: `bash export/to_gguf.sh merged/<name> out/<name> <name>` gives `<name>-Q4_K_M.gguf` plus the vision projector `<name>-mmproj-f16.gguf`
   for the vision models (nf-ground, and nf-plan because Poodle-4B is a vision-language model). `export/verify_gguf.sh` loads the file and answers one prompt.
3. Pull the files from S3 to the Mac, then copy them to the laptop server's `C:\nightfoll\models` (scp). Record them:
   `python ml/train/export/add_to_manifest.py --manifest server/laptop/models.manifest.json out/<name>/*.gguf` (adds name, size and sha256, marked `"local": true`;
   the manifest lives on the model-host branch). The laptop re-checks the hashes.
4. Serve with llama-server through `server/laptop/nf-serve.ps1` (`-Action start -Config single|dual`; the model host pins the planner and grounder ports).
5. Run `nf-eval` against that endpoint from both the Windows laptop (the machine the models were served and, for 0.8B, trained on) and the Mac.
   The grounder is also evaluated with `nf_train.eval_ground` on the GGUF-served model to confirm the Q4_K_M quantization costs under 2 points.
6. User trials on both devices when the user schedules them. The Mac can run the 0.8B grounder locally if needed (about 1.3 s per click at 960 px).

Promotion needs: held-out eval above the base model, the GGUF check, and the A/B decision for the planner (section 6). Licence note for shipping: nf-plan
derived from Poodle-4B is CC BY-NC 4.0.

## 11. Compute replan: Kaggle GPUs and the laptop (supersedes the dollar table in section 5)

AWS GPU capacity never appeared (g6, g5 and g6e in ap-south-1a and 1b all returned InsufficientInstanceCapacity for over an hour), so the user moved
training to Kaggle free GPUs and the laptop RTX 4060. The AWS code stays for later; nothing is running there. The unit is now GPU-hours per week, not dollars.

Kaggle limits: about 30 GPU-hours per week per account, 12 hours per session, about 20 GB of output, only `/kaggle/working` persists. Reserve 3 hours of slack,
so plan 27. Checkpoint at least every 45 minutes. T4 (sm75) has no bf16: train in fp16 with loss scaling. Private script kernels, T4 x2 if the metadata allows.
Nothing secret goes into a kernel; models come from public Hugging Face repos.

Order and rough budget (T4 is about 4 to 5 times slower than the L40S for this workload, so the estimates below are the section 5 hours scaled and MUST be replaced by
the probe measurements; they are placeholders to size the week):

| Week step | What | GPU-hours (placeholder) |
|---|---|---|
| 1 | Probe kernel (20 to 30 min): fla 0.4.2 and causal-conv1d on sm75, loyal-6gb llama.cpp build for sm75, sec per sample for Holo-4B SFT and Poodle-4B SFT, peak VRAM | 0.5 |
| 2 | Smoke test (same content as the AWS smoke) | 1.0 |
| 3 | loyal-6gb teacher data generation (replaces the AWS teacher job) | 3 to 5 |
| 4 | Planner A/B: arm 0 eval, arm A SFT, arm B SFT, evals (short text sequences, cheapest) | 8 to 12 |
| 5 | Holo-3.1-4B grounder SFT on a reduced high-value mix sized to the remaining hours; GRPO only if hours remain | rest of the week, then week 2 |

Laptop (RTX 4060, 8 GB, WSL2): Holo-3.1-0.8B grounder (Mac fallback) and a Qwen3.5-2B text-only planner candidate, LoRA with gradient checkpointing. The 2B planner joins the A/B as an extra
arm scored on the same unseen sets. Procedure and rules are in section 9 (stop the model host first, Windows available RAM at least 3 GB, pause under 2 GB, systemd-run --user, record take and release).

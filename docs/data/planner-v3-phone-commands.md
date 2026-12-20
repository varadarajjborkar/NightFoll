# Dataset card: planner v3 phone_commands

Status: built 2026-12-20 (builder `ml/data/planner_v3/build_phone_commands.py`, seed 0). 1,574 rows, platform android.

## What it is

Spoken phone commands for the planner that the Android share of ml-train (`nf_android`: swipes, navigation, app opens, long presses, volume, media, app list) does not cover: like, unlike, save, follow, share and open comments by voice
(`ui_click` on `screen:the like button` and its siblings, the convention of `docs/design/pointer-grounding.md`), "doomscroll for me" and "keep scrolling" (one `ui_swipe up`, the skill loop repeats), "skip three reels" (three swipes),
pause and play (`media_play_pause`), hold a thing (`hold_ms`), and chains in order: open an app then scroll or like, like then next, like, save and next, go home then open an app, next then comment.
"Stop scrolling", "that is enough" and "I'm out" end the session with a short friendly reply and no call. Conventions of `spec/proposals/tools.0.4.0-android.json`: `ui_swipe.direction` is the way the finger moves (next video is up), `device_nav` for back and home.
Per `docs/design/android.md` section 6, follow, share and comment are acted on by the planner and confirmed by the safety gate, not refused by the model.

## Counts

| split | rows |
|---|---:|
| eval | 187 |
| train | 1,333 |
| val | 54 |
| total | 1,574 |

By platform: android 1,574. By target: calls 1,495, no_tool 79.

By category: android.phone_like 160, android.phone_chain_open 151, android.phone_chain_react 138, android.phone_next 132, android.phone_chain_next 103, android.phone_many 95, android.phone_doomscroll 92, android.phone_chain_nav 83, android.phone_open_app 75, android.phone_chain_react3 60, android.phone_prev 58, android.phone_unlike 55, android.phone_chain_many 53, android.phone_save 47, android.phone_stop 47, android.phone_comments 35, android.phone_hold 34, android.phone_pause 34, android.phone_farewell 32, android.phone_nav 32, android.phone_follow 29, android.phone_share 29.

Dropped at build: duplicate 105, sealed_collision 35.

## Format and where it is

`~/nightfoll-data/datasets/planner_v3/phone_commands.jsonl` plus `phone_commands.counts.json` (counts, drops). Same row format as the Android share of ml-train (`planner_android/android_*.jsonl`): no `system` field, `data_plan.build_messages` renders `planner_system(android, context)` from the device context (device, screen, frontmost_app). Source `nightfoll-android`, tag `phone_commands`. It is not in `plan_sft_v3.yaml` yet: add it as a source (weight about 0.02) or concatenate it into `android_train.jsonl`.
Row fields: `id`, `source`, `category`, `platform`, `context`, `messages` (one user turn), `tools` ("nightfoll"), `target` (`calls` | `clarify` | `no_tool`), `split` (train, val, eval), `request`, `tag`.
Train and val feed SFT (`data_plan.load_planner_rows(paths, split)`); `eval` rows use wording and vocabulary that never occur in train and are for scoring only.

## Leak control

`ml/data/planner_v3/check_leaks.py` (run after every build, exit status 1 on a failure) checks: no request equals a sealed or held-out utterance exactly, by hash or by its filler-free core
(sealed suite, held-out phrasing, A/B dev, os_terms cases, live demo regression, context rows); no train or val request equals an eval request; eval-only fixed phrases never occur in train;
every call validates against the tool spec and every `ui_type` text is a verbatim span of the request. Last result: 0 failures.
Held-out parts are chosen by hash of the vocabulary item (`common.Vocab`): about 25 percent of every pool of frames, verbs, lead-ins, fillers, apps, sites, names and speech slips occurs only in eval.

## Licence and provenance

Templates written for this project, no model, no external data. Ground truth comes from the tool spec, the OS term files and the compose-send rules, never from a model. Apache-2.0 like the rest of the repository.

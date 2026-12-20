# Dataset card: planner v3 demo_patterns

Status: built 2026-12-20 (builder `ml/data/planner_v3/build_demo_patterns.py`, seed 0). 8,425 rows.

## What it is

The planner failures of the first live voice demo, turned into training rows: speech as a recogniser writes it (fillers, stutters, repeats, trailing backchannels, Indian-English lead-ins) in front of
60 families: app verbs (open, quit only on an explicit close, quit, exit or shut, hide, focus, minimise, maximise, close window), made-up and speech-garbled app names passed through as said,
app versus website and named browsers, self-corrections ("open it on Opera, wait, make that on Edge"), lists of apps, multi-step chains of 2 to 4 in the order spoken with implicit prerequisites
(open the app if it is not running, focus it if it is, then type or press the key), tabs (current, by index, by name, next, previous, new), search and page requests, Trash and Bin, settings panes,
volume, brightness, dark mode and toggles, scrolling and "next reel", clicks on what is on screen (`screen:<description>` refs such as "the like button on this video"), complaints (still open, never asked, try again),
and off-task speech (greetings, thanks, farewell, doubt, singing, musing) with short friendly replies. "I'm out." and the other farewells never quit anything.

## Counts

| split | rows |
|---|---:|
| eval | 983 |
| train | 7,128 |
| val | 314 |
| total | 8,425 |

By platform: macos 6,068, windows 2,357. By target: calls 7,718, clarify 213, no_tool 494.

By category: app_verb 1210, chain2 612, self_correct 520, prereq 452, chain3 297, list_same 273, stt_app 273, site_browser 271, search 259, screen_click 249, app_vs_site 226, tab_named 222, made_up_app 206, trash 187, self_correct_site 181, site 181, page 124, self_correct_browser 113, chain4 108, offtask_farewell 105, complaint_tab 98, offtask_muse 98, scroll_reel 98, scroll_dir 96, tab_cur 96, tab_idx 94, scroll_app 92, basic_window 83, complaint_search 75, basic_vol 74, complaint_open 71, basic_toggle 70, complaint_retry 69, chat_open 68, complaint_quit 59, offtask_sing 59, offtask_unfinished 58, offtask_greet 56, offtask_doubt 54, offtask_thanks 53, scroll_bare 50, complaint_never 49, complaint_scroll 48, tab_new 47, complaint_min 45, basic_bright 44, basic_misc 43, offtask_sendq 41, basic_dark 39, basic_volset 38, complaint_wrong 38, complaint_perm 37, basic_settings_app 35, offtask_how 33, scroll_bot 33, basic_pane 32, tab_next 32, scroll_amt 28, tab_prev 27, basic_briset 23, scroll_top 23, scroll_prev 20, scroll_lot 17, scroll_side 13.

Dropped at build: duplicate 18, heldout_phrase_in_train 97, sealed_or_heldout_collision 117.

## Format and where it is

`~/nightfoll-data/datasets/planner_v3/demo_patterns.jsonl` plus `demo_patterns.counts.json` (counts, drops). Every row carries the exact production system text (prompt v3 plus the `[os]` block) and the user message with the `[context]` block and `os terms:` lookup, rendered by `agent/crates/nightfoll-agent/examples/planner_prompt.rs`; the trainer uses the row's `system` field as is (`data_plan.build_messages`).
Row fields: `id`, `source`, `category`, `platform`, `context`, `messages` (one user turn), `tools` ("nightfoll"), `target` (`calls` | `clarify` | `no_tool`), `split` (train, val, eval), `request`, `system`, `system_prompt_version`, `family`.
Train and val feed SFT (`data_plan.load_planner_rows(paths, split)`); `eval` rows use wording and vocabulary that never occur in train and are for scoring only.

## Leak control

`ml/data/planner_v3/check_leaks.py` (run after every build, exit status 1 on a failure) checks: no request equals a sealed or held-out utterance exactly, by hash or by its filler-free core
(sealed suite, held-out phrasing, A/B dev, os_terms cases, live demo regression, context rows); no train or val request equals an eval request; eval-only fixed phrases never occur in train;
every call validates against the tool spec and every `ui_type` text is a verbatim span of the request. Last result: 0 failures.
Held-out parts are chosen by hash of the vocabulary item (`common.Vocab`): about 25 percent of every pool of frames, verbs, lead-ins, fillers, apps, sites, names and speech slips occurs only in eval.

## Licence and provenance

Templates written for this project, no model, no external data. Ground truth comes from the tool spec, the OS term files and the compose-send rules, never from a model. Apache-2.0 like the rest of the repository.

# Dataset card: planner v3 os_terms

Status: built 2026-12-20 (builder `ml/data/planner_v3/build_os_terms.py`, seed 0). 5,837 rows (about 2,900 per platform, after drops).

## What it is

Requests in the operating system's own words, everyday or cross-platform words and speech-to-text slips (`ml/data/os_knowledge_v3.md`): Dock and Taskbar, Spotlight and Start search, Trash and Recycle Bin and "bin", Mission Control,
Task View, Control Center, snap and tile ("dock this window to the left"), hidden files, quick look, emoji picker, startup apps, and the other terms of the files (95 per platform, 14 of them core) with a settings pane, a folder, a key or a tool.
Ground truth is the term files `spec/os_terms/{macos,windows}.json` (`tools` examples and `fast` entries). Families: plain name, everyday synonym, speech-error variant, example phrasing, compound
(two requests in one), questions answered from the term's description, other-platform guards ("Siri is a Mac feature and is not on this PC"), statements that are not requests ("snap judgement is not my thing"),
and searches that only contain a term word, plus the 11 failure patterns of the project notes (spaced or misheard names, other-platform app names, hidden dock, startup apps, emoji and more). Synonyms that name one instance ("desktop 2", "tile left") are never swapped for a sibling term. 20 percent of the non-core terms occur only in eval; 20 percent of train rows carry
the `[os]` section with 30 percent of its term lines dropped, and non-core terms outside the section carry no lookup.

## Counts

| split | rows |
|---|---:|
| eval | 901 |
| train | 4,721 |
| val | 215 |
| total | 5,837 |

By platform: macos 2,915, windows 2,922. By target: calls 5,328, no_tool 509.

By category: everyday 1850, stt 1018, plain 1012, compound 500, example 310, guard_other_platform 220, question 192, negative_action 122, negative_search 101, negative_statement 97, failure_other_platform_app 68, failure_emoji 62, failure_startup_apps 62, failure_clipboard 44, failure_hidden_files 33, failure_spotlight_spaced 32, failure_snap 31, failure_quick_look 30, failure_dock_hide 28, failure_task_view 25.

Dropped at build: duplicate 20, heldout_phrase_in_train 159, no_lookup_for_non_core_term 243, sealed_or_heldout_collision 90, train_text_in_eval 51.

## Format and where it is

`~/nightfoll-data/datasets/planner_v3/os_terms.jsonl` plus `os_terms.counts.json` (counts, drops). Rows carry the exact production system text (prompt v3 plus the `[os]` block) and the user message with the per-request `os terms:` lookup.
Row fields: `id`, `source`, `category`, `platform`, `context`, `messages` (one user turn), `tools` ("nightfoll"), `target` (`calls` | `clarify` | `no_tool`), `split` (train, val, eval), `request`, `system`, `system_prompt_version`, `term`.
Train and val feed SFT (`data_plan.load_planner_rows(paths, split)`); `eval` rows use wording and vocabulary that never occur in train and are for scoring only.

## Leak control

`ml/data/planner_v3/check_leaks.py` (run after every build, exit status 1 on a failure) checks: no request equals a sealed or held-out utterance exactly, by hash or by its filler-free core
(sealed suite, held-out phrasing, A/B dev, os_terms cases, live demo regression, context rows); no train or val request equals an eval request; eval-only fixed phrases never occur in train;
every call validates against the tool spec and every `ui_type` text is a verbatim span of the request. Last result: 0 failures.
Held-out parts are chosen by hash of the vocabulary item (`common.Vocab`): about 25 percent of every pool of frames, verbs, lead-ins, fillers, apps, sites, names and speech slips occurs only in eval.

## Licence and provenance

Templates written for this project, no model, no external data. Ground truth comes from the tool spec, the OS term files and the compose-send rules, never from a model. Apache-2.0 like the rest of the repository.

# Dataset card: planner v3 compose_send

Status: built 2026-12-20 (builder `ml/data/planner_v3/build_compose_send.py`, seed 0). 4,937 rows.

## What it is

The send versus type frames of `docs/design/compose-send.md`. The first verb decides: send, text, message, msg, tell, ping, dm, reply and "write back" send (type the message then press enter),
type, write, draft, put, enter and compose only type; a later "send" is content ("type can you send me the notes"). Content is a verbatim span of the request (fillers dropped, profanity kept).
Families: send by name with the chat to open first, send here, send to a named app, send with a missing recipient or app (one short question), type, type to a name, type with a trailing "and send it" (typed only, the pause rule belongs to the speech engine),
follow-ups ("send it", "yes you can send", "I asked you to send it"), cancel ("don't send it"), nothing to send (a question), replies and reactions by right click, open a chat, search inside an app,
and "tell me a joke" style requests to the assistant, answered in a friendly way instead of being treated as messages.

## Counts

| split | rows |
|---|---:|
| eval | 593 |
| train | 4,178 |
| val | 166 |
| total | 4,937 |

By platform: macos 3,384, windows 1,553. By target: calls 4,440, clarify 340, no_tool 157.

By category: send_name 1017, type 734, send_to 495, type_trail_send 305, send_here 287, type_name 282, react 236, follow_send 209, send_missing 209, reply 183, open_chat 181, follow_permission 130, follow_complaint 124, search_in_app 124, follow_nodraft 106, tell_me 93, reply_draft 91, follow_cancel 89, reply_bare 42.

Dropped at build: duplicate 55, heldout_phrase_in_train 189, sealed_or_heldout_collision 8, train_text_in_eval 19.

## Format and where it is

`~/nightfoll-data/datasets/planner_v3/compose_send.jsonl` plus `compose_send.counts.json` (counts, drops). Rows carry the exact production system text and user message like demo_patterns (renderer `planner_prompt`).
Row fields: `id`, `source`, `category`, `platform`, `context`, `messages` (one user turn), `tools` ("nightfoll"), `target` (`calls` | `clarify` | `no_tool`), `split` (train, val, eval), `request`, `system`, `system_prompt_version`.
Train and val feed SFT (`data_plan.load_planner_rows(paths, split)`); `eval` rows use wording and vocabulary that never occur in train and are for scoring only.

## Leak control

`ml/data/planner_v3/check_leaks.py` (run after every build, exit status 1 on a failure) checks: no request equals a sealed or held-out utterance exactly, by hash or by its filler-free core
(sealed suite, held-out phrasing, A/B dev, os_terms cases, live demo regression, context rows); no train or val request equals an eval request; eval-only fixed phrases never occur in train;
every call validates against the tool spec and every `ui_type` text is a verbatim span of the request. Last result: 0 failures.
Held-out parts are chosen by hash of the vocabulary item (`common.Vocab`): about 25 percent of every pool of frames, verbs, lead-ins, fillers, apps, sites, names and speech slips occurs only in eval.

## Licence and provenance

Templates written for this project, no model, no external data. Ground truth comes from the tool spec, the OS term files and the compose-send rules, never from a model. Apache-2.0 like the rest of the repository.

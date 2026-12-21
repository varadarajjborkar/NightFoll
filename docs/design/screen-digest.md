# Screen digest, tool retrieval and the planner v4 data plan

Workstream screen-digest, session 1 (2026-12-21). Code: `agent/crates/nf-digest`, hook in
`agent/crates/nightfoll-agent/src/agent/digest.rs`, eval in `evals/digest/`. Progress and numbers:
the project notes.

## Why

The planner (Underdog-Poodle-4B with the planner LoRA on the laptop) gets about 7,900 prompt tokens per
request. Nearly all of that is the tool catalogue (about 5.5k tokens) and rules; the screen is absent
unless the request looks like a click. It fails exactly where the answer is on the screen (pick the other
Wi-Fi network, close the visible GitHub tab, open the chat in the list, send the draft). The goal is the
small model's understanding of the screen inside a small window, solved for any app.

## The digest (`nf-digest`)

Input: the `ui_tree` text (Mac, Windows and phone print the same format), the front app and window, the
request, the browser tabs when known, the last actions with outcomes. Output: 100 to 300 tokens in
practice, 600 at most, built in 60 to 500 microseconds.

```
[screen]
app: System Settings  window: "Wi-Fi"
toolbar: b1 "Back", b2 "Forward"
sidebar list: 4 rows: l1 "Wi-Fi" *, l2 "Bluetooth", l3 "Network", l4 "Battery"
list: 2 rows: l5 "Office-WiFi | Connected", l6 "CafeGuest | Secured"
controls: c1 "Wi-Fi" on
```

What it says, and how it is found (nothing app specific):

- Regions from the window geometry: toolbar (top band), sidebar (the leftmost list of a wide window; its
  right edge is the boundary), main, bottom bar (three to eight alike controls in the bottom tenth).
- Lists from columns of alike elements (same left edge and width, stacked): outermost labelled rows, plus
  columns of four or more links or buttons. Each list line has the row count, how many are on screen
  (rows in the tree but outside the window are counted and not offered), `scrollable` when the executor
  flags it, what each row offers (the first words of the buttons inside rows, kept when a second row has
  them) and the rows most like the request first, the selected row marked `*`.
- Tabs from the host's tab list (index = the number `browser_tab_switch` takes) or tab elements.
- Fields with their state (`empty`, `text "..."`, `hidden` for anything called password), toggles
  (`on`/`off`, popups `= value`), dialogs, sheets and menus first (`sheet is open, says "...": d1 ...`),
  the last message of an open conversation, the focused element, `did:` lines for the last three actions.
- Roles come from the executor and from the generic affordance classifier of `nf-screen` (search field,
  message composer, send button, chat row, dialog button, toolbar button).
- The budget shrinks in five levels (fewer rows, fewer controls, shorter labels) until it fits.

Stable ids: `l3` names the same row on the next turn while the row exists (`IdMemory`, reset when the
front app changes). The planner cites an id as `ref`; `Digest::rewrite_ref` turns it into the executor
ref of the tree the digest came from, so a re-read tree with new refs does not break the plan.

## Tool retrieval (`ToolRetriever`)

The catalogue is 56 tools, 22.7k characters of schema. Retrieval keeps a core (ui_click, ui_type, ui_key,
ui_tree, screen_capture, app_open, app_focus, app_quit, browser_open_url; 7.1k characters) and opens
tool families (`audio_*`, `browser_*`, `window_*`, ...) from three sources: cue words per family (what the
tools do: volume, tab, minimise), rare words of the tool descriptions, and the screen (tabs on screen open
the browser family; an open dialog adds menu_select; rows outside the window add ui_scroll). Drag, move and
swipe come only when the words ask. With no digest and no cue at all it abstains and offers everything;
with a digest it falls back to the core. The tools go out core first, then in catalogue order, so the start
of the prompt is the same for every request and the model host can reuse its cache of it.

Recall of the needed tool: 1,214 of 1,214 command-suite cases and 131 of 131 live cases (the cues were
tuned on these, so they are a dev score), 59 or 60 of 60 on `evals/digest/retrieval_heldout.jsonl` (written
after the cues, so not clean either). Mean tools offered 17 of 56, mean 32 percent of the schema
characters.

## Switch

`NIGHTFOLL_DIGEST=digest|retrieval|both` (unset: off). In `Agent::plan` the digest goes into the context
block after the other blocks; the tool subset goes to `Planner::plan_with_tools`; ids in the planner's
calls are rewritten. The phone is left out (its tree read takes seconds). Default off until the eval
below says the planner profits.

## Eval of screen-grounded decisions (`evals/digest`)

`gen_cases.py` writes 298 situations over 13 families (Wi-Fi networks, browser tabs, chat lists, compose
and send, dialogs, mail, files, music, forms, toggles, context menus, ambiguity, remarks) in two or more
apps each, with names and sites varied by seed. They are shaped like the demo failures but share no
wording with the demo log. Each has the tree, tabs, utterance and what is right: click that element
(any of several accepted actions), ask one question, or do nothing. `digest_eval` plays them against the
real planner with `base` (what the planner gets today: front app, window, tab list), `digest`, `digestL`
(with a one-line legend of the ids) and `retr`/`retrL` (digest plus retrieved tools). A `screen:<what>`
ref is resolved the way the agent does it, through the AX part of the self-resolution cascade.

Results: see the progress file.

## Planner v4 data plan (open data only)

Goal: a planner that reads the digest and the trimmed tool list natively, for one A100 run.

Prompt format: system prompt v5 plus the core tools plus the retrieved families, then the `[context]`
block with `[screen]` (the digest, rendered by `nf-digest` through `examples/digest_batch.rs` so train and
serve are byte identical, as `planner_prompt` does for v3), then the request. The legend line is dropped:
training teaches the ids.

Sources (rows are request, digest, retrieved tools, target call or one question or no call):

| Source | Rows | What it teaches |
|---|---|---|
| GUIrilla-Task (macOS AX trees, 27k click/type tasks, CC BY-NC) rendered to `ui_tree` text and the digest, target bbox mapped to the element | 4,000 | click or type on the right element, ids and `screen:` refs on real macOS trees |
| AndroidControl accessibility trees (Apache-2.0), phone digests | 1,500 | the same on the phone, bottom bars, lists |
| Mind2Web DOM (CC BY 4.0) turned into trees | 1,000 | web pages, many alike links |
| Own generator, scaled from `gen_cases.py` (new apps, paraphrases, entity pools), split by app and entity from the eval | 2,500 | the screen-grounded decisions of the demo failures, generalised |
| Ask-first and ambiguity rows built from the same trees (two alike buttons, empty composer, two networks) | 1,200 | one specific question naming the choices |
| Remarks and no-op rows with a digest | 600 | silence on remarks |
| Planner v3 rows (demo patterns, compose and send, OS terms, new actions) re-rendered with a digest of an unrelated tree and the retrieved tools | 2,500 | ignore the screen when the request is about the machine; do not forget v3 |
| General text answers, when2call | 1,200 | no forgetting (the standing probe) |

Total 14,500 rows. Leak rule as for v3: hash by app and entity, eval cases and the 131 live cases blocked.
Cost: v3 ran 7,500 rows in about 2.6 hours on an A100; v4 prompts are shorter (the tool list is about 2.5k
tokens shorter, the digest adds about 150), so about 1 s a row, 14,500 rows in about 4 hours, about $3 at
the box's $0.74 an hour. Renting or starting a box needs the user's OK (the Vast box 66742802 is
destroyed); the same run fits a Kaggle P100 only at a much lower row count.

Training: continue the v3 adapter at lr 5e-5, LoRA rank 16, one epoch, the supervisor selecting by the
held-out task metric (pass rate on `evals/digest/cases.jsonl`, dev part) with the live regression and the
forgetting probe as vetoes.

Closed-model labelled sets are not used; they stay a last resort after the open data saturates.

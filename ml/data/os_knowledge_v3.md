# Planner v3 data spec: OS terms

Training rows that teach the planner what each OS calls its parts, so a request such as "remove Slack from the taskbar"
on a Mac (taskbar means the Dock) or "open the dustbin" (Trash) lands on the right tool. Spec only; no rows are built yet.

## Why

The `[os]` system-prompt section (`nightfoll-agent os-terms --platform P`, 790 to 820 tokens) and the per-request `os terms:`
lookup (at most 250 tokens) carry this knowledge in the prompt. An adapter that has seen the section during training uses it
better and can later do without the lookup. Config flag: `[planner] os_knowledge` (off by default until the live eval is in).

## Row layout

- System prompt: the exact production text, `Planner::system_text()`, which is prompt version 3 plus a blank line plus
  `OsTerms::core_block()`. Render it with the agent so the bytes match; never retype it. One platform per row.
- User turn: built by `nf_planner::build_user_message` (as in `ml/data/context_block/build.py`), including the `os terms:` lookup
  section when `OsTerms::lookup(text, 900)` returns one. The lookup is therefore in the training rows in the same cases it is at run time.
- Target: the tool call(s) of the matching case, validated against `spec/tools.json`, or a one-line question when the term
  is ambiguous on that OS (for example "the launcher" on Windows).
- Tools offered: the platform tool list (52 tools), full list in 25 percent of rows, as in `configs/plan_sft_v2.yaml`.

## Request families (target 3,000 rows per platform, 6,000 in all)

| Family | Share | Source |
|---|---|---|
| plain: the OS's own word ("open the Trash", "show the Task View") | 20% | each term's `name` in `spec/os_terms/{macos,windows}.json` |
| everyday and cross-platform words ("taskbar" on a Mac, "recycle bin", "dustbin", "start menu" on a Mac, "file explorer") | 35% | each term's `synonyms`, per platform |
| speech errors ("the dog" for Dock, "dok", "task bar", "recycling been") | 20% | each term's `heard`, plus sound-alikes from `nf-fuzzy` `sound_key` neighbours of the term names |
| compound ("show stage manager and spaces", "open airdrop then quick look") | 10% | two terms, the targets are both calls in order |
| negatives: a word that looks like a term but is not ("dock the window", "trash talk", "start menu of the restaurant") | 10% | hand templates; target is the right non-OS action or a text reply |
| other-platform guards: a term of the other OS asked on this OS where no equivalent exists ("snap layouts" on a Mac) | 5% | target is a one-line "not on this Mac" reply |

Phrasing frames: 40 templates per verb group (open, show, hide, add, remove, pin, turn on or off, close, find), with fillers
("please", "can you", "hey") and Indian-English forms ("kindly open", "do one thing, open"). Names of apps in the
add or remove frames come from the app pools already used by the context-block builder.

## Rules

- Ground truth is the term file, not a model: no teacher model, no API; every target call validated by the schema checker.
- Hold out: the 92 phrasings of `evals/os_terms/cases.jsonl` are sealed, so no train row may have the same normalised text;
  also hold out 20 percent of terms (by hash) for a "new term" split that measures whether the adapter reads the section
  or only memorised the terms.
- Mix: 30 percent general data as in `configs/plan_sft_v2.yaml` (text answers, no tool call), so the OS rows do not
  push the adapter into acting on every question. Run the forgetting probe on the candidate adapter.
- Section variants: 80 percent of rows carry the full section, 20 percent carry it with a random 30 percent of the
  non-always-on lines dropped (the section changes when terms are added), and some rows carry no lookup although the term is not in the section,
  so the model also learns to act on its own knowledge when the section is silent.
- Score with `evals/os_terms/run_os_terms.py` (planner alone with `--no-fastpath`, on and off) plus the live regression
  (`evals/live/run_regression.py`, baseline 51 of 52); the adapter is kept only if the regression does not drop.

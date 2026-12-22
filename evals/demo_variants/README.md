# demo_variants: test cases from the live demos

The agent runs for real (real planner and grounder on the laptop) against a fake Mac.

| File | What |
|---|---|
| `seed.jsonl` | the 118 utterances of the two demos of 2026-12-22, hand-labelled, names invented, insults as `<insult>` |
| `gen.py` | the dev variations (writes `dev.jsonl`, not in git): 973 sessions, 1384 utterances, 36% want no action |
| `world.py` | the fake screens (editor, profile chooser, browser pages, chat, app windows, menu bar) |
| `fake_exec.py` | a fake executor over MCP: trees, windows behind, rendered screenshots, a log of what each action really hit |
| `export.py` | the dev set in the planner LoRA format (context block approximated; nothing is trained) |
| `judge.py` | right, false action, missed, asked needlessly, false "done" |
| `run.py` | runner and table |

```
python3 evals/demo_variants/run.py --agent <copy of nightfoll-agent> --cases evals/demo_variants/seed.jsonl --out r.jsonl
python3 evals/demo_variants/run.py --report r.jsonl
```

The run uses the demo's environment (`NIGHTFOLL_DIGEST=both`, `NIGHTFOLL_PROMPT6=B`) and the model hosts of
`~/.config/nightfoll/config.toml`; it needs Pillow. Laptop runs go through the job queue (`--max-seconds` and the
same `--out` continue a run). Nothing on the Mac is read or touched by the fake executor.

Two failures the user named have their own tags and table lines: `alien` (click what is described, in an app
nobody named) and `trail` (a follow-up that belongs to the place the earlier turn opened).

A case is a list of turns in one agent session. Each turn declares its own screen (so a failed earlier turn
does not spoil the later label, and the user can switch windows "by hand") and its expected effect.

## Fast set

`fast_dev.jsonl` is a small cut of the dev variations over the failure groups of the seed baseline, for use
between full rounds (under 5 minutes of laptop time).

## Held-out set

873 more sessions (1256 utterances) from families with their own phrasing templates live in
`~/nightfoll-data/demo_variants/heldout/`. Whoever fixes the agent does not open that folder; only the score
table is shared (`run.py --quiet`).

`--hard` makes the same cases harder to see: 45 small repeated labels, a terminal peeking over a free spot with
the user's words, small type, and a dark theme on about half the windows. Its numbers are a separate series.

The agent is run with an empty HOME, because it reads browser bookmarks and other personal files under it.

## Wide set

Everyday requests outside the families above (windows, dock, files, menus, forms, dialogs, timers, questions,
dictation, asking and holding back). `wide_families.py` holds the screens and sessions, `wide_gen.py` writes
`wide_dev.jsonl` (kept in git), `wide.py` is the engine: screens are data, actions change a small state, and
the judge compares the state after a turn, so any route to the goal counts and any other change is a false
action. `test_wide.py` replays a right and a wrong scripted run for every turn. A second set of 12 families
lives outside git in `~/nightfoll-data/demo_variants/heldout2/`; only its total is shared.

```
python3 evals/demo_variants/wide_gen.py && python3 evals/demo_variants/test_wide.py
python3 evals/demo_variants/run.py --agent <copy> --cases evals/demo_variants/wide_dev.jsonl --out r.jsonl
```

## Weaknesses

- Screens are drawn, not captured: far less clutter than real ones, so vision numbers are optimistic.
- The text goes in as the final transcript: no speech recognition, vocabulary correction, barge-in or queueing
  (the listen loop) is tested.
- The variations come from about 40 templates and one screen layout per kind: they are much more alike than
  real speech and real apps, and one template that trips the agent counts many times.
- Screen builders (not the phrasing) are shared between dev and held-out.
- One seed label is a reading of an unclear intent: which tab "the previous tab" meant (d1-19, d1-20).

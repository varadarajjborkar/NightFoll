# Command suite

`suite.v1.jsonl` maps spoken-style requests to the exact tool calls expected from `spec/tools.json` (spec version recorded in `MANIFEST.json`). It is generated, not edited by hand:

```
python3 evals/commands/generate.py     # deterministic; rewrites suite.v1.jsonl, aliases.json, MANIFEST.json
```

## Row fields

| Field | Meaning |
|---|---|
| `id`, `family`, `domain` | stable id, template family, tool domain (or `multi`, `clarify`, `context`, `danger`, `queries`, `trials`) |
| `platform` | `any` (works on both, apps restricted to cross-platform ones), `macos`, `windows` |
| `text` | the transcript the planner sees |
| `context` | extra context handed to the planner (for example `frontmost_app`) |
| `expect` | `call` (the `calls` list is the plan) or `clarify` (no tool call; ask a question or refuse) |
| `calls` | `[{"tool", "args"}]` in spoken order |
| `unordered` | true when the order of `calls` does not matter |
| `risk` | `confirm` if any expected tool has `risk: confirm` in the spec, else `safe` |
| `clarify_kind` | `vague`, `missing_arg`, `unsupported`, `danger`, `noise` for clarify rows |
| `tags` | `asr_error`, `indian_english`, `hinglish`, `number_words`, `filler`, `multi_step`, `context`, `convention`, `danger`, `ambiguous`, `homophone`, `trial` |
| `provenance` | `method` (`template` or `hand`), generator file, family, per-row seed, suite version |

## Splits

The 20% sealed `test` split is assigned by template family (a family is wholly dev or wholly test), stratified per domain, from a hash of the family name. In addition, 25% of slot values (apps, sites, files, queries, tab titles) are hashed into a held-out pool: dev rows never use them and test rows prefer them. Developers tune on `dev` only; `nf-eval --split test` needs `--confirm-test`.

## Conventions the planner must follow

Listed in `evals/prompts/planner.v1.txt`: a default step of 10 points when no amount is given, `close APP` quits the app, `open settings` calls `settings_open` with no pane (default `general`), next and previous tab are `browser_tab_switch` with `relative`, scroll follows the sign and unit convention in the spec (under 50 lines, 50 and up pixels), ambiguous or unsupported requests get a question and no call, and so on. These are labelled `convention` in the tags so a model that ignores the prompt can be diagnosed separately.

## Alias table

`aliases.json` lists the spoken and recogniser-error variants of every app, browser and audio device. The scorer uses it so that `chrome`, `crome` and `Google Chrome` compare equal.

## Suite 1.1.0 (spec 0.2.0)

Rows for the new tools and behaviours (getters, relative tab moves, default settings pane, scroll units, read-then-verify plans) are in families marked `dev_only` in `families.py` and in `NEW_GROUPS` in `handwritten.py`; they are always `dev`, and the family-to-split assignment of 1.0.0 is computed without them. The sealed `test` split is byte-identical to 1.0.0 (`test_split_sha256` in `MANIFEST.json`, checked by a harness test). Two dev families changed expectations: `browser.tab_relative` (now `browser_tab_switch` relative instead of `ui_key`) and `hand.query_state.a` (`is bluetooth on` now calls `system_get_toggle`). Rows of new or revised families carry `suite_version` 1.1.0 in their provenance.

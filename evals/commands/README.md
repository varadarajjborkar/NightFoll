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

## Suite 1.2.0 (spec 0.3.0)

123 dev-only rows for the pointer tools: hover (`ui_move`, with and without `hold_ms`), drags (slider, file to folder through refs, select a text range, window edge resize, canvas strokes with `path`, right and middle button, modifiers, `hold_ms` and `duration_ms`), modifier clicks (command or ctrl click to open in a new tab, shift click, alt click, combinations), long presses, `ui_scroll` at a point, `ui_key` holds, shift-click and ctrl-click ranges, plus 16 hand-written rows (Indian English, clarify cases such as "drag it over there"). Families are marked `dev_only="1.2.0"` in `families.py` and in `NEW_GROUPS` of `handwritten.py` (the 1.1.0 families keep `suite_version` 1.1.0). The sealed `test` split is unchanged (same 206 rows, same `test_split_sha256`), so the test share of the whole suite drops from 19% to 17%.

Rows that depend on screen elements carry the element list in `context["ui_tree"]` and expect refs from it; the other rows spell the coordinates in the request. They are tagged `pointer`. The conventions they assume are in `evals/prompts/planner.v2.txt` (the v1 prompt is unchanged because other runs still use it), so run them with:

```
nf-eval --base-url ... --split dev --tag pointer --prompt evals/prompts/planner.v2.txt
```

Scoring: `modifiers` compare as a set (`command` is `cmd`, `option` is `alt`, `super` is `win`), `path` points compare with integer-normalised coordinates, and the default `duration_ms` and `button` are dropped.

## Suite 1.3.0 (understanding layer)

60 dev-only rows in the hand-written family `hand.understanding` (the 1.0.0 to 1.2.0 rows are byte-identical and the sealed test split is unchanged). They test what the instant path must understand or hand to the planner: spoken and written web addresses ("open github dot com", "w w w dot python dot org", "g i t h u b dot com", `https colon slash slash ...`), brand to site ("open flipkart"), words that are neither an app nor a site (tag `abstain`: the instant path must not answer them alone), a website request that nothing resolves (becomes a DuckDuckGo first-result search, `https://duckduckgo.com/?q=%5C<query>`, a convention the v2 planner prompt does not know yet), references resolved from live context ("hide the current app", "hide it", "again"), compound requests, and the instant commands (zoom, undo, back, find, page down, scroll amounts). Rows carry a mocked live context next to `frontmost_app`: `window_title`, `browser_url`, `tab_title`, `last_target` (`kind`, `name`, `age_s`) and `last_call` (`tool`, `args`, `age_s`). The row `context` reaches the planner as JSON like the other keys.

## Suite 1.4.0 (spec 0.3.0)

Hand group `hand.input` (37 dev rows, always dev): press a chord, hold a key, type literal text, open the known user folders (Downloads, Documents, Desktop, Pictures, Music, Movies on macOS or Videos on Windows), scroll with a bare number, a point or to the ends of the page, plus near neighbours tagged `abstain` that the instant path must hand to the planner ("type my password", "press play", "open the secret folder"). No existing row changed; the sealed `test` split is byte-identical (`test_split_sha256` unchanged). The planner prompt `evals/prompts/planner.v3.txt` adds the DuckDuckGo first-result convention, the `now` context rule and the explicit ask-do-not-act rule; v1 and v2 are untouched.

## Suite 1.5.0 (spec 0.3.2)

Hand group `hand.macos_gui` (40 macOS-only dev rows, always dev): Control Center by every name users have for it ("command center", "control centre", "quick settings"), close, tile toggles, status items (`menubar_click`), front-app menus (`menu_select`, `menu_list`) and System Settings panes from the knowledge file `spec/os_terms/macos_gui.json`, plus two near neighbours tagged `abstain`. The sealed `test` split is byte-identical.

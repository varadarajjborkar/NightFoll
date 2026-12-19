# Data card: context-block planner rows

Training rows that teach the planner to read the machine-context block (`open apps`, `tabs of`, `references`,
`earlier requests`, `installed`, `open offer`) built by `nf-context`, and to leave it alone when it carries nothing.
Written by `build.py` (this folder); the data itself lives in `~/nightfoll-data/datasets/context_block/` (not in git).
`counts.json` and `sample_60.jsonl` here are the counts and a sample of the data produced with seed 0.

## How it is made

1. Sample a synthetic machine state: 1 to 6 running apps, 0 to 4 windows each, a front browser with 0 to 8 tabs
   (titles and hosts from a pool of 25 pages), 1 or 2 displays, some apps with two instances, an installed list with 0 to 2
   added and 0 to 2 removed apps; 18 percent Windows app names. One request per state.
2. Pick a request family (table below) and write the request text from templates (fillers like "please" or "can you", spoken
   or written app names, lower case or as typed).
3. Render with the production code: `agent/crates/nightfoll-agent/examples/context_render.rs` calls `nf_context::render`,
   `nf_context::resolve_refs` and `nf_planner::build_user_message`, so the user turn has the exact layout the agent sends
   (`[context]`, `frontmost`, `now:`, the block, `recent:`, `[request]`). History turns are replayed through `Memory::observe`
   and `Memory::record`, so `earlier requests`, `touched` and the "tab I had before" reference come from the same code path.
4. Targets. Reference requests (the other window or tab, ordinals, the tab or app from before, the other one after a window
   focus) take the host resolver's own answer: its `action` when exactly one thing fits, a one-line question when it says
   several do (candidates listed from the state). A row is dropped when the resolver disagrees with the family (counts
   below). Everything else comes from the tool contract (`spec/tools.json`, every call validated): named windows and tabs
   (tab calls use the `index` the block lists), named apps, "again", missing apps, plain commands. No teacher model, no API.
5. Plain requests: 2998 rows from the planner templates in `ml/train/nf_train/nf_commands.py` (with `--plain-from ml/train`;
   a 12-line built-in set otherwise), each rendered against a random state. Where the request gives the gate nothing to show
   (volume, brightness, mute) the block is empty (`plain-empty`), so the adapter learns not to expect it; otherwise the block is
   there and the target is unchanged (`plain-block`).
6. The hide-unlisted gate is on (`context.hide_unlisted`, prompt v5): a request that names an app which is not running as the
   target of an app verb is rendered without the `open apps` and `displays` lines (`hide_apps` is true on those rows), and the
   target acts (`app_quit`, `app_open`) instead of saying the app is not running. Build with `--no-hide` for the prompt v4 form.

## Splits and seals

- Split by state: a state goes to the sealed test when the first 32 bits of its hash are divisible by 5 (20 percent). A state
  never appears on both sides (`state_overlap_train_test` is 0). Of the other states about 3 percent are `val`.
- The 43 rows of `evals/context/rows.jsonl` are sealed as rows: no train or val row has a request whose normalised text equals
  one of their requests or history requests (137 candidates dropped for this;
  `sealed_43_text_overlap_in_train_val` is 0). `sealed_rows43.jsonl` is a copy for the eval. Score them with
  `evals/context/run_context.py --arm B3` on the adapter (they need the agent's own memory replay, so they are not pre-rendered).
- Caveat: states share a vocabulary (app names, page titles), so the test measures new combinations, not new vocabulary.

## Row format

The planner row of `ml/train` (`id, source, category, platform, context, messages, tools, target, split`): `messages` is one
user turn holding the whole agent message; `target` is `{"kind": "calls", "calls": [{"name", "arguments"}]}`,
`{"kind": "clarify", "text"}` or `{"kind": "no_tool", "text"}`. Extra fields for slicing and audit: `family`, `request`, `block`,
`block_tokens`, `hide_apps`, `state_id`, `system_prompt_version` (5). Train with the NightFoll system prompt of that version
(`nf-planner` `system_prompt(5)`, which describes the block lines), not the generic one in `prompts.py`; this is the train and
serve format gap already noted in the ml-train progress file.

## Counts (seed 0, `--n-states 6500 --n-plain 3000`)

Rows 9177: train 7127, val 204, sealed test 1846 (1846 held-out states).
Targets: 6955 calls, 1448 clarify, 774 no_tool.
Block present on 7584 rows, empty on 1593; `open apps` hidden on 908.
Block size when present: mean 87.1 tokens, max 225 (estimate at 3.4 characters per token; budget 600).
Dropped (resolver disagreed with the family, or sealed text): {"dropped:resolver_not_ambiguous:instance": 10, "dropped:resolver_not_unique:tab-before": 95, "dropped:resolver_not_unique:win-ordinal": 29, "dropped:resolver_not_unique:win-other-unique": 52, "dropped:sealed_text": 137}.

| Family | Train | Val | Sealed test (held-out states) |
|---|---:|---:|---:|
| again | 169 | 3 | 40 |
| app-before | 139 | 1 | 32 |
| app-listed | 220 | 13 | 48 |
| app-unlisted | 367 | 12 | 91 |
| count | 156 | 2 | 47 |
| file-just-used | 50 | 0 | 11 |
| instance | 227 | 5 | 59 |
| missing-app | 127 | 6 | 43 |
| missing-offer | 175 | 4 | 51 |
| new-app | 63 | 0 | 11 |
| plain-block | 1281 | 37 | 323 |
| plain-empty | 1032 | 37 | 288 |
| tab-all-others | 66 | 3 | 22 |
| tab-before | 226 | 6 | 52 |
| tab-info | 161 | 4 | 40 |
| tab-ordinal | 334 | 10 | 87 |
| tab-other-ambiguous | 297 | 9 | 82 |
| tab-other-unique | 126 | 5 | 24 |
| tab-title | 322 | 9 | 88 |
| win-app-front | 103 | 1 | 33 |
| win-follow | 202 | 5 | 52 |
| win-ordinal | 301 | 9 | 72 |
| win-other-ambiguous | 230 | 8 | 59 |
| win-other-unique | 469 | 11 | 121 |
| win-title | 284 | 4 | 70 |

## Limits

- Synthetic states are tidier than a real desktop: no Spaces, tab lists cover the front browser window only, window titles come from a small pool.
- Requests are templates, so phrasing is narrower than speech; mix with the paraphrase step of ml-train if wanted.
- The planner does not see the host-made missing-app message at run time (the host answers it); the `missing-*` rows cover the cases where the planner is asked anyway.
- Nothing was read from a real machine: states are made up and rendered by the pure logic of `nf-context`.

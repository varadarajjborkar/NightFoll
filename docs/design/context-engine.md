# Design: long-horizon context engine (phase 1)

Source: `reports/Context engine for NightFoll.md` (outside the repo, 2026-12-20). Code: `agent/crates/nf-history`. Off by default (`[history] enabled = false`).

## What it does

The planner has a 16k window and a fixed tool prompt of about 6.1k tokens. It does not lack room; it lacks the right 200 tokens, and context that does not help makes the 4B model more cautious. So the engine keeps an on-device diary of what the user did, and adds at most two small blocks to the prompt:

- the trail: the last 3 windows and the last 4 requests, within 600 tokens, only for requests with a window, tab or reference word (the same gate nf-context uses) or a history cue;
- the baton card: one earlier task (goal, where it was left, up to 5 anchors, a one-line summary), within 300 tokens, only when a cue opens the history and one candidate clears the score threshold with a margin. A close second place becomes a question to the user (no planner call). Otherwise nothing is added.

Trail plus card never exceed 900 tokens. With the fixed 6.1k prompt, the perception block (cap 1.5k) and 1k of output, about 6k of the window stays free for the observe-act loop.

## What is stored (and what never is)

SQLite file `<data root>/context/history.db`. Per event: time, kind, canonical app name, window title (clipped to 80 characters), URL host and path (never the query, fragment, user info or port; opaque path segments such as share tokens are dropped; `store_url_paths = false` keeps the host only), document name, file path (if the platform adapter reports one; `store_paths = false` keeps the base name), the user's request text (clipped to 160 characters; any request that mentions a password, token, PIN and the like is stored as `[hidden]`; `store_requests = false` stores `[hidden]` for all). Never pixels, never typed text, never screen text beyond the window title. Password managers (`deny_apps`) and private or incognito windows are not recorded at all. Nothing leaves the device.

Tables: `event`, `episode` (goal, apps, resume state, status, open_loop, pending promise, counts, search text), `episode_entity` (app, site and doc entities with aliases), `link` (`interrupted_by`, `resumed_from`), and an FTS5 table over episode text.

## Episodes and the baton

Segmentation is rule based (`segment.rs`, `history.rs`). An event's affinity to the open episode is 3 for the same document or file, 2 for the same site, 1 for the same app or two shared title words, 0 otherwise; a different site or document in the same app is a topic change. The open episode continues while the gap is within `idle_gap_min` and affinity is at least 1. Otherwise it is set aside: `suspended` with `open_loop = true` when it was substantial (at least `substantial_min` minutes, 6 events, or a "later" promise), else `abandoned`. The stack of suspended open-loop episodes, newest first, is the baton stack. A later event with affinity 2 or more to a suspended or abandoned episode resumes it (a `resumed_from` link); sharing only the app does not. A visit elsewhere that lasts under `detour_secs` and returns is merged back into the episode it left (its entities are dropped, so a glance at Slack does not link research to Slack). A request that says "I'm done with this" marks the episode `done`; a request with "later", "I'll", "remind me" stores the request as the episode's pending promise.

## The gate (`cue.rs`, `retrieve.rs`)

1. Cue (words only, under 1 ms): a resume cue ("continue", "back to X", "where was I", "pick up", "left off"; not "go back", "back to the previous page"), a time cue ("this morning", "yesterday", "two hours ago", "earlier", computed in the user's time zone), or an unfilled slot ("open the paper", "send it to her": a generic noun right after a determiner, or a pronoun object). A request that names a web address or a file ("open apple.com", "open budget.xlsx") has no cue. "Open the Notes app" names an app and has no slot.
2. Candidates: the baton stack, resumable episodes, episodes overlapping the named time window, entity alias matches (SQL), FTS5 hits. The task the user was in when they went quiet counts as set aside.
3. Score, a linear sum capped at 1: 0.70 entity (a named app, site or document in the request; a kind word such as "paper" or "spreadsheet" matched to `arxiv`, `pdf`, `xlsx` and so on), 0.30 time overlap, 0.22 state (suspended with open loop 1, suspended 0.4, abandoned 0.2, done but named 0.4), 0.30 stack position for a resume cue (1/(1+0.5 rank)), 0.08 FTS rank, 0.03 began with a request, 0.35 the request echoes the episode's "later" promise. Weights are hand set on the dev eval set and should be fitted on real logs.
4. A candidate with no structural link (no named entity, no time overlap, no pending echo, no stack position for a resume cue) is dropped, so a shared word alone never links two episodes. A time cue drops episodes outside the window. An abandoned episode is only reachable through a time cue. A done episode is only reachable by name.
5. Decision: best score at least `baton_threshold` (0.5) else nothing; if the second is within 20 percent of the threshold and either closer than `baton_margin` (0.12) or equally matched on everything the request named (the evidence apart from recency differs by under the margin), the host asks "Do you mean A or B?" and remembers the two for three minutes, so "the first one" or "the arxiv one" picks it.

The apple case: "I ate an apple, please open Chrome" is stored as a request of an episode; "open apple.com" has no cue (a named target), so no lookup runs; "open the apple support page" has no cue either; even a forced lookup finds no entity, time or stack link.

## Wiring (`nightfoll-agent`, `src/agent/history.rs`)

Behind `[history] enabled` only. On the first plan of a request the agent records the front app, window or tab title and URL, asks the engine for the trail and baton, and appends the text after the machine context block and before the `[screen]` block. A question replaces the planner call (route `Reply`). After each request the agent records where the user ended up and the request text with a short outcome. "Clear my history" and "forget the last hour" are handled in `pre_route` (they are never recorded). `nightfoll-agent history stats|clear|prune|forget-last N` works on the file directly, even when history is off. `RequestReport.history` carries counts and the decision, never titles or request text. The planner adapter has not been trained on the new blocks; training data is phase 3 of the report.

## Evaluation (`evals/context/`)

`gen_history.py` writes `history_cases.jsonl` (56 dev cases) and `history_sealed.jsonl` (15 cases written after the weights were first set). A case is a synthetic stream with ground-truth episode labels the engine never sees, one request, and the expected decision. Dev covers "continue that" at gaps of 30 minutes, 2, 5 and 24 hours with 0, 5, 20 and 50 intervening visits, two Chrome tasks, named and kind references, time cues, pending promises, done tasks, a secret in a request, and 23 traps (apple, lexical overlap, fully specified targets, chit-chat names, plain commands). Run: `cargo run --release -p nf-history --example history_eval -- ../evals/context/history_cases.jsonl --ablations`, and `cargo test -p nf-history` enforces floors (no false injection, recall at least 95 percent dev and 85 percent sealed, card at most 300 tokens, block at most 900). Results and caveats are in the project notes.

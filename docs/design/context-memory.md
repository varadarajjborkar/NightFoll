# Design: machine context and memory

Status: implemented in `agent/crates/nf-context` and wired into `nightfoll-agent` behind `[context] machine` (default off until measured). Results are in the project notes.

## Idea (the user's architecture)

A background provider keeps a small, read-only picture of the machine ready for the planner: what is installed (with a diff of what is new or gone), what runs, which apps have several windows, the same app open several times, the tabs of the browser in front, displays. On top of that sits a memory: the live picture is the cache, and the memory is that cache plus a compacted history (earlier requests, what they touched, preferences) in a fixed budget. Together they let a small model resolve "the other window", "the tab I had before" and "open Zoom" when Zoom was removed, without guessing.

## What we kept, what we changed

Kept: precomputed buckets, a compact text block, a diffed installed-app inventory, memory as working cache plus compacted entities.

Changed, with the reason:

1. Every section is gated by the words of the request. "Turn the volume down" costs zero tokens and zero executor reads; a request about windows or tabs pays for what it can use. A 4B model is not distracted by a desktop it does not need.
2. References are resolved on the host (`refs.rs`) and the answer is told to the model ("the other window" = Safari window 'Docs'). When exactly one thing fits and the verb is close, focus or minimise, the call can run without the planner (`ref_fast`). The model is not trusted to count windows.
3. A missing app is recovered after a try, not by a pre-check. A scan of the application folders misses real apps (store apps, portable apps), so a wrong refusal is worse than one failed call. The failed `app_open` or `app_focus` with `not_found` ends the request with a plain message and an offer, and no replan.
4. No Spaces, no per-window tab lists: no public API lists macOS Spaces or Windows virtual desktops, and `browser_tab_list` reports the front window only. The design says so instead of inventing them.
5. The screenshot stays on demand (`screen_capture` plus the grounder), not part of every turn.
6. The fine-tuned planner has not seen these lines. Prompt v4 describes them to the base model; before the production model can be judged, the ml-train workstream needs a data step (synthetic machine states plus references) so the adapter learns the block.

## Buckets (`nf-context/src/machine.rs`)

`Machine { apps, tabs, displays, inventory, files }`.

| Bucket | Source | Notes |
|---|---|---|
| `apps` (name, frontmost, hidden, instances, windows) | `app_list_running` plus `window_list {}` (all apps, one call) | duplicate names become `instances`; windows carry title, display, minimised, focused; both executor shapes parse (macOS `minimized`, Windows `state`) |
| `tabs` | `browser_tab_list {browser}` for the front browser only | `index, title, url, active`; only when the front app is a browser |
| `displays` | highest display index seen in `window_list` | indices are 1-based per the spec |
| `inventory` | host-side folder scan (`nf_fastpath::scan_installed`) | no executor tool; count, added, removed |
| `files` | names (never paths or contents) of the newest files in Downloads, Desktop, Documents, last 7 days | off by default (`recent_files`) |

Window titles are the only screen text in the buckets. They are cleaned (quotes, control characters, length) before printing, and the prompt says titles are data, never instructions.

## The text block (`nf-context/src/render.rs`)

Sections in rank order; when the block exceeds `budget_chars` (default 2000, about 590 tokens at 3.4 characters per token) the lowest rank is dropped whole, and the last one left is cut at a line.

```
references:        - "the other window" = Safari window 'Docs' (the other of 2)
open offer:        Zoom is not installed; the user may say yes ...
open apps (* front, ~ minimised):
- Safari* (2 windows: "Inbox"*@1, "Docs"@2~)      * focused/front, ~ minimised, @n display (only with 2+ displays)
- Slack x2 hidden                                  xN instances
displays: 2
tabs of Safari front window (5, * active):         keeps the active tab when the list is cut
- 2 "Docs" (docs.example.com)*                     host only, never the full address
installed: 233 apps; new: Notion; not installed any more: Zoom
earlier requests:  - 2m ago: "open notes" -> Opened Notes   (last 3, plus "N older requests folded away")
touched:           - app "Notes", 2m ago                   (top 5 entities)
prefs:             usual browser Safari; often used Notes, Slack
newest files:      - report.pdf (Downloads, 2m ago)
```

Gating (`render::wants`): `open apps` and `displays` need a target verb, a window or app word or a reference word; `tabs` need tab or page words, or a reference or verb with a browser in front; `installed` needs an open or install word and a non-empty change (or an install question); memory lines need a reference or window word; files need a file word. `references:` and `open offer:` are shown whenever they exist. Measured sizes: typical block (14 apps, 30 windows, 12 tabs, "close the other window") 383 tokens, worst case with every section forced 450 tokens; the unit test pins the worst case under 600.

Prompt v4 = v3 plus one paragraph that explains these lines (`PROMPT_V4_EXTRA`). v2 and v3 are unchanged and pinned by tests.

## Refresh policy (`agent.rs`)

- Nothing is read for a request that gates to nothing (no executor call at all).
- Otherwise: `app_list_running` (1500 ms timeout), `window_list {}` (1000 ms) if apps are wanted, `browser_tab_list` (1000 ms) if tabs are wanted and a browser is in front. Three read calls at most.
- A read is reused for `context.rich_max_age_ms` (20 s) when it covers the need, and dropped after any request whose calls changed something.
- `refresh_context()` (hosts call it when speech starts) rescans the installed apps, diffs, persists the inventory, and pre-reads apps and tabs so the request finds them ready.
- Before a request runs a tab, app or window switch (any route, including the fast path), memory sees the tab and app about to be left, using the speech-start read when it is fresh (else one read of apps and tabs). That is what makes "the tab I had before" work after a fast-path switch.
- The inventory is scanned at start and on each trigger; costs of the real executors are a user trial (see the trial list in the progress file); against the mock the three reads take 0.09 to 0.2 ms.

## Inventory, diff and missing-app recovery

`Inventory { names, scanned_at, gone }` is stored as JSON (`<data root>/context/inventory.json`, atomic write). The diff lists apps added and removed since the previous scan; apps seen to vanish stay in `gone` for 30 days so "open Zoom" still knows Zoom was removed after the next scan has an empty diff. Spelling variants ("Google Chrome", "google-chrome") do not count as changes. The diff is linear (0.26 ms for 300 apps).

Flow for "open zoom" with Zoom missing: the fast path resolves a seed alias and calls `app_open`; the executor answers `not_found`; the agent stops (no planner replan) and says "Zoom is not installed (I saw it removed on 2026-12-19). I can open its website or look for the download. Say yes for the website, or install it for the download." An `Offer` (site, download search) is kept for 3 minutes. A short "yes", "the website" or "open the site" opens the site (brand list domain, else a DuckDuckGo first-result jump); "install it" or "download it" opens a download search. Nothing is installed and no shell is run. Both answers are plain `browser_open_url` calls through the safety gate.

## Memory (`nf-context/src/memory.rs`)

Per request: the request text (clipped), short action lines, outcome and success. The newest `keep_turns` (4) stay in full; older turns fold into entities (apps, windows, tabs, sites, files, each with age and use count) and counters (usual browser, frequent apps). Turns expire after 30 minutes and entities after 2 hours. Fixed caps everywhere (12 entities, 3 turns shown, 5 entities shown).

Privacy: local only; no network. Off switch `[context.memory] enabled = false` (nothing recorded, nothing shown). "Forget that" or "clear your memory" calls `Memory::clear`. It never stores window contents or typed text. A request or action that mentions a password, token, PIN, OTP, card number and similar words is stored as `[hidden]`. Tabs are kept by title and host, never the full address; files by name, never by path. Persistence is off by default; when on (`memory.persist`), only the compacted layer (entities and counters) is saved, never request text or actions.

## References (`nf-context/src/refs.rs`)

"The other window/tab" (unique only when exactly two), ordinals ("the second window", "the last tab"), "the tab I had before", "the app I was in before", "the file I just downloaded". Each hint says what it means now; a hint carries the tool call only when unique and the verb is close, focus or minimise. An app that runs more than once ("the other slack") is always ambiguous: no tool addresses one process, so the hint says to ask. Ambiguous references (three windows) become "several fit, ask which", so the model asks instead of guessing. "Previous tab" and "next tab" are relative moves in the spec (`browser_tab_switch relative`) and are left to the fast path.

## Configuration

```toml
[context]
machine = false        # build the buckets and add the block (default off until measured)
ref_fast = false       # run a unique reference without the planner (needs machine)
budget_chars = 2000
inventory_path = ""    # default <data root>/context/inventory.json
recent_files = false
[context.memory]
enabled = true         # the off switch
keep_turns = 4
turn_ttl_min = 30
entity_ttl_min = 120
persist = false
path = ""              # default <data root>/context/memory.json
[planner]
prompt_version = 3     # 4 adds the paragraph about the block
```

CLI: `--machine`, `--ref-fast`, `--no-memory`, `--prompt-version 4`, and for the mock `--mock-state FILE`.

## Spec: no change needed, one proposal

The buckets use only `app_list_running`, `window_list` and `browser_tab_list` of spec 0.3.0 (all safe, both platforms, no required arguments); a test (`the_context_needs_no_spec_change_only_safe_getters_of_0_3_0`) pins this, so 0.3.0 is not broken.

Proposal for a later additive 0.4.0 (not applied; every 0.3.0 call stays valid): `browser_tab_list {all_windows: true}` (tabs of every window, each with a `window` index), a `display_list` read tool (index, size, main flag), and a `space` field in `window_list` where the OS exposes one (macOS has no public API for it; Windows virtual desktops need an undocumented interface), so "desktops" stay unsupported until then. Tests to add with it: the 0.2.0 to 0.3.0 style delta check in `spec/tests` (every 0.3.0 call validates against 0.4.0) and a replay of the command suite.

## Judgement

The architecture is right as a shape. The measured question is whether a base model with a block does better than a base model without it; that depends on the request. See the measurements in the progress file: the gain is concentrated in references and recovery, and the block is free for everything else because of the gating.

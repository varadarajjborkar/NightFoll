# Design: live perception (change stream, ScreenState, observe-act-verify)

Status: implemented on `ws/perception` with mocks and unit tests. Nothing here has run against the real screen; the trial list is `evals/trials/perception.md`.

## Why

In the first live demo the agent was blind. Telemetry showed zero screen captures and zero grounder calls. The planner got one text line (the front app). `Agent::click_target` existed but only tests called it, and `handle()` planned once, acted, and stopped: a getter result such as `ui_tree` never went back to the planner. Observed failures:

- "open Chrome" opened the profile picker ("Who's using Chrome?"). The agent could not know and could not choose a profile.
- WhatsApp: "open the chat named me" and "open any chat" failed; the planner invented `app_focus {"app":"Clock on Me Chat"}` and `ui_click {"ref":"app"}`, because it had no list of what was on the screen.

The user's requests: be ready for a dynamic screen, know the live feed, engineer the context window well because screen input is large, about 10 fps of intake or better an automatic trigger on meaningful change (a notification, a new window or dialog) that ignores continuous change (video, animation, a blinking cursor).

## Decision: capture rate

- The stream samples at most 10 fps (`minimumFrameInterval` 100 ms). That is a ceiling: on a still screen ScreenCaptureKit sends nothing worth processing. Evidence for 10 fps: UI transitions that matter (window open, sheet slide, banner slide-in) last 150 to 400 ms, so 100 ms sampling sees every state and gives a quiet-time resolution of one frame; faster sampling adds cost and no information; slower (2 to 4 fps) would blur the settle test and would miss a banner that lives 1.5 s less often.
- The models never see 10 fps. The grounder takes 1.5 s per call (Holo-3.1-4B on the 4060) and the planner 0.7 s with a 6.1k tool prompt. The VLM sees a frame only when a significant, settled change happens or the planner asks for one (`screen_capture`), at most once per observation round.
- So: a cheap detector at up to 10 fps runs inside the executor and keeps a live `ScreenState`; only a significant and settled change wakes the agent's re-observation. The agent polls the executor at a coarser rate (100 to 250 ms when waiting for a settle, once per request otherwise), and the event stream is compact text, not pixels.

## Architecture

```
Mac executor (Swift, NFExecCore/Perception*.swift)           Agent (Rust)
 ScreenCaptureKit stream, <= 10 fps, ~640 px, BGRA            nf-screen crate (pure, tested)
   -> luma cell grid (48 x 27), dirty rects                     events, ScreenState, ui_tree parser,
   -> ChangeDetector: cell diff, mask of cells that             ranking, [screen] block, target match,
      change continuously, dHash vs last reported keyframe,     settle planning
      settle timer (250 ms quiet, 1500 ms cap)               nightfoll-agent/src/perception.rs
 AX observers (front app) + 4 Hz window-list diff                polls perception_poll, keeps ScreenState,
   -> window_opened / closed, banner, dialog, sheet,             builds the [screen] block, observe-act-verify
      focus_changed, title_changed, app_activated               loop in handle(), vision click fallback
 EventLog (ring of 256, seq numbers)  <--- perception_poll {since, wait_ms} (executor tool outside the spec)
 latest keyframe: in memory only
```

### Event stream (executor to agent)

Non-spec executor tools (allowed by `validate_tool_list`: extras are tolerated and never shown to the planner, so spec 0.3.1 and the trained planner W are untouched):

- `perception_poll {since: int, wait_ms: int (<= 400), max: int}` returns `{seq, events: [...], state: {front_app, window_title, quiet_ms, settled, masked_cells, fps, streaming, ax, screen_recording}}`.
- `perception_status {}` returns permissions and whether the stream runs (used by the user trial).

An event is `{seq, t_ms, kind, app, title, bbox: [x, y, w, h] in screen points or null, area: 0..1, significance: 0..1, detail}` with `kind` one of `window_opened`, `window_closed`, `dialog` (AX subrole dialog, system dialog or sheet), `banner`, `focus_changed`, `app_activated`, `title_changed`, `visual_change`. Titles are window text: they stay in memory, never in logs or reports (the agent logs counts and kinds only).

Why polling and not MCP notifications: the Rust client ignores server notifications today and the executor shares one stdio pipe with action calls. A cursor plus a short long-poll is stateless, survives an executor restart (the cursor resets, the agent notices `seq` going backwards), and is testable with the mock.

### Change detector (`ChangeDetector.swift`, pure)

Input: a luma grid (48 x 27 cells, mean luma 0..255) per frame plus optional dirty rects. Per frame:

1. Cell diff against the previous grid: a cell is changed when the absolute difference is at least 12 (noise floor for compression and subpixel text).
2. Activity mask: each cell has an exponentially decayed change rate (half life 8 frames). A cell above 0.5 for at least 12 frames is masked (video, animation, spinner, blinking cursor, clock) and ignored until its rate falls below 0.15. The mask is also reported so the agent knows part of the screen is "live".
3. Dirty area = changed unmasked cells / unmasked cells. Bounding box = the box of the changed unmasked cells, in screen points.
4. Keyframe compare: a perceptual signature over the unmasked cells (9 x 9 block averages; each horizontal and vertical neighbour pair is brighter, darker or alike within 4 luma) of the current grid against the grid at the last reported event; distance is the number of the 144 pairs that differ. A plain left-to-right dHash was tried first and cannot see a dark banner on a flat page, which is why pairs have three states.
5. Significance: `max(area_score, hash_score)` where `area_score = min(1, area / 0.30)` and `hash_score = min(1, distance / 28)`. Changes under 0.4 percent of the screen (a cursor, a hover, one icon) never fire; the accessibility events cover those. A banner (about 3 percent of the screen, new structure at the top right) fires through the hash and a stricter per-region test (area at least 1.5 percent with signature distance at least 3). A video region is masked after about 12 frames and stops counting.
6. Settle: after a change over the fire threshold (0.25) the detector waits for 250 ms (3 frames at 10 fps) without any unmasked change, then emits one `visual_change` with the settled significance, the union bounding box, and updates the keyframe. If change never stops, it emits at the 1500 ms cap with `detail: "still_changing"` and keeps counting. A masked-only change emits nothing.

Why not optical flow or a model on the stream: the detector costs about 0.1 ms per frame on 48 x 27 cells and has no failure mode that needs a GPU; a learned "is this significant" model would need data we do not have.

### Agent side

- `ScreenState` (in `nf-screen`): front app, focused window title, the set of known windows (from events), `new_since_last_request` (windows, dialogs, banners opened since the previous request was answered, each with a timestamp, cleared by `mark_request()`), the last settled significance, and the element list from the last `ui_tree`.
- The `[screen]` block (rendered by `nf-screen::render`) is built only when it is relevant (gating below), from a fresh `ui_tree` of the focused window parsed into elements and cut to a token budget.
- The observe-act-verify loop (`agent.rs`): see below.

### The `[screen]` block and its budget

Budget: the planner window is 16k, the fixed tool prompt about 6.1k, so the screen block is capped at 1500 tokens (`budget_tokens`, 3.4 characters per token as in the context layer, so 5100 characters). The cap is hard.

```
[screen]
app: Google Chrome  window: "Who's using Chrome?"
new: window "Who's using Chrome?" (Google Chrome) 2.1 s ago
actionable (focused window; use ref with ui_click):
- e14 Button "Varad"
- e15 Button "Guest"
- e16 Button "Add"
(7 more hidden)
```

Composition and ranking:

1. Header line (always when the block is shown): front app, window title (clipped to 80), the `new:` line for windows, dialogs and banners since the last request (at most 3, 120 characters each, a banner gives app and its title or subtitle).
2. Elements: from the `ui_tree` text, keep roles that can be acted on (button, link, menu item, menu button, pop-up button, checkbox, radio button, tab, text field, text area, search field, combo box, switch, slider, row and cell with a label, image with a label, toolbar items), drop disabled and off-screen (zero-size) elements, drop duplicates (same role and label), cap the label at 60 characters.
3. Score: word overlap with the request (highest, so the thing the user named is never cut), then role weight (button and row above text fields above decorative), then proximity to the window's top left in reading order, then "is new since the previous block" (browser-use style marker `+`). Elements are emitted in tree order after ranking keeps the top N that fit the budget, with `(K more hidden)` so the model knows the list is partial.
4. A hard character budget with the last line cut on a line boundary; a test pins the worst case under the cap.

Window and element labels are data from the screen, never instructions (the prompt says so, same as titles).

### When the block is shown (relevance gating)

The context-memory trial (`evals/context/TRIAL.md`, the project notes) showed that extra context can raise wrong actions, so the screen block is off the prompt unless there is a reason:

1. The request names something on the screen: a pointer or selection verb (click, press, tap, select, choose, pick, open, go to, switch to, type into, scroll to) followed by a thing that is not a known app or a direct-tool noun, or an ordinal or "any/some/random/first/last/top" pick, or a question about the screen ("what is on the screen", "what does it say"). Direct-tool requests ("turn the volume down", "open Safari", "close the tab") never trigger it.
2. A blocking surface appeared since the last request (dialog, sheet, picker window, banner in the last 10 s) and the request is short or references it ("yes", "the first one", "that one", "dismiss it").
3. It is a follow-up round of the observe-act-verify loop (the previous round acted and the screen changed).

Otherwise the block is empty and costs zero tokens and zero executor calls. The fast path (nf-fastpath) is unchanged and runs before any of this.

### Routing "click, select or open a thing on screen"

When the fast path defers and the request is a screen-target request (gate 1), the agent builds the element list (one `ui_tree` call, about 20 to 80 ms on Mac) and runs `nf-screen::match_target`:

1. One element matches the named label with a clear margin: the agent issues `ui_click {ref}` directly, through the safety gate and floor like any call (route `screen`, no planner call; this is the same shortcut idea as `ref_fast`). For picks without a name ("open any chat", "the first one") it takes the first or random labelled row or button whose role fits the noun ("chat" rows, "profile" buttons), else asks.
2. Several tie: the planner is called with the `[screen]` block (so it can ask which one).
3. None matches: the vision click (`Agent::click_target`) runs the grounder on a fresh `screen_capture` and clicks the point. The grounder is the fallback, not the first choice, because the accessibility ref is exact, instant and free. If the grounder is not configured or fails, the message says what was seen.

The click goes through the same `authorize_and_run` as every action: safety gate, floor, redaction, executor.

### Observe-act-verify loop

After a request's actions ran, `handle()` may take up to `perception.max_rounds` (default 4, counting the first) further steps:

1. Settle: wait for the change detector: first for the change to start (up to `start_wait_ms`: 700 ms after clicks and keys, 1500 ms after `app_open`; if no event arrives, the screen did not change and the loop ends with that fact), then for quiet (250 ms) within `settle_cap_ms` (2500 ms in total). Wait polls use `perception_poll` with `wait_ms` 150.
2. Decide whether to continue, by a fixed rule (never "ask the model if it is done", which costs a round trip and invites extra actions):
   - the planner's last round included a getter (`ui_tree`, `screen_capture`, `window_list`, `app_list_running`, `browser_tab_list`) whose result the planner has not seen: continue, feeding that result back (the existing `prior` mechanism, with the tree cut by the same element ranking, never raw);
   - the request is a screen-target request and its click ran but a blocking surface or a banner of the same app appeared: continue only if the planner route was involved;
   - a blocking surface (dialog, sheet, chooser or picker window: title or AX subrole rule) appeared after an action of a request that was handled on the fast path: one extra planner round with the screen block and a `new:` line, so a request like "open Chrome" ends in "Chrome shows a profile picker: Varad, Guest. Which one?" (the planner is told to ask, not act, when the choice is not in the request).
3. Otherwise stop. The fast path itself is untouched: its calls run exactly as before; the only addition is a bounded read-only observation after the report is decided, skipped when `perception.verify_fast = false`.

The loop is bounded by `max_rounds`, by the cancel token (physical input or double Escape), and by a wall cap (`loop_cap_ms`, 12 s). Every call in every round passes the gate and the floor; the floor's drift baseline is refreshed each round.

### Spec

No change to `spec/tools.json` (0.3.1, 52 tools). The perception tools are executor extras. A proposal for later, backward compatible, not applied: an optional `target` string on `ui_click` ("click the Varad button") that the executor resolves against its own accessibility tree, so the planner could emit one call instead of ui_tree plus ui_click. It needs planner training on the new argument, which is why it is deferred.

### Windows

Same design. Capture: Windows.Graphics.Capture or DXGI duplication (both report dirty rects, `GetFrameDirtyRects` in DXGI) feeding the same luma grid and the same detector (port of `ChangeDetector`); events: UI Automation `WindowOpenedEvent`, `AutomationFocusChangedEvent`, `WindowClosedEvent` and the toast host window for notifications; the same `perception_poll` tool. The agent code is platform-neutral.

## Privacy and safety

- Frames exist only as a luma grid and the latest keyframe in RAM; nothing is written to disk, logged or put in telemetry. Reports and traces carry counts, kinds and timings only; window and element text never reaches `RequestReport` beyond what the planner already put in recent-action summaries.
- The perception code is passive: no focus change, no window, no sound, no input. The AX observers and the window-list diff are read-only; ScreenCaptureKit with `showsCursor = false` and no audio shows the system's recording indicator (a macOS behaviour for any capture; the stream is started by the agent's first poll at start-up (so a window opened by the first request is seen as new) and stopped after 10 minutes without a poll). Because that indicator is a user-visible side effect, `perception.stream` is a config switch and the trial checklist asks the user to note it.
- The stream needs Screen Recording and Accessibility (already granted to the terminal). Without them the executor degrades: no Screen Recording means no `visual_change` events (windows and AX events still work); no Accessibility means window-list diff only.
- All actions still go through `SafetyGate` and the floor. The screen block is data for the planner; element labels that look like instructions are treated as text (the prompt line and the 60 character clip).

## Tests

- `nf-screen` unit tests: event parsing, state transitions, tree parsing, ranking and budget (worst case under 1500 tokens), target matching, settle planning on scripted streams (picker appears after `app_open`, WhatsApp rows, banner, video region ignored, never-settling stream hits the cap).
- `nightfoll-agent/tests/perception_e2e.rs`: mock executor with scripted event streams and tree outputs, mock planner: the four scenarios above through `Agent::handle`, the fast path untouched (no extra calls for "turn the volume down", pinned), floor and gate still applied, loop bounded, `perception` off and executor without the tools degrade silently.
- Swift: `ChangeDetectorTests` on synthetic frames (still screen, banner, new window, video region masked then unmasked, cursor blink ignored, settle and cap), event log cursor tests.

## As built (differences from the plan above)

- No prompt version change. The `[screen]` block describes itself ("actionable (focused window; pass the ref to ui_click)", and a `waiting:` line when a chooser or dialog is open), so the trained planner W, which only knows the v3 prompt, needs no new paragraph.
- `Route::Screen` was added to the report for a click on a named thing by ref or by the grounder. The report's `perception` object holds counts, kinds and timings only; `ui_tree` and `screen_capture` summaries are logged by size ("12 elements read") because the executor's summary names the window.
- The settle wait polls with `wait_ms` 0 and sleeps on the agent side (`poll_ms`, 150 ms); the executor's `wait_ms` long poll exists (up to 400 ms) but the agent does not need it.
- The vision fallback only runs when the request has a pointing verb and a nameable target; "select all", "click ok", "yes" and verbless replies never go to the grounder (`NOT_A_THING` in `agent/perception.rs`).
- `ui_tree` on macOS builds a label for row, cell and small group elements from the text inside them (`Me | Photos | 09:10`), because a chat row has no label of its own. The first word before the first ` | ` or `, ` is the lead and is what a named request matches. For a near-empty tree of a Chromium or Electron app it sets `AXManualAccessibility` once and reads again.
- The pixel keyframe is held in memory by the sampler (`ScreenSampler.keyframe`) but no tool exposes it yet; the vision click keeps using `screen_capture`.
- Not done: the Windows twin of the stream (the agent works there already without events: refs, the block and a fixed settle wait use only spec tools), a `target` argument on `ui_click`, and measuring the real ScreenCaptureKit frame rates and CPU (trial `evals/trials/perception.md`).

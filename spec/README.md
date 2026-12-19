# Tool spec

`tools.json` is the contract between the planner, the agent core and both executors (macOS Swift, Windows Rust). Each consumer embeds it at build time and a test fails when a copy drifts. Older versions stay in `versions/` for readers that pin one (the running training uses 0.2.0: `versions/tools.0.2.0.json`).

Tests: `python3 -m unittest discover -s spec/tests -v` (needs `jsonschema`).

## 0.3.1 (user decision 2026-12-19)

Compatible patch over 0.3.0 (`versions/tools.0.3.0.json`): only the `ui_key` risk rule changed, no schema change, no new tool. `cmd+q`, `command+q`, `ctrl+q`, `alt+f4`, `cmd+delete` and `cmd+backspace` no longer ask for confirmation (quit and move-to-Trash stay instant, as the typed tools are). `cmd+shift+delete` (empty Trash), force quit (`cmd+option+esc`), `ctrl+alt+delete`, `shift+delete`, `ctrl+shift+delete`, `cmd+opt+q` and `cmd+shift+q` still ask. A test compares the two files and fails on any other difference.

## 0.3.0 (52 tools)

Additive over 0.2.0: every 0.2.0 call is still valid and behaves the same (a test checks the schema delta against `versions/tools.0.2.0.json` and replays every call of the command suite).

| Change | Detail |
|---|---|
| new `ui_move` | `ref` or `x`,`y`; `hold_ms` (dwell for hover menus and tooltips); `modifiers` |
| new `ui_drag` | start `from_ref` or `from_x`,`from_y`; end `to_ref` or `to_x`,`to_y`; `path` (up to 200 waypoints); `button`; `modifiers`; `duration_ms` (default 400); `hold_ms` (press-and-hold before moving) |
| `ui_click` | `modifiers`, `hold_ms` (long press; needs `count` 1) |
| `ui_scroll` | `x`,`y` (the pointer moves there first) next to `ref` |
| `ui_key` | `hold_ms` (hold the chord, then release; no auto-repeat) |
| top level | `conventions` (coordinates, modifiers, holds, risk rules) and per tool `risk_rules` |

### Coordinates (documented once, reused everywhere)

Pointer arguments are in screen space, the space of the `@x,y,w,h` frames in `ui_tree` output.

- macOS: logical points, origin at the top-left of the main display, y downward, other displays continue beside it (negative values possible). Retina backing pixels are never used.
- Windows: physical pixels (the executor is per-monitor DPI aware), origin at the top-left of the virtual desktop, y downward.
- From a screenshot pixel `(px, py)`: `x = origin_x + px * screen_per_pixel`, `y = origin_y + py * screen_per_pixel`, with `origin_x`, `origin_y` and `screen_per_pixel` from the `screen_capture` result (both executors report them since 0.3.0; macOS `scale` and Windows `scale` point in opposite directions, so use `screen_per_pixel`). A grounder that answers in 0 to 1000 units multiplies by the image width and height first.
- A point outside every display fails with `failed`. `ref` wins over `x`,`y` when both are given. `x` without `y` (and the reverse) fails.

### Modifiers

Values: `cmd`, `shift`, `option`, `alt`, `ctrl`, `win`, `super`. Prefer `cmd`, `shift`, `alt`, `ctrl`.

| Name | macOS | Windows |
|---|---|---|
| `cmd` | Command | Control |
| `ctrl` | Control | Control |
| `option`, `alt` | Option | Alt |
| `shift` | Shift | Shift |
| `win`, `super` | Command | Windows key |

The same mapping as `ui_key` chords, so "cmd-click opens a link in a new tab" is `modifiers: ["cmd"]` on both systems.

### Holds and the release guarantee

- Every time argument (`hold_ms`, `duration_ms`) is 0 to 10000 ms in the schema, and the executors enforce it again.
- Anything pressed during a call (mouse button, modifiers, key) is released before the call returns: on success, on error, on timeout, and when the executor is stopped (SIGTERM or SIGINT on macOS, the timeout path on Windows).
- A call that waits needs an executor time budget above its longest wait: `ui_drag` and `ui_click` can take `hold_ms + duration_ms` plus the path steps.

### Decision: parameters, not `ui_key_down`/`ui_key_up`/`ui_mouse_down`/`ui_mouse_up`

Held input is expressed as parameters of the tool that needs it (`hold_ms`, `modifiers`, `ui_drag`). Reasons:

1. A separate down tool and up tool leave state between calls. A planner that crashes, is cancelled, times out, or simply forgets the up call leaves a key or button stuck, which is the worst failure for an assistant on the user's own machine. With parameters the executor owns both edges of the press and can guarantee the release.
2. The sequences a down/up pair would enable are the ones the parameters already cover: modified clicks (`modifiers`), drags (`ui_drag`, with `path` for strokes), long presses (`hold_ms`), push-to-talk and held keys (`ui_key.hold_ms`).
3. Fewer tools means a shorter prompt for a 4B planner and fewer ways to build an invalid plan.

Known gap: holding a non-modifier key while doing something else (hold Space and drag to pan in Figma, hold a game key while clicking). Not covered; the candidate extension is `hold_keys` on `ui_drag` and `ui_click`.

## Risk review (all 52 tools)

`risk` stays `safe` or `confirm`. A tool may add `risk_rules` (a list of `{risk, reason, when}`); the agent safety gate asks for confirmation when the tool risk is `confirm` or any rule matches. Conditions per argument: `equals`, `in`, `ends_with_any`, `present`; strings compare case-insensitively with spaces ignored. Executors ignore the field.

Applied in 0.3.0:
- `app_quit` with `force: true`: confirm (it was a hard-coded rule in the agent; now in the spec).
- `file_open` of a program, installer or script (`.exe`, `.msi`, `.bat`, `.cmd`, `.ps1`, `.vbs`, `.scr`, `.com`, `.jar`, `.lnk`, `.app`, `.command`, `.sh`, `.pkg`, `.dmg`, `.workflow`, `.scpt`, `.terminal`): confirm, because opening it runs code.
- `ui_key` force-quit, log-out and permanent-delete chords (0.3.0 also asked for `cmd+q`, `alt+f4` and `cmd+delete`; relaxed in 0.3.1): confirm.
- `system_toggle` wifi off or airplane mode on: now `confirm` through `risk_rules` (user decision, 2026-12-19). Both cut the link to a LAN model host, so a misheard command could strand the agent. Turning them back on stays instant.
- Windows `browser_tab_close` by `match` refuses more than 5 matching tabs, the limit macOS already had (executor behaviour, not a risk class).

Reviewed and left `safe` (listed for the coordinator to overrule):
- `app_quit` without `force`: a graceful quit makes the app show its own save sheet, and "close Spotify" is a very common request.
- `window_close`: same reason, the app asks about unsaved work.
- `browser_tab_close` with `match`: at most 5 tabs, recoverable with the browser's reopen-closed-tab. A confirmation on every "close the gmail tab" would cost more than it saves. Alternative if wanted: `{"match": {"present": true}}` as a rule.
- `dock_remove`: unpinning is reversible with `dock_add`; "remove Slack from the Dock" is a core request.
- `ui_drag`: a drag onto the Trash, Recycle Bin or a delete target deletes files. The agent cannot know the target. Candidate: the executor resolves `to_ref` and refuses (`failed`, naming the target) when its label is Trash or Recycle Bin unless the plan was confirmed; that needs a protocol for passing the confirmation to the executor, so it is not applied.
- `ui_key` with `hold_ms` on `backspace` or `delete`: the key does not auto-repeat, so a hold cannot delete more than one character.
- New `ui_move`, `ui_click` modifiers and holds, `ui_scroll` at a point: safe, they only point or press and release.

## Out-of-band request metadata (not part of the tool contract)

The agent may send `params._meta` with a `tools/call`. It is not a tool argument, so it is absent from every schema and from the planner prompt, and executors that ignore it behave as before. In use: `nightfoll/allow_secure: true` on `ui_type` and `ui_key` when the user's request explicitly asks to enter a password (see `docs/design/safety-floor.md`).

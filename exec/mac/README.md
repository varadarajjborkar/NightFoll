# nf-exec-mac

The macOS executor for NightFoll: an MCP server over stdio (JSON-RPC 2.0, newline-delimited, protocol
2025-06-18 or later) that implements `spec/tools.json` (v0.2.0) for macOS. All 50 tools in the spec are
implemented. `tools/list` is the spec itself, byte for byte (embedded by `scripts/gen_spec.py`; a unit test
fails if the embedded copy drifts from `spec/tools.json`).

Built on the official Swift MCP SDK (`modelcontextprotocol/swift-sdk` 0.12.1). Swift 6 toolchain, language
mode 5, macOS 14 or later.

## Build, run, test

```
swift build -j 3                       # debug build, product .build/debug/nf-exec-mac
swift build -c release -j 3
swift test -j 3                        # unit, schema, end-to-end (stdio) and read-only integration tests
scripts/smoke.sh                       # drives the server over stdio in dry-run mode, prints results
python3 scripts/mcp_client.py bench --repeat 20 audio_get_volume '{}'   # p50 / p95 wall latency
python3 scripts/gen_spec.py            # regenerate Sources/NFExecCore/SpecData.swift after a spec change
nf-exec-mac --permissions              # TCC status as JSON, never prompts
nf-exec-mac --request-permissions      # the ONLY path that raises consent prompts; user-initiated
nf-exec-mac --list-implemented
nf-exec-mac --diagnose-menubar         # read only: the menu bar status items this build can see, and what "control_center" would press
nf-exec-mac --diagnose-tabs [browser]  # read only: the tab strip of a running browser as this build reads it
```

The two diagnostics need the Accessibility permission, so run them from a Terminal that has it (a process started by a
coding agent does not). `--diagnose-menubar` lists every status item of `com.apple.controlcenter` and
`com.apple.systemuiserver` (`AXExtrasMenuBar`, `AXMenuBar`, groups unwrapped), the item that would be pressed for Control
Center, Wi-Fi, battery and the clock, and a hit-test along the menu bar; paste its output when an icon is not found.
`--diagnose-tabs` prints the tabs found, the roles it saw, and the first four levels of the window.

## Dry-run mode

`NF_EXEC_DRY_RUN=1` or `--dry-run`: every state-changing tool resolves its target against the real machine
(app alias, output device, Dock item, settings pane, browser tab) and validates arguments, then returns
`{"ok": true, "dry_run": true, "summary": "Dry run: would ..."}` without acting. Read-only tools run normally. Every result in this mode carries `dry_run: true`.
Tests and `smoke.sh` use it, so they never change audible or visible state. State-changing live tests exist
(`Tests/NFExecCoreTests/LiveTests.swift`) and restore the previous state in `defer`, but they are skipped
unless `NF_EXEC_LIVE=1`.

## Results and errors

Every call returns JSON with `ok`, `summary` and `elapsed_ms` plus tool fields, as both the text content and
`structuredContent`. Failures set `isError` and return `error.code` from the spec set (`not_found`,
`ambiguous`, `permission_denied`, `unsupported`, `timeout`, `failed`) and `error.message`.
`permission_denied` also carries `error.permission` (`accessibility`, `screen_recording`, `automation`,
`post_event`), `error.target` for Automation (the app that must be allowed) and `error.how_to_fix`.
The executor never raises a TCC prompt on its own. Automation consent is checked with
`AEDeterminePermissionToAutomateTarget(askUserIfNeeded: false)`; if it has not been granted yet the tool
returns `permission_denied` and the agent runs `nf-exec-mac --request-permissions` during onboarding.

## Permissions per tool

TCC grants attach to the responsible process (the app that launches the executor, for example the NightFoll
agent or Terminal during development), not to `nf-exec-mac` itself.

| Tool | Route | Permission |
|---|---|---|
| `app_open`, `app_quit`, `app_hide`, `app_list_running` | NSWorkspace / LaunchServices, fuzzy alias match | none |
| `app_focus` | LaunchServices activate; falls back to AXFrontmost | none (Accessibility only for the fallback) |
| `audio_get_volume`, `audio_set_volume`, `audio_change_volume`, `audio_mute`, `audio_set_output_device` | CoreAudio (virtual main volume, mute, default output) | none |
| `display_get_brightness`, `display_set_brightness`, `display_change_brightness` | DisplayServices (private, dlsym) | none; built-in display only |
| `display_get_dark_mode`, `display_set_dark_mode` | SkyLight `SLSGetAppearanceThemeLegacy` / `SLSSetAppearanceThemeLegacy`; fallback System Events | none; fallback needs Automation (System Events) |
| `display_set_night_light` | CoreBrightness `CBBlueLightClient` (private) | none |
| `system_toggle` wifi | CoreWLAN `setPower` | none (Wi-Fi SSID reads need Location, not used) |
| `system_toggle` bluetooth | IOBluetooth `IOBluetoothPreferenceSetControllerPowerState` (private) | none known; pending user trial |
| `system_toggle` airplane_mode | emulated: Wi-Fi and Bluetooth off, previous state remembered | as wifi + bluetooth |
| `system_toggle` do_not_disturb | user Shortcut "NightFoll DND On/Off" (or "Do Not Disturb On/Off"); else Control Center via System Events | Accessibility + Automation (System Events) for the fallback; none for the Shortcut |
| `system_get_toggle` | read-only: CoreWLAN, IOBluetooth, airplane from the saved restore key or both radios off, Focus from `~/Library/DoNotDisturb/DB/Assertions.json` (null without Full Disk Access) | none; Full Disk Access only for Do Not Disturb |
| `system_lock` | login.framework `SACLockScreenImmediate`; fallback ctrl+cmd+q | none; fallback needs Accessibility |
| `system_sleep` | `pmset sleepnow` | none |
| `system_screenshot` | `screencapture` to the user's screenshot folder | Screen Recording |
| `settings_open` | `x-apple.systempreferences:` extension ids (57 panes, 47 verified exact on macOS 27) | none |
| `dock_list`, `dock_remove`, `dock_add` | `com.apple.dock` preferences through CFPreferences, then `killall Dock` | none |
| `window_list` | Accessibility; without it CGWindowList (no titles) | Accessibility (titles also via Screen Recording) |
| `window_focus`, `window_close`, `window_minimize`, `window_maximize`, `window_move_to_display` | AXUIElement | Accessibility |
| `browser_tab_*`, `browser_reload` | AppleScript per browser: Safari, Chrome, Brave, Edge, Arc, Vivaldi, Opera, Chromium, Comet, Dia | Automation, once per browser |
| `browser_open_url` | NSWorkspace (default or named browser) | none |
| Firefox tab tools | no scripting interface; keyboard chords only | Accessibility |
| `media_play_pause`, `media_next`, `media_previous` | MediaRemote `MRMediaRemoteSendCommand` (private); fallback HID media keys | none; fallback needs Accessibility |
| `camera_open` | opens Photo Booth (it asks for Camera consent itself) | none |
| `file_open`, `file_reveal`, `file_search` | NSWorkspace, Spotlight `mdfind` | none (Full Disk Access only for protected folders) |
| `ui_tree` | AXUIElement, compact text tree with `eN` refs | Accessibility |
| `ui_click`, `ui_move`, `ui_drag`, `ui_scroll` | `input_route`: AXPress when possible (plain clicks), else events posted to the app's process, else HID with the user's pointer restored; a separate agent cursor is drawn (see below) | Accessibility (post events) |
| `ui_type`, `ui_key` | CGEvent through the HID tap (keys move no pointer) | Accessibility (post events) |
| `ui_move`, `ui_drag` | CGEvent mouse moved, down, dragged, up through `Gestures.swift` | Accessibility (post events) |
| `screen_capture` | ScreenCaptureKit, JPEG, scaled to `max_side` | Screen Recording |

## Behaviour notes

- Alias resolution: spoken names ("chrome", "settings", "vs code", "whats app", "camera") go through an alias
  table, then token prefix and Jaro-Winkler matching over running and installed apps. Two near-equal
  different apps return `ambiguous` with candidates; no match returns `not_found` with suggestions.
- `audio_set_volume` above 0 unmutes; brightness has a floor of 1 percent so the screen never goes black.
- `ui_tree` refs (`e1`, `e2`, ...) are valid until the next `ui_tree` call. Output lines look like
  `e12 Button "Save" @x,y,w,h [focused]`. Coordinates are global screen points, top-left origin, the same
  space `ui_click` x and y use. `screen_capture` returns the region in points and the image size so the agent
  can convert model pixels to points.
- `ui_scroll`: dx and dy under 50 in absolute value are wheel lines (40 px each), otherwise pixels. Positive
  dy scrolls down, positive dx scrolls right. The result always reports pixels (`unit: pixels`) and says which amount
  was lines. The agent scales amounts in one unit (a larger factor is never less distance) and aims a pane with x and y.
- Tab strip: read from the accessibility structure of any browser (tabs are AXTab, a role description of "tab", or radio
  buttons of an AXTabGroup; page content is never entered), the selected tab carries the address field's text, a tab
  closes with its own close button when the browser exposes one. `app_quit` that stays open reports the sheet or dialog
  it is waiting on (read only).
- Input (spec 0.3.0): every synthetic event goes through an `EventSink` (`Gestures.swift`). Modifiers (`cmd`, `win`
  and `super` are Command, `alt` and `option` are Option) are set as event flags on the mouse and key events.
  `hold_ms`, `duration_ms` and the path length are capped (10 s, 200 points). Anything pressed is released
  before the call returns, on error too, and SIGTERM, SIGINT and SIGHUP release what is still held before the
  process exits. Points outside every display fail with `failed`. Tests use a recording sink and refuse real
  events under XCTest unless `NF_EXEC_LIVE=1`. `screen_capture` also returns `origin_x`, `origin_y` and
  `screen_per_pixel` (screen point = origin + image pixel * screen_per_pixel).
- `browser_tab_close` with `match` closes every matching tab but refuses (`ambiguous`) above 5.
- `browser_open_url` rejects `javascript:`, `data:`, `vbscript:` and `blob:`; bare words become a web search.
- Airplane mode does not exist on macOS; it is emulated and reported as `emulated: true`.
- Do Not Disturb has no public API, and the private DoNotDisturb XPC service rejects unsigned callers
  (verified: `BSServiceConnectionErrorDomain` code 3). Route: a user Shortcut, else Control Center.

## The agent cursor and input routes

`ui_click`, `ui_move`, `ui_drag` and `ui_scroll` no longer take over the user's pointer. A click-through,
non-activating overlay (`CursorOverlay.swift`, an NSPanel per display; the process becomes an `.accessory`
app, so no Dock icon and no focus change) draws a separate NightFoll cursor that glides to the target and shows
the press. Each result reports `input_route` (`ax`, `pid`, `hid` or `legacy`) and `input_route_reason`.
Settings come from the environment (the agent sets them from `[cursor]`): `NIGHTFOLL_AGENT_CURSOR`,
`NIGHTFOLL_CURSOR_MS`, `NIGHTFOLL_CURSOR_IDLE_MS`, `NIGHTFOLL_INPUT_ROUTE` (`auto|ax|pid|hid|legacy`),
`NIGHTFOLL_CURSOR_CHROMIUM_PID`, `NIGHTFOLL_CURSOR_BACKGROUND_PID`, `NIGHTFOLL_CURSOR_HID_FREEZE`. The overlay is
never started in dry-run mode or under XCTest. Design, per-app limits and the demo checklist:
the project notes.

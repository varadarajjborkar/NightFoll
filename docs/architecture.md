# NightFoll architecture v0

This is the contract every component is built against. Change it only with a commit that explains why, and update every affected component in the same pull request.

## 1. Goal and metrics

Speak a request; NightFoll carries it out quietly and correctly on macOS or Windows.

| Metric | Definition | v0 target |
|---|---|---|
| Task success | trial task ends in the verified target state | 95% on direct-route tasks, 80% overall |
| Planner accuracy | correct tool + correct arguments on the command suite | 97% exact-match on direct-route commands |
| Wrong-action rate | a tool call that changes state the user did not ask for | under 1% |
| Speech-to-first-action | end of speech to first executed action (p50 / p95) | 700 ms / 1500 ms on direct routes |
| STT word error rate | on the user's own recordings (Indian English) | under 6% |
| Grounding accuracy | click inside target box, held-out macOS and Windows sets | beat the base model by at least 5 points |

Every component reports its own metric through the eval harness (`evals/`). A change that lowers a metric does not merge.

## 2. Processes

```
 microphone ──► nightfoll-agent (Rust, both OSes) ──HTTP──► model host (4060 laptop or AWS)
                 │  hotkey, audio, VAD, end-of-turn,         planner LLM  (OpenAI-compatible, tool calling)
                 │  STT, session state, safety, telemetry    grounder VLM (OpenAI-compatible, image input)
                 │
                 └──stdio, MCP──► platform executor
                                    macOS:   nf-exec-mac  (Swift)
                                    Windows: nf-exec-win  (Rust)
```

- `nightfoll-agent` is the only long-running process the user starts. On launch it detects the OS and spawns the matching executor as a child process.
- Executors are MCP servers over stdio (JSON-RPC 2.0, newline-delimited; spec 2025-06-18 or later). They expose tools with `tools/list` and run them with `tools/call`. Using MCP means any MCP client (including our test harness and other agents) can drive them, and the planner's tool schema is generated from `tools/list`, never hand-copied.
- Model hosts expose OpenAI-compatible `/v1/chat/completions` (llama.cpp server on the 4060 and the Mac, vLLM on AWS). The agent reads base URLs and model ids from config; nothing is hard-coded to one host.

## 3. Request lifecycle

1. Hotkey down (push-to-talk) or wake: audio capture starts; VAD and end-of-turn detection run continuously.
2. Streaming STT produces partial and final transcripts.
3. Fast path: a deterministic matcher handles unambiguous high-frequency commands (for example "volume up 20 percent") directly. It must be exact or it defers; it never guesses.
4. Planner path: the planner LLM receives the transcript, a compact context (frontmost app, focused window, recent actions, platform) and the tool schema; it returns one or more tool calls.
5. Safety gate: tools marked `confirm` (send, delete, purchase, system-wide destructive changes) require a spoken or clicked confirmation.
6. Executor runs the calls, returns results and a post-state observation. On failure the planner gets one bounded retry with the error; then NightFoll reports the failure briefly.
7. Vision fallback: when no direct tool fits and the accessibility tree has no usable target, the agent captures one screenshot, asks the grounder for a target, then calls `ui_click` / `ui_type`.
8. Physical input from the user (mouse or keyboard) cancels the running plan immediately and releases held keys.

## 4. Tool contract (shared names, both platforms)

Tool names use `snake_case` with a domain prefix. Each tool declares in its MCP annotations: `risk` (`safe` or `confirm`), `platforms`, and `idempotent`. Arguments are JSON Schema; results are JSON with `ok`, `summary` (one short sentence), and tool-specific fields. Executors in dry-run mode add `dry_run: true` to every result. Errors return `ok: false` with `error.code` from a fixed set (`not_found`, `ambiguous`, `permission_denied`, `unsupported`, `timeout`, `failed`) and a human-readable message.

Initial catalogue (each executor implements what its platform supports and reports `unsupported` for the rest):

| Domain | Tools |
|---|---|
| apps | `app_open`, `app_quit`, `app_focus`, `app_hide`, `app_list_running` |
| audio | `audio_get_volume`, `audio_set_volume`, `audio_change_volume` (delta percent), `audio_mute`, `audio_set_output_device` |
| display | `display_get_brightness`, `display_set_brightness`, `display_change_brightness`, `display_get_dark_mode`, `display_set_dark_mode`, `display_set_night_light` |
| system | `system_toggle` (wifi, bluetooth, do_not_disturb, airplane), `system_get_toggle`, `system_lock`, `system_sleep`, `system_screenshot` |
| settings | `settings_open` (named pane or deep link, for example `bluetooth`, `wifi`, `displays`, `sound`, `privacy_camera`; the pane defaults to `general`) |
| dock_taskbar | `dock_list`, `dock_remove`, `dock_add` (macOS Dock / Windows taskbar pins) |
| windows | `window_list`, `window_focus`, `window_close`, `window_minimize`, `window_maximize`, `window_move_to_display` |
| browser | `browser_tab_list`, `browser_tab_switch` (index, relative next or previous, or title match), `browser_tab_close`, `browser_tab_new`, `browser_open_url`, `browser_reload` |
| media | `media_play_pause`, `media_next`, `media_previous` |
| camera | `camera_open` (opens the platform camera app) |
| files | `file_open`, `file_reveal`, `file_search` |
| ui (fallback) | `ui_tree` (compact accessibility / UI Automation tree), `ui_click` (element ref or point, modifiers, long press), `ui_move` (hover), `ui_drag` (drag with optional path), `ui_type`, `ui_key` (chord, optional hold), `ui_scroll` (optionally at a point), `screen_capture` |

Coordinates passed to the pointer tools (`ui_click`, `ui_move`, `ui_drag`, `ui_scroll`) are in the space of the `ui_tree` frames: logical points on macOS, physical pixels on Windows. The agent converts from model image pixels with `origin_x`, `origin_y` and `screen_per_pixel` from `screen_capture` (see `spec/README.md`). Held input (holds, modifiers, drags) is released by the executor before each call returns.

## 5. Platform pipelines

| Concern | macOS (`nf-exec-mac`, Swift) | Windows (`nf-exec-win`, Rust) |
|---|---|---|
| UI tree | Accessibility API (AXUIElement) | UI Automation (IUIAutomation) |
| Input | CGEvent | SendInput |
| Scripting | AppleScript / JXA via OSAKit, Shortcuts, `defaults` | PowerShell, COM, Shell APIs |
| Audio | CoreAudio | Core Audio (IAudioEndpointVolume) |
| Capture | ScreenCaptureKit | Windows.Graphics.Capture / DXGI |
| Permissions | Accessibility, Screen Recording, Automation, Microphone (TCC) | none for most; UIAccess for elevated windows |

## 6. Repository layout

```
agent/            Rust workspace: nightfoll-agent and shared crates (config, telemetry, mcp client, audio, stt, planner)
exec/mac/         Swift package: nf-exec-mac
exec/win/         Rust crate: nf-exec-win
server/           model host setup (llama.cpp on the laptop, vLLM on AWS), launch scripts, health checks
ml/               data download and conversion, training, autoresearch loop
evals/            command suite, trial tasks, STT, grounding and latency harnesses
infra/            AWS (tagged project=nightfoll), host bootstrap scripts
```

## 7. Engineering rules that apply to every component

- Memory: every model load checks free RAM/VRAM first and refuses with a clear message if it would leave less than 15% headroom. On macOS the agent watches memory pressure and unloads optional models. Caches have hard size caps.
- Storage: downloads check free disk first (need at least 1.5x the download size), resume on failure, verify sizes or hashes, and never decompress more than one shard at a time.
- Latency: every stage emits a timestamped span (shared trace id per request) so p50/p95 per stage is always measurable.
- Tests: each tool has a unit or integration test; each workstream adds its cases to `evals/`.
- Text style: no em dashes, no trailing whitespace, one final newline (`scripts/check_style.py`).

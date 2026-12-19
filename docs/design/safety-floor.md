# Action-time safety floor (Tier 1)

Status: implemented on `ws/safety-floor`, mocks only. Real-input behaviour is a user trial (list at the end).

## What it is

The typed-tool gate (`SafetyGate`) decides by tool and arguments before a plan runs. The floor is a second, deterministic layer that runs right before one `ui_*` call (click, move, drag, scroll, type, key) is sent to the executor, when the machine state is known. It covers protected apps, password fields, click pacing, same-turn dedup, physical-input yield, double Esc.

Hard constraint (user decision): only "Wi-Fi off" and "airplane mode on" ask for confirmation. Quit, close, tab match, dock remove and drag-to-Trash stay instant. The floor adds no confirmation that is on by default. It can block (a clear unsafe case), wait, drop a duplicate, or ask for one re-plan. Anything that would ask the user ships off (section "Proposals").

Where it lives:

| Piece | Path |
|---|---|
| Rule engine (pure, about 5 microseconds per decision in release) | `agent/crates/nf-safety/src/floor.rs` |
| Physical-input logic, double-Escape detector, watch thread | `agent/crates/nf-safety/src/input.rs` |
| Passive OS counters (macOS, Windows) | `agent/crates/nf-input` |
| Wiring (facts probe, verdict handling, report fields) | `agent/crates/nightfoll-agent/src/agent.rs`, `report.rs` |
| Config | `safety.floor` in `agent/crates/nf-config` (example in `agent/config.example.toml`) |
| Secure-field guard in the executors | `exec/mac/Sources/NFExecCore/SecureField.swift`, `exec/win/src/secure.rs`, `exec/win/src/win/uia.rs` |

Only the six `ui_*` tools are inspected. For every other tool `PlanGuard::needs` returns nothing, so there is no probe and no check (tests assert this for quit, close, tab close, dock remove, Wi-Fi and airplane). The facts (front app, front window title, idle time) cost two read-only executor calls (`app_list_running`, `window_list`) per `ui_*` call, only for those tools; the rule decision itself is microseconds.

No spec change. The one executor-side rule (secure field) needs the request intent, which reaches the executor as MCP `params._meta["nightfoll/allow_secure"]`, not as a tool argument. `spec/tools.json` (0.3.0), the planner prompt and every 0.3.0 consumer are unchanged; an executor that ignores `_meta` simply never sees the flag.

## Reason codes

Each rule has a stable code. It appears in the agent's spoken or written reply (for refusals), in `RequestReport.floor` (code, action, tool, detail; serialised into the JSONL report) and in the `tracing` log line `safety floor`.

| Code | Rule | Action |
|---|---|---|
| `floor.secure_field` | typing into a password field | refused |
| `floor.target_drift` | front app or window changed since the decision | re-plan once, then refused |
| `floor.user_active` | user on the mouse or keyboard | waited, then refused |
| `floor.user_abort` | double Escape | request cancelled |
| `floor.click_pacing` | two clicks too close together | delayed (never refused) |
| `floor.duplicate_action` | identical click or hotkey twice in a row in one plan | second one dropped |
| `floor.protected_surface` | click or typing aimed at a protected app, pane or authentication prompt | refused |
| `floor.confirm.empty_trash`, `.send_message`, `.purchase`, `.payment_field` | proposals | only when switched on |

Example reply: "I did not do that: Terminal is protected, so I do not click or type in it unless you name it (floor.protected_surface)."

## Rules

1. Secure-field guard. The executor refuses `ui_type` (and `ui_key` with a plain character chord) when the target is a password field: macOS `AXSecureTextField` (role or subrole), Windows UIA `IsPassword`. Result: `permission_denied`, message starting `floor.secure_field:`. The override is the request, not the model: the core sends `nightfoll/allow_secure: true` only when the request asks to enter a password (a password word plus a verb such as type, enter, fill, paste, in the same request). The typed text is never logged: the report, the planner's recent-actions memory, refusal strings and the transcript all carry `[redacted, N characters]` or `[redacted]` when the text is a secret (password request, a secure-field refusal, or a number that passes the Luhn check). Executors never read or echo the text.
2. Target drift. The plan records the front app (and window title when known) from the context snapshot taken at decision time. Before each `ui_*` call the floor reads them again. A change gives one re-plan: the rest of the plan is dropped, the context is re-read, the planner is told "not run, the front app changed from A to B (floor.target_drift)" through the existing one-retry path, and the new plan is checked against the fresh baseline. A second drift in the retry is refused, never a second re-plan. The baseline is not trusted after any call that can change focus (typed tools such as `app_open`, `ui_click`, `ui_key`, `ui_drag`); it is kept across `ui_move`, `ui_scroll`, `ui_type` and getters. Window titles are compared only outside browsers (browser titles change while pages load). Unknown baseline or unknown front app never blocks.
3. Physical-input yield (flag `safety.floor.input_yield.enabled`, default off). Before a `ui_*` call the agent asks `ActivityTracker::user_idle`. The OS idle counter includes our own synthetic input, so the tracker keeps the span of our own calls: while one is running nothing counts as the user; after it ends, an idle value as old as our call's end is ours, a younger one is the user's (60 ms slack). When the user is active (idle below `quiet_ms`, 700 ms) the agent waits `retry_ms` (150 ms) and re-checks, for at most `max_wait_ms` (1500 ms), then refuses with `floor.user_active`. Emergency abort (flag `emergency_abort.enabled`, default off): a thread samples Escape every 25 ms and a double press within `window_ms` (600 ms) triggers the cancel hub, which stops the running call and the rest of the request (also while waiting for the user); our own `ui_key escape` is ignored. Sources: macOS `CGEventSourceSecondsSinceLastEventType` and `CGEventSourceKeyState`, Windows `GetLastInputInfo` and `GetAsyncKeyState`. They are passive reads of OS counters: no event tap, no Input Monitoring permission, nothing posted. Whether they behave as documented on macOS 27 and Windows 11 is a user trial item, which is why both flags default to off. Tested with scripted sources (`ScriptedInput`), including cancellation while waiting.
4. Click pacing and dedup. A minimum of `click_pacing_ms` (120 ms) between synthetic `ui_click` and `ui_drag` presses, shared across plans (a delay, never a refusal). Same-plan dedup: a `ui_click` that repeats the previous mutating call (same button, count, modifiers, hold, and the same ref or a point within 8 units) and a `ui_key` chord that repeats the previous mutating call are dropped, unless the key is one that repeats legitimately (z, y, plus, minus, arrows, page up and down, tab, backspace, delete, space). `ui_move` and getters in between do not reset the memory, a scroll or any other action does. A double click is `count: 2`, which never matches a single click.
5. Protected surfaces. Clicks, drags and typing (not key chords, moves or scrolls) are refused when the front app, an app pane or a window title is on the list, unless the request names it (whole-word match, `&` read as "and"; a request word of 4 or more letters that starts a word of the app name also counts, so "iterm" names "iTerm2"). Authentication prompts can also be allowed by an explicit password request. Matching is whole words on normalised text, so "Terminalogy" does not match "Terminal". Configurable in `safety.floor.protected` (`apps`, `panes`, `window_titles`, `extra_apps`, `enabled`).

### Proposed default protected list (set in `FloorConfig::default`)

- Password managers and credential stores: 1Password, Bitwarden, KeePass, KeePassXC, Dashlane, LastPass, Enpass, NordPass, Proton Pass, Keeper, Keychain Access, Passwords, Credential Manager, Windows Security.
- Terminals (a click or a typed line can run commands, including `sudo`): Terminal, iTerm, iTerm2, Ghostty, Warp, Alacritty, kitty, WezTerm, Windows Terminal, Command Prompt, PowerShell, pwsh, cmd.
- Authentication helpers: SecurityAgent, coreautha, Consent UI, CredentialUIBroker; NightFoll itself.
- Panes: System Settings Privacy & Security, Touch ID & Password, Users & Groups; System Preferences Security & Privacy; Windows Settings Privacy & security and Accounts.
- Window titles in any app: Authentication Required, User Account Control, Administrator Name and Password, Enter your password, Enter administrator.

Trade-off to decide: Terminal and the other terminals are on the list because the user asked for "Terminal or any sudo or admin prompt". The cost is that "click run in Terminal" works (names it) but "click the button" while Terminal is in front does not. Remove them from `apps` if that is too strict.

## Proposals (all off by default, for the user to decide)

Each is a `safety.floor.proposals.*` switch. When on, the floor asks once through the normal confirmer ("Send this in Mail. Should I go ahead?"), honouring `confirm_policy` (allow, deny, ask). Heuristics are deliberately narrow because the floor sees tool calls, not the page.

| Switch | Fires on | Would not catch |
|---|---|---|
| `confirm_empty_trash` | a click, drag or key while the request says "empty the trash or recycle bin", or `cmd+shift+delete` | emptying through a typed tool |
| `confirm_send_message` | `cmd+return` or `ctrl+return` in a mail app; `return` in a messaging app when the request says send, reply, message, text, post or email | clicking a Send button by coordinates |
| `confirm_purchase` | a click or `return` when the window title looks like a checkout (checkout, payment, place order, cart, billing) or the app is a store, and the request says buy, purchase, order, pay, checkout or subscribe | pages with unrecognisable titles |
| `confirm_payment_fields` | typing a string that passes the Luhn check as a 13 to 19 digit card number | CVV, expiry, bank details |

Note for the user: the spec already marks `ui_key` chords `cmd+q`, `cmd+shift+delete`, `cmd+delete`, `alt+f4` and similar as `confirm` through `risk_rules` (spec 0.3.0, applied before this work). That conflicts with "quit and drag-to-Trash stay instant" when the planner uses a chord instead of the typed tool. I did not change it; say if you want those chords made instant.

## Tests

- `nf-safety` unit tests (52 including the existing ones): every rule, quit, close, tab close, dock remove and Wi-Fi are never inspected, defaults, redaction, decision speed (under 2 ms asserted; about 5 microseconds measured in release).
- `nf-safety` input tests: idle logic, double Escape, watch thread with a scripted key source, our own Escape ignored.
- `nightfoll-agent/tests/floor.rs` (15 tests, mock executor and mock model): secure field refused and allowed, no secret in the JSON report or its rendering, drift re-plan once and refuse the second, protected apps and a pane by window title, dedup, pacing, yield (wait then resume, give up, no source), double Escape while waiting, proposals off and on (no and yes), the floor off, and quit, close, tab close, dock remove, drag-to-Trash, Wi-Fi off and airplane on (ask) and their opposites (instant) unchanged.
- `nf-config` tests: floor defaults (no proposal on, real-input flags off) and TOML overrides.
- Executors: `exec/mac` `SecureFieldTests` (roles, refusal shape, chord guard, `_meta` decoding, dry run); `exec/win` `secure::tests` (meta flag cannot be forged by an argument, refusal shape, chord guard); the Windows UIA read is `cargo check --target x86_64-pc-windows-gnu` only.
- `nf-input`: reads the macOS counters once (read-only).

## User trial list (real input, never run here)

1. Secure field: in a throwaway page with a password box, ask to "type hello" while it is focused: refused with `floor.secure_field`; say "enter my password hello": typed. Safari, Chrome, a native login sheet; Windows Edge and a native credential box.
2. macOS counters: set `input_yield.enabled = true`, ask for a click while moving the mouse: the click waits until you stop, gives up after 1.5 s with `floor.user_active`. Confirm our own clicks do not make the agent wait on itself (run five clicks in a row untouched). Same on Windows.
3. Double Escape (`emergency_abort.enabled = true`) during a long `ui_drag` or a wait: stops the request within about 100 ms; a single Escape does nothing; the agent's own `ui_key escape` does not abort. Check macOS needs no permission prompt for `CGEventSourceKeyState`; if it does, the flag stays off.
4. Drift: say a UI request, then switch app during the model's thinking time: re-plan once, then the click lands in the new app or is refused.
5. Protected surfaces: front Keychain Access, Terminal, System Settings Privacy & Security, a `sudo` prompt (`SecurityAgent`), a Windows UAC prompt: "click the button" is refused, "type ls in Terminal" works.
6. Pacing and dedup: "click the Format menu" twice in a row phrasing; check one click.
7. Proposals only if you switch them on: Mail `cmd+return`, Slack return, a checkout page, empty Trash.

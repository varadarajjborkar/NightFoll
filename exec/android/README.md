# nf-exec-android

Phase 0 Android executor: an MCP server over stdio that speaks the NightFoll tool spec (19 tools, spec 0.4.0) and drives a phone through `adb`. Design: `docs/design/android.md`.

```
cargo build --release
./target/release/nf-exec-android --mock --list                 # the Android tool list
./target/release/nf-exec-android --mock --call ui_tree         # fake feed phone, no adb
./target/release/nf-exec-android --device SERIAL --call device_info   # a real phone
scripts/smoke.sh --mock                                         # read-only smoke run
```

- `NF_ADB` sets the adb binary, `NF_ANDROID_SERIAL` the device, `NF_EXEC_DRY_RUN=1` answers every action with what it would do, `NF_EXEC_LOG=1` logs the stdio traffic.
- Phone setup for a trial: Settings, About phone, tap Build number seven times; Developer options, turn on USB debugging (cable) or Wireless debugging (Android 11 and up; `adb pair ipaddr:port`, then `adb connect`); accept the authorisation prompt; `adb devices` must show the phone.
- Tests: `cargo test` (unit tests, executor tests against the fake phone and a mock adb, term-set tests), `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`. No device and no adb binary are needed.
- The spec is `spec/tools.json` (0.4.0, promoted 2026-12-21), generated from `spec/versions/tools.0.3.2.json` by `python3 -I exec/android/scripts/gen_spec.py` (then `python3 -I exec/mac/scripts/gen_spec.py` for the macOS copy).
- Never touch a phone from a test: everything goes through the `Adb` trait (`MockAdb`, `FakePhone`).

## State-bound actions (spec 0.5.0)

`ui_tree` and `screen_capture` return a `state_id`. The executor keeps an epoch that advances whenever input may have been dispatched (also when the call failed or timed out), so an observation made before an action is stale for the next one. Before each acting tool, one shell round trip (`state::PROBE_SCRIPT`: display, wakefulness, keyguard flags, focused window; never a UI dump) checks that the screen is on and unlocked and that the front window and geometry are the observation's. A refused call sends nothing and returns `ok: false`, `error.code` `failed` and `outcome.status` `stale_state` with a `reason` (`epoch`, `expired`, `unknown_state`, `app_changed`, `window_changed`, `geometry_changed`, `screen_off`, `keyguard`, `no_observation`). A ref from `ui_tree` dies with the epoch even when the caller passes no `state_id`. Volume and media keys skip the check. `NF_STATE_TTL_MS` (default 45000) and `NF_REQUIRE_STATE=1` tune it. The keyguard flags are read from `dumpsys window` and `dumpsys window policy`; a phone that prints neither never makes a call stale on that account (screen off is read from `mWakefulness`).

# nf-exec-android

Phase 0 Android executor: an MCP server over stdio that speaks the NightFoll tool spec (19 tools, draft 0.4.0) and drives a phone through `adb`. Design: `docs/design/android.md`.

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
- The spec is the draft `spec/proposals/tools.0.4.0-android.json`, regenerated with `python3 -I exec/android/scripts/gen_spec_draft.py`.
- Never touch a phone from a test: everything goes through the `Adb` trait (`MockAdb`, `FakePhone`).

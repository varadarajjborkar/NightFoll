# Plan: the Android app (phase 1)

Status: plan only. No Android toolchain is installed on the Mac (no Gradle, no Android SDK, no Kotlin compiler; only a JDK), so nothing here is built yet. Read `docs/design/android.md` first (sections 2, 3 and 8); this file turns its phase 1 into ordered work with the numbers phase 0 measured on the Galaxy M13.

## 1. Why the app is the next step

Phase 0 (ADB through `nf-exec-android`) works and the agent drives it, but three costs are a property of the ADB path and cannot be tuned away:

| Cost on the M13 (measured 2026-12-21) | ADB path | What the app does instead |
|---|---|---|
| `ui_tree` | 2.9 s floor (`uiautomator` JVM start 1.7 s, then `waitForIdle(1000, 10000)` inside the dump command), 6 s on a playing video, and no like button in the tree of a playing Short | `getRootInActiveWindow()` in the running service: no process start, no idle wait; expect tens of milliseconds |
| `screen_capture` | 1.17 s (raw `screencap` over USB, after the fix; 2.5 s with `screencap -p`) | `takeScreenshot` (API 30): about 100 to 300 ms, rate limited |
| one touch | `input` is a JVM start per call, 0.5 to 0.9 s | `dispatchGesture` in the service, one gesture with a real path |
| typing | ASCII only | `ACTION_SET_TEXT`, any Unicode |

The host-side wiring of session 2 (`Platform::Android`, the phone agent, `PhoneRules`, the like skill) stays as it is: the app is one more backend behind the same 19 tools, so none of it is thrown away.

## 2. Scope of the first app build (call it 1.0)

In: the 19 tools of `tools.0.4.0-android.json` with the exact JSON results of `exec/android`, the link to the host, push to talk, onboarding. Out: wake word, on-device models, doomscroll skills (phase 2), Play distribution (policy forbids it, `docs/design/android.md` section 2.2).

## 3. Repository layout

```
exec/android-app/                   Gradle project, Kotlin, minSdk 30, targetSdk 34
  app/src/main/kotlin/nightfoll/
    MainActivity.kt                 onboarding, status, pairing QR scan
    a11y/NfService.kt               AccessibilityService: tree, gestures, global actions, screenshots, events
    a11y/TreeMapper.kt              AccessibilityNodeInfo -> the ui_tree line grammar (see 5)
    a11y/Gestures.kt                tap, long press, swipe, path drag as GestureDescription
    link/LinkClient.kt              WebSocket client, pairing, reconnect with state
    tools/Tools.kt                  the 19 tools, JSON in and out
    voice/PttService.kt             foreground service, microphone, Opus 16 kHz mono frames
  app/src/test/kotlin/              JVM unit tests: TreeMapper against golden files, Tools against a fake service
  app/src/androidTest/              instrumented tests, run on the phone by the user
exec/android/src/link.rs            host side: `nf-exec-android --link` relay (MCP stdio <-> WebSocket)
exec/android/tests/golden/          shared golden files (tree text for each fixture XML)
```

## 4. Order of work

Each step ends with something the user can try, and each is small enough for one agent session.

1. **Wire protocol and relay (host side, buildable today).** Define the frames (section 6), add `nf-exec-android --link` to `exec/android` (a WebSocket server on the LAN, MCP stdio on the other side, a Rust test client that plays the phone). Exit: the agent drives the Rust test client through `--link` with the same e2e tests that drive the fake phone (`agent/crates/nightfoll-agent/tests/phone_e2e.rs`).
2. **App skeleton.** Gradle project, onboarding screens, service declaration (`canRetrieveWindowContent`, `canPerformGestures`, `canTakeScreenshot`, `isAccessibilityTool` left false), pairing and `hello`. Exit: the phone shows "connected to host", `device_info` answers.
3. **Reading.** `TreeMapper`, `ui_tree`, `screen_capture`, `app_list_running`, `app_list_installed` with real labels from PackageManager (this replaces the alias table of `exec/android/src/apps.rs`). Exit: golden-file tests pass on the recorded fixtures; on the phone `ui_tree` of a playing Short returns in under 300 ms and (to be found out) lists the like button.
4. **Acting.** `ui_click` by ref with `performAction` first and a gesture fallback, `ui_swipe`, `ui_scroll`, `ui_drag`, `ui_key`, `device_nav` through `performGlobalAction`, `ui_type` with `ACTION_SET_TEXT` and the password-field refusal. Exit: the trial script (`exec/android/scripts/trial.sh`) passes against the app with the same ten steps.
5. **Voice.** Push-to-talk tile, foreground service, Opus frames over the link, host STT. Exit: "next short" spoken on the phone runs a swipe within 1 s of end of speech.
6. **Hardening.** Reconnect while the screen is off, Samsung background kills (exemption walkthrough), the restricted-settings walkthrough, a blank-tree detector for Android 16 sensitive views.

## 5. Conformance, so the agent cannot tell the backends apart

- The golden files are the contract: for each fixture XML in `exec/android/tests/fixtures/` there is the expected `ui_tree` text. `exec/android` already produces it; `TreeMapper` must produce the same lines from the same node data (JVM test that builds `AccessibilityNodeInfo` stand-ins from the XML).
- The agent's own check, `validate_tool_list` against the 0.4.0 Android slice, runs at connect time and fails loudly on a mismatch (the phone agent already does this; `phone_e2e.rs` asserts it).
- Role mapping, flags (`focused`, `selected`, `checked`, `disabled`, `scrollable`) and the secure-field rule stay as in `exec/android/src/uitree.rs`; that file is the reference implementation.

## 6. Link protocol (version 1)

Transport: WebSocket over TLS on the LAN, the phone dials the host (`_nightfoll._tcp` via NsdManager, typed address as the fallback). Pairing: the host shows a QR code with its certificate fingerprint and a one-time token; afterwards the fingerprint is pinned and each phone has a key. The host refuses non-private addresses.

Frames are JSON text unless noted:

| Frame | Direction | Content |
|---|---|---|
| `hello` | phone to host | app version, spec version, device profile (`device_info` result), capabilities (`takeScreenshot`, `gestures`, `sensitive_views_blank`) |
| `call` / `result` | host to phone / back | an MCP `tools/call` body and its `structuredContent`; the image block stays base64, so the relay is byte for byte |
| `events` | phone to host | compact accessibility events (the phone-side `perception_poll`), batched at 100 ms |
| `audio` | phone to host, binary | Opus 16 kHz mono, 20 ms frames, only while push to talk is held |
| `speak` | host to phone | text for the phone's TTS (only to ask or to confirm a risky action) |
| `ping` | both | every 5 s; three misses close the link and the relay reports `failed` with "the phone is not reachable" |

A `call` carries the same per-tool budget as `exec/android` (`tools::timeout_for`); a timeout cancels a touch in flight on both sides.

## 7. Testing without owning the build environment

- Host side and protocol: everything in step 1 is pure Rust and runs in CI like the rest of `exec/android`.
- App logic that does not need a device (mapper, tool argument handling, link state machine) is plain Kotlin with JUnit and runs under `./gradlew test` on any machine that has the SDK.
- Device behaviour (gestures, screenshots, the service lifecycle) is only tested on the phone, in a window the user schedules, with `trial.sh` as the script. Nothing here may touch the phone from an automated job.
- Needed from the user: Android Studio or the command line tools on the Mac (`sdkmanager "platforms;android-34" "build-tools;34.0.0"`), a JDK 17, and a decision on where the APK is built (Mac or CI).

## 8. Risks specific to this phase

| Risk | Mitigation |
|---|---|
| The playing-video like button is not in the app's tree either (custom-drawn views) | measure first in step 3; if absent, the screenshot plus grounder path of `phone_like` stays the answer and gets faster screenshots |
| `takeScreenshot` rate limit (`ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT`) breaks the like verification (two shots 0.7 s apart) | wait and retry once, else report that the like could not be confirmed (the skill already says so) |
| Samsung kills the foreground service | exemption walkthrough, reconnect with state, a clear "phone not reachable" from the relay |
| Restricted settings block the service after `adb install` | try it on the phone in step 2 and write down what happens; the design doc lists this as unknown |
| A tree that is blank because of Android 16 sensitive views is read as "nothing there" | `hello` reports the capability, `ui_tree` returns `nodes: 0` with a `note`, and the agent falls back to the screenshot |

## Status of the Mac-to-phone bridge (added in android session 6)

Android, macOS and Windows are three separate products. NightFoll for Android runs on the phone and controls only the phone; the Mac app never controls a phone in the product, and the user of the phone app is never told to say "on my phone".

The adb bridge that exists today (`--target phone`, `PhoneHub`, "on my phone, ..." and the other spoken device prefixes in `nf_fastpath::split_device`) is a development and test harness until this app exists: it lets the agent core, the Android planner slice, the phone fast rules, the like, comments and tap-by-name skills and the protected-surface list be exercised from a Mac with a USB phone. A session whose default target is the phone (`[devices] default = "phone"`, which is what the app will run with) needs no prefix at all: plain "next short" or "open youtube" go to the phone, and no reply or help text mentions a prefix (test `a_phone_default_session_needs_no_prefix_and_never_asks_for_one`). No spoken mode switch is planned.

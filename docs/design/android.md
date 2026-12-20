# Design: Android as the third device

Status: design plus a phase 0 scaffold (`exec/android`, tests with a mock ADB layer and a fake phone). Nothing here has touched a real phone. Date: 2026-12-20. Branch `ws/android`.

Evidence labels used below: **Confirmed** means a page or source file I read says it (link given). **Inference** means I am reasoning from other facts or from memory and it must be checked on the user's phone before anything depends on it. **Project fact** means it comes from this repo.

## 1. Goal and the decisions this document makes

The user wants NightFoll on their Android phone: "a model that doomscrolls for me while I command it", hits like and does other things, with an app that asks for permissions on install, learns what device it is on (Mac, Windows or Android) and shapes itself to it.

Decisions (details in the sections that follow):

1. **Product control path: an on-device Kotlin app built on an AccessibilityService**, with `AccessibilityService.takeScreenshot` for pixels and MediaProjection only as a fallback. It is distributed as a sideloaded APK, not through Google Play (section 2.2: Play policy forbids an autonomous agent on this API).
2. **Development and data-collection path: ADB over Wi-Fi**, implemented now as `exec/android` (phase 0). It speaks the same tool spec on stdio as the Mac and Windows executors, so the existing agent can drive a phone with no new transport.
3. **Models stay on the host** (laptop 4060 or Mac). The phone is a thin executor plus a voice front end that talks to the host over the LAN (section 3). The phone keeps a small deterministic fallback (fast path and the doomscroll loop) for when the host is unreachable.
4. **The agent learns the platform from `device_info`**, a new read-only tool, and selects the tool list, the OS prompt block and the safety profile from it (section 4). The agent core keeps running on the host; the *target device* becomes a separate concept from the *host platform*.
5. **Spec 0.4.0 is additive** (section 5): 15 existing tools gain `android` in `platforms`, four tools are new (`ui_swipe`, `device_nav`, `device_info`, `app_list_installed`). macOS and Windows prompts do not change by a byte, because the new tools are Android-only and no description or schema of an existing tool changes. It was promoted on 2026-12-21: `spec/tools.json` is 0.4.0 and `spec/versions/tools.0.3.2.json` keeps the old contract.
6. **Doomscroll is a skill, not a model**: a deterministic loop (swipe, dwell, verify) plus the affordance layer for like, save, share and follow (section 6). Likes and saves are instant; comments, follows, DMs, purchases and posts need a spoken yes.

## 2. Control path on the phone

### 2.1 AccessibilityService (the product path)

What the service can do, with the source for each:

| Capability | API | Status |
|---|---|---|
| Read the UI tree of the active window | `getRootInActiveWindow()`, needs `android:canRetrieveWindowContent` | Confirmed: the attribute is in the [AccessibilityServiceInfo reference](https://developer.android.com/reference/android/accessibilityservice/AccessibilityServiceInfo) and the method is listed in the [AccessibilityService reference](https://developer.android.com/reference/android/accessibilityservice/AccessibilityService) ("if this service can retrieve window content") |
| All windows (notification shade, share sheet, keyboard, dialogs) | `getWindows()` with `FLAG_RETRIEVE_INTERACTIVE_WINDOWS` | Confirmed both exist; the flag requires `canRetrieveWindowContent` (AccessibilityServiceInfo reference). API level 21: Inference |
| Tap, long press, swipe, multi-point paths | `dispatchGesture(GestureDescription, ...)`, needs `android:canPerformGestures`; strokes are `Path`s with start time and duration | Confirmed: [GestureDescription](https://developer.android.com/reference/android/accessibilityservice/GestureDescription) "added in API level 24". Limits Confirmed from the [AOSP source](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/accessibilityservice/GestureDescription.java): `MAX_STROKE_COUNT = 20`, `MAX_GESTURE_DURATION_MS = 60 * 1000` (read from `main`; older releases may differ) |
| Act on a node (click, long click, scroll, set text) | `AccessibilityNodeInfo.performAction(...)` | Inference (standard API, not re-read here). It needs no coordinates and no screenshot, so it is the first choice; gestures are the fallback for views that do not expose actions |
| Back, Home, Recents, notification shade, quick settings, screenshot | `performGlobalAction(GLOBAL_ACTION_*)` | Confirmed the constants and the method exist (AccessibilityService reference). Per-constant API levels not confirmed here; `TAKE_SCREENSHOT` at API 28 is Inference |
| Screenshot without a consent dialog | `takeScreenshot(displayId, executor, callback)`, needs `android:canTakeScreenshot` | Confirmed the attribute and the error `ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT` ("too little time has elapsed since the last screenshot"), both API 30 per the reference. So it is rate limited and cannot stream. The interval value is not confirmed |
| Event stream (window changed, content changed, focus) | `onAccessibilityEvent` | Confirmed (core API). Used to replace the pixel change detector of `docs/design/perception.md` on the phone: Inference |
| Filter hardware key events (a volume-key push-to-talk) | `android:canRequestFilterKeyEvents` | Confirmed the attribute exists (AccessibilityServiceInfo reference); behaviour on current versions: Inference |

Why the AccessibilityService beats ADB for the product: it needs no computer, it reads the tree without `uiautomator`'s idle wait (Inference: `uiautomator dump` is commonly reported to fail with "could not get idle state" while the screen animates, and a video feed animates), it types any Unicode text with `ACTION_SET_TEXT` (Inference) where `adb shell input text` types ASCII only, and it can dispatch a swipe with a real path in one gesture where ADB needs one `input` process per point.

What is not possible (Inference unless noted): password fields expose no text; apps that set `FLAG_SECURE` give a black frame to screenshots; Android 16 lets an app mark views `accessibilityDataSensitive` and hides them from services that are not accessibility tools (Confirmed, section 2.2).

### 2.2 Policy and distribution

**Google Play (Confirmed, [Play policy on the AccessibilityService API](https://support.google.com/googleplay/android-developer/answer/10964491)).** Only tools whose primary purpose is helping people with disabilities may declare `isAccessibilityTool`. Assistants and automation tools are named as not qualifying. Apps that are not accessibility tools may use the API only for deterministic, rule-based automation ("if trigger X occurs, perform action Y"); the policy "strictly prohibits" using it "to autonomously initiate, plan, and execute actions". A Play listing also needs a Play Console declaration, a video of the in-app prominent disclosure, and affirmative consent inside the app. An LLM-driven agent is the case the policy prohibits, so **NightFoll cannot ship on Play with this design**. It is an experimental learning project (the project notes decisions), so the distribution is a sideloaded APK built from the repo.

**Do not mark the service `isAccessibilityTool="true"`.** Confirmed: Play rejects apps that set it without being real accessibility tools and Play Protect blocks them ([Android Developers blog, Dec 2025](https://android-developers.googleblog.com/2025/12/enhancing-android-security-stop-malware.html)). The side effect of leaving it false is also Confirmed in the AccessibilityServiceInfo reference: "If this flag is false, system will show a notification after a duration to inform the user about the privacy implications of the service." Expect a recurring system notification; the app's own onboarding must say so.

**Android 16 sensitive views (Confirmed, same blog post).** A view marked `accessibilityDataSensitive` (and views using `setFilterTouchesWhenObscured`) is hidden from services that have not declared themselves accessibility tools. Banking and password screens will therefore look empty in the tree. That is a safety feature for us too, but it means the grounder fallback sees pixels while the tree is blank, and a blank tree must not be read as "nothing there".

**Advanced Protection (reported, unconfirmed).** [Android Authority](https://www.androidauthority.com/android-advanced-protection-mode-accessibility-apk-teardown-3640742/) reported in Feb 2026 that a Canary build of Android 16 can block non-tool accessibility services when Advanced Protection is on. I found nothing newer saying it shipped. Treat as a risk: an Advanced Protection phone will not run NightFoll.

**Restricted settings for sideloaded apps (Confirmed by several guides, one primary).** From Android 13, an app installed outside a store's session-based installer cannot be granted accessibility until the user opens Settings, Apps, the app, the three-dot menu, "Allow restricted settings" ([Google support](https://support.google.com/android/answer/12623953), [Kaspersky](https://www.kaspersky.com/blog/android-restricted-settings/49991/), [ESET KB8366](https://support.eset.com/en/kb8366-accessibility-restriction-on-android-13-for-apps-installed-from-apk-file)). The menu entry can be missing until the user has tried to enable the service once and been blocked (reported by one guide, not by Google). Apps installed through the session-based installer API are not restricted, which is also the loophole malware uses, and Android 15 reportedly tightens it ([Android Authority](https://androidauthority.com/android-15-restricted-settings-sideloading-3481098)); I could not confirm the shipped behaviour. Onboarding therefore has to walk the user through: install, try to enable the service, see it blocked, open App info, Allow restricted settings, enable the service. Whether an APK installed with `adb install` is treated as sideloaded is **unknown and must be tried on the phone** (Inference: it uses a package installer session, so possibly not).

### 2.3 Screen capture

| | AccessibilityService `takeScreenshot` | MediaProjection |
|---|---|---|
| Consent | covered by the accessibility grant, no per-session dialog (Inference from the API shape; verify) | Confirmed: "Your app must request user consent before each media projection session"; on Android 14 a token may be used once ([media projection guide](https://developer.android.com/media/grow/media-projection)) |
| Rate | limited (Confirmed that a minimum interval exists, value unknown) | continuous stream |
| Extra requirements | `canTakeScreenshot`, API 30+ | a foreground service of type `mediaProjection` and the manifest permission (Confirmed, same guide); a status bar chip from Android 15 QPR1 and automatic stop when the screen locks (Confirmed) |
| Fits | on-demand frames for the grounder, one per observation round | a 10 fps change detector, not needed on the phone |

Decision: `takeScreenshot` for all on-demand capture. The change detector of the perception design is replaced on the phone by accessibility events (window and content changes, no pixels), which is cheaper and avoids the MediaProjection consent and the persistent chip. MediaProjection stays in the design only as the fallback for Android 10 and below and for a future "watch the video" feature that needs frames at a steady rate. The user must be asked on every session if it is ever used.

### 2.4 Microphone, wake word and battery

Rules that shape the voice front end (Confirmed, [foreground service background-start restrictions](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start)):

- An app that targets Android 12 or higher cannot start a foreground service from the background, except in listed cases. The relevant exemptions: the app transitions from a visible activity, the user acts on a notification, widget or bubble, the user turned off battery optimisation for the app, or the app holds `SYSTEM_ALERT_WINDOW` (with a visible overlay on Android 15 and up).
- A foreground service of type `microphone` is a "while-in-use" service: on Android 14 and up it must be created while the app has a visible activity or in a listed exemption, else the system throws `SecurityException`. One exemption is an app that provides the `VoiceInteractionService`.

So there are three ways to get a microphone that survives with the screen off or another app in front, in order of preference:

1. **Push to talk, no always-on microphone.** A Quick Settings tile, the accessibility button, or a volume-key chord (via `canRequestFilterKeyEvents`) starts a short microphone foreground service from a user action, which is an exemption. Battery cost is near zero and nothing listens when the user does not ask. This is the default.
2. **Be the default assistant.** `VoiceInteractionService` is the role that keeps the app bound and allowed to start the microphone service from the background (Confirmed, [reference](https://developer.android.com/reference/android/service/voice/VoiceInteractionService)). The system hotword APIs are restricted to privileged apps (the reference summary said hotword permissions are for system apps; Inference for the details), so the wake word runs in our own code. The user chooses the role in Settings, and it replaces Google's assistant, which they may not want.
3. **Wake word in a foreground service**, started from the app while visible and kept with a persistent notification. openWakeWord is a candidate: code Apache-2.0, pretrained models CC BY-NC-SA 4.0 ([repo](https://github.com/dscripka/openWakeWord)), which the project's non-commercial allowance covers. It has no official Android build (Confirmed: Android is not mentioned in its README), so it would run through ONNX Runtime or TFLite Mobile (Inference). Its README targets under 0.5 false accepts per hour; battery draw for a continuous stream on a phone is not published and must be measured.

Speech to text: stream the audio to the host's STT (Bark 3.0 Pro with the Parakeet fallback, the project notes) over the same link as the commands. An on-device recogniser is later work and must be an open model (whisper.cpp or Moonshine class); Android's own recogniser is Google's and is out of scope by the open-weights rule.

Battery: the AccessibilityService is bound and kept alive by the system while enabled (Inference); the cost is event volume, so the service filters event types and package names. A foreground service needs a visible notification. Ask the user to exempt the app from battery optimisation (also an FGS-start exemption, Confirmed above). Samsung, Xiaomi and other skins kill background services more aggressively than stock Android (Inference, widely reported); the runbook must list per-vendor settings after the first real phone.

### 2.5 ADB over Wi-Fi (development and data collection)

Confirmed ([ADB guide](https://developer.android.com/tools/adb)): wireless debugging needs Android 11 or higher on a phone, the same network as the computer, current platform-tools; pair once with `adb pair ipaddr:port` and the six-digit code from Settings, Developer options, Wireless debugging; the device then reconnects automatically on that network. Android 17 with adb 37 adds a version that reconnects when the phone joins a trusted network (same page).

Commands the executor uses (the `input` subcommands `tap`, `swipe x1 y1 x2 y2 [duration]`, `keyevent` and `text` are Confirmed by community sources such as the [adbridge crate](https://docs.rs/crate/adbridge/0.1.1/source/src/input/mod.rs); `motionevent`, `keycombination` and `draganddrop` exist in recent AOSP from my memory of its usage text and **must be checked with `adb shell input` on the phone**):

| Need | Command |
|---|---|
| Tree | `uiautomator dump /dev/tty` (fallback: dump to `/data/local/tmp`, `cat`) |
| Screenshot | `adb exec-out screencap -p` (raw PNG bytes) |
| Tap, long press | `input tap x y`; `input swipe x y x y ms` |
| Swipe | `input swipe x1 y1 x2 y2 ms` |
| Path drag | `input motionevent DOWN/MOVE/UP x y` in one shell script |
| Text | `input text 'a%sb'` (ASCII only; `%s` is a space) |
| Keys | `input keyevent N`, `input keycombination m k` |
| Apps | `pm list packages`, `cmd package resolve-activity --brief`, `am start -n`, `am force-stop` |
| Panels | `cmd statusbar expand-notifications`, `expand-settings`, `collapse` (Inference: widely used, not re-read) |

Limits that make ADB a dev path only: every `input` call starts a Java process on the phone (about 100 to 300 ms each, Inference from experience, to be measured in phase 0), so a path drag or a double tap cannot keep tight timing; text is ASCII; `uiautomator` waits for idle; it needs a computer on the same Wi-Fi; a Wi-Fi-off command from the agent would cut its own connection (the spec already asks before Wi-Fi off, and `exec/android` does not offer `system_toggle`).

There is also Google's own agent-oriented command line, [`android input tap 'text=Submit'`, `android layout`, `android screen`](https://developer.android.com/tools/agents/android-cli/commands/input) (selectors against the live accessibility tree, idle waits). I have not tried it. If it installs cleanly it may be a better phase 0 backend than raw `uiautomator`, and `exec/android` hides ADB behind a trait so swapping is cheap.

## 3. Where the models run: phone to host

The 4B planner plus the 4B grounder do not fit a phone (project fact: the grounder alone needs the 4060 or an L40S; even the 0.8B takes 1.3 s per click on the M1). So:

```
Phone app (Kotlin)                                   Host (laptop 4060 or Mac)
 AccessibilityService: tree, gestures, screenshots     nightfoll-agent (Rust core: fast path, safety, skills)
 voice: PTT or wake word, VAD, Opus frames              planner  :8080   grounder :8081   STT sidecar
 local fallback: fast path + doomscroll loop            nf-exec-android --link  (MCP stdio, relays tool calls)
        |  WebSocket over TLS, pinned key (LAN)  ---------------------------|
```

**The host runs a relay, the phone runs the tools.** The agent already spawns an executor as an MCP server on stdio. In phase 1 `nf-exec-android` gains a second backend next to the ADB one: `--link` forwards `tools/call` to the phone app over the WebSocket and returns the result unchanged. The phone app implements the same 19 tools and returns the same JSON, so the agent sees one more executor and nothing in `nf-mcp` changes. The tool-level trait is the seam; the current `Adb` trait is the phase 0 implementation of it.

**Who dials.** The phone dials the host (the host has a stable address and a service name, the phone changes address). The host advertises `_nightfoll._tcp` with mDNS; the app discovers it with `NsdManager` (Inference: standard API) and falls back to a typed address.

**Pairing and security.** First connect shows a QR code on the host; the phone scans it; the code carries the host's certificate fingerprint and a one-time token. After that the link is TLS with the pinned fingerprint plus a per-device key. Nothing the phone sends (audio, screenshots, trees) leaves the LAN. The link is refused over any non-private address. Screenshots and trees are never written to disk on the host except in an explicit recording mode (section 8).

**Messages** (JSON text frames, binary frames for media): `hello` (device profile, spec version, capabilities), MCP `tools/call` and results (the image block stays base64 in the result so the relay is byte for byte), `events` (a stream of compact accessibility events, the phone-side `perception_poll`), `audio` (Opus 16 kHz mono, 20 ms frames, binary), `speak` (host to phone, text for TTS), `ping`.

**Latency budget** (the measured numbers are project facts; the rest are targets to confirm in phase 0 and 1):

| Step | Budget | Source |
|---|---|---|
| Speech end to transcript (host STT) | 0.5 s | target; Bark 3.0 Pro sidecar latency to re-measure over the link |
| Fast path decision (no model) | under 5 ms | project fact (fast path p95 85 us) |
| Planner, warm, 50-tool prompt | 0.65 to 0.8 s | project fact (model-host progress) |
| Planner, Android tool list (19 tools) | expect lower; measure | Inference: the prompt shrinks from about 6.1k tokens |
| Grounder click | 1.5 s p50 at 960 px | project fact |
| Link round trip on home Wi-Fi | 10 to 30 ms | target, measure |
| Screenshot on the phone plus JPEG encode | 150 to 300 ms | target, measure |
| Gesture dispatch | 50 to 300 ms | target, measure |
| Voice command to first action, planner route | 2 s | target |
| Voice command to first action, fast path ("next", "like", "back") | 1 s | target |
| Doomscroll steady state | 0 model calls per video | design |

**Offline fallback.** When the host is unreachable the phone keeps working with what it carries: the deterministic fast path rules for navigation, volume, "next/previous video", "pause", "stop" (the `nf-fastpath` crate compiles for `aarch64-linux-android`, Inference: pure Rust, not tried), the affordance classifier and the skills of section 6, and an on-device speech command set. Anything needing the planner answers "I can reach my models when I am home" and queues nothing silently. Doomscroll needs no model, so it survives a lost link.

**Later: small on-device models** (open weights only): a 0.5B to 1B planner distilled from the 4B on the Android tool list, a Moonshine or whisper.cpp tiny STT, openWakeWord. They run through llama.cpp or ONNX Runtime on the phone's CPU and GPU delegate. This is phase 3 or later work and is only worth doing if the host-down case matters to the user.

## 4. Device detection and shaping

**What the agent learns, and how.** `device_info` (new, read-only) returns `platform: "android"`, model, manufacturer, OS version, SDK level, security patch, locale, screen width, height, density and rotation, dp width (a window-size class, for tablets and folds), battery percent, whether the screen is awake, the foreground package, and the control backend and link (`adb` or `app`, `usb` or `wifi`). The phase 0 implementation reads these with `getprop`, `wm size`, `wm density`, `dumpsys input`, `dumpsys battery`, `dumpsys power` and `dumpsys window` in one shell call (tests in `exec/android/tests/executor.rs`). The Phase 1 app reads the same from `Build`, `DisplayMetrics`, `BatteryManager` and `PackageManager`. The host app does the same for itself with `Platform::current()`.

**Host platform versus target device.** `nf_core_types::Platform` (`agent/crates/nf-core-types/src/platform.rs`) today means "the OS the agent core runs on" and picks the tool list, the executor binary and the OS block. With a phone the agent core runs on a Mac or the laptop while the target is Android. The change is a `DeviceTarget` (name, `Platform`, executor command, profile from `device_info`), a `[devices]` config, and routing:

- A request that arrives over the phone link targets the phone. A request from the host microphone targets the host unless it says so ("on my phone, ...") or the session is in phone mode (doomscroll sets it).
- Ambiguous words ("turn the volume down") use the current target; the status line names it.
- `Platform` gets `Android` (`as_str` "android", `executor_binary` "nf-exec-android" or the link relay). `ToolCatalog::for_platform` already filters by the `platforms` field of each tool, and `validate_tool_list` reports tools missing for that platform, so the Android slice (19 tools) is checked the same way as the others.

**What switches.** The tool list (19 tools, short prompt: Inference that this lowers planner latency), the OS prompt block (`nf-osterms`, flag `planner.os_knowledge`), the safety profile (section 6.4), the fast-path rules (volume keys, back and home words, feed words), the perception source (events instead of pixels), the coordinate convention (physical pixels, portrait 20:9), and the grounder prompt (screen aspect, `max_pixels`).

**Android terms.** `spec/proposals/os_terms_android.json` is a starter set in the macOS and Windows format: 44 terms, 15 core (home screen, status bar, notification shade, quick settings, navigation, recents, app drawer, share sheet, keyboard, lock screen, assistant, Settings, volume keys, power button, short-video feed), each with synonyms, the example tool calls and a brief for the prompt block. Every example call is checked against the Android tool list and the executor's schema validator (`exec/android/tests/os_terms.rs`). It is a starter: the 80-term floor of `spec/tests/test_os_terms.py` applies when it is promoted to `spec/os_terms/android.json`, and the vendor skins (Samsung One UI, Xiaomi HyperOS) rename several of these panes, so `device_info.manufacturer` should select an overlay. Phrases a person says to an Indian-English voice front end ("flight mode", "torch", "data") are in the synonyms already; the rest comes from real transcripts once a phone is connected.

**Installed apps.** App names are resolved by `app_open` through the alias table in `exec/android/src/apps.rs` (50 entries for popular apps, including India-specific ones) with a package-segment fallback. The phone app reads real labels from `PackageManager`. On Android 11 and up, listing all packages needs the `QUERY_ALL_PACKAGES` permission or `<queries>` declarations (Inference; Play restricts the permission, a sideloaded build is free to use it).

## 5. Spec changes (0.4.0, additive)

`spec/tools.json` (0.4.0, promoted 2026-12-21) is produced by `exec/android/scripts/gen_spec.py` from `spec/versions/tools.0.3.2.json` so it cannot drift. The Rust test `spec_is_additive_over_0_3_2` fails if any existing tool loses a platform or changes its schema, risk, risk rules, idempotence or description, or if the set of new tools changes.

### 5.1 Existing tools on Android

| Tool | Android behaviour |
|---|---|
| `ui_tree` | accessibility nodes (ADB: `uiautomator dump`). Same line grammar as macOS (`eN Role "label" ="value" @x,y,w,h [flags]`), parsed by `nf-screen::parse_tree` (test in `tests/executor.rs`). Android classes map to the roles the affordance layer knows (Button, TextField, Switch, List, ...); a password field is `SecureTextField`. Flags: `disabled`, `focused`, `selected`, plus `checked`, `checkable` (a toggle that is off) and `scrollable`. Resource ids are returned in an `ids` map, not in the line, so an id containing a flag word cannot be misread |
| `ui_click` | a tap. `hold_ms` is a long press. `count` up to 3 is repeated taps. `button` other than left and any `modifiers` fail with `unsupported` |
| `ui_scroll` | `dy` above 0 scrolls the content down, so the finger moves up (convention kept from desktop). Under 50 is lines of 48 dp, 50 or more is pixels. Starts at `x,y`, a ref or the screen centre, kept 6 percent off the screen edges so it does not trigger the system back gesture |
| `ui_drag` | a finger drag. No path and no hold: one `input swipe`. A path or a hold: `motionevent` script (best effort over ADB, exact in the app) |
| `ui_type` | types into the focused field, or taps `ref` first. ASCII only over ADB; the app types any text. Refuses a password field unless the request carried `_meta["nightfoll/allow_secure"]`, same contract as the other two executors. The result never echoes the text |
| `ui_key` | chord names extended with `back`, `home`, `recents`, `menu`, `enter`, `volume_up`, `volume_down`, `play_pause`, `next`, `previous`, `search`; `cmd` maps to Control; `power` is refused (it would lock the phone and end the session) |
| `ui_move` | not on Android (a finger has no hover) |
| `screen_capture` | `screencap -p`, downscaled to `max_side`; reports `screen_per_pixel` and `origin` like the other executors and flags an all-black frame (secure screen) |
| `app_open`, `app_focus`, `app_quit`, `app_list_running` | by package via the alias table; `app_quit` is `am force-stop` (Android has no polite quit); the running list is the recents plus the focused window |
| `audio_change_volume`, `media_*` | key events (one volume key press is about 7 percent) |

### 5.2 New tools

| Tool | Arguments | Why a new tool and not a mode |
|---|---|---|
| `ui_swipe` | `direction` (up, down, left, right), optional `ref` or `x,y` start, `distance` (fraction of the screen side, default 0.5), `duration_ms` (default 250) | The planner should say "swipe up" in one short call. `ui_drag` needs two points and a duration, which a 4B model gets wrong. The finger direction is literal: up reveals what is below. Defaults start at the screen centre, which is what a feed wants. On a 2400 px screen the default swipe up goes from y 1800 to y 600 (unit test) |
| `device_nav` | `target`: back, home, recents, notifications, quick_settings, close_shade | System navigation is not an element on screen. One enum keeps the prompt small |
| `device_info` | none | section 4 |
| `app_list_installed` | optional `query`, `limit` | Android has hundreds of packages; the planner needs a searchable list, not a scroll through the drawer |

Not added in this draft, with the reason: `long_press` (`ui_click.hold_ms` already is one), `share_sheet` (it is a screen to read, not a call: tap Share, read the sheet, tap the target, which is a skill), `system_screenshot` and `system_lock` (global actions in the app; no safe ADB key for lock), `system_toggle` (Wi-Fi off over wireless ADB cuts the session).

### 5.3 Versioning, compatibility and the promotion steps

- The draft sets `version: 0.4.0` (promoted 2026-12-21, the `status` line is gone). Android tools carry `platforms: ["android"]` (new) or the old list plus `android`. Conventions gain an `android` object (coordinates, touch semantics, key names).
- macOS and Windows planner prompts are unchanged because no description, schema or risk of an existing tool changed and the four new tools are not on those platforms. Whether the prompt builder prints `conventions` is not checked here; if it does, the added `android` object would change the prompt text and should be filtered out.
- Promotion (done 2026-12-21): `spec/tools.json` is 0.4.0 and `spec/versions/tools.0.3.2.json` is the old contract. `ToolCatalog::embedded()` keeps only the tools that macOS or Windows implement (so a computer's planner is unchanged) and `embedded_android()` is the whole file; the Windows executor already filtered by platform and the macOS executor now does (`Spec.swift`); the command suite, `ml/` and `infra/aws/launch.sh` are pinned to the 0.3.2 file because the planner is not trained on the phone tools yet; `exec/android/src/spec.rs` embeds `spec/tools.json`.
- Training the planner on 0.4.0 is phase 3. The warm start W has never seen `ui_swipe` or `device_nav`; before that training, phone requests go through the fast path and the deterministic skills, and the planner only gets requests the fast path declines.

## 6. Doomscroll mode and social skills

### 6.1 What it is

A session in which the user watches a short-video feed (Instagram Reels, YouTube Shorts, TikTok and the like) and runs it by voice while the agent does the hand work. The agent does not watch or judge the content. It advances, waits, reacts to commands and verifies each action.

```
voice: "start scrolling" ---> detect feed ---> [FEED]
   FEED --dwell timer (auto mode) or "next" --> swipe up --> settle --> verify new video --> FEED
   FEED --"like"/"save"/"share"/"follow"/"comment" --> skill --> verify --> FEED
   FEED --"pause"/"stop"/ touch by the user / app left / ad or sheet detected --> PAUSED or STOPPED
```

Modes: **manual** (default: advance only on "next"), **timed** (advance every N seconds, N set by voice, default 8, "faster" and "slower" change it), **ends** (advance when the video ends; there is no reliable end signal, a seek bar or a repeat is a heuristic, so this is experimental and off). A hard cap on videos or minutes per session (default 60 minutes) ends with a spoken notice, so a forgotten session does not drain the battery.

### 6.2 Voice commands

All of these except the open-ended ones run on the fast path (no planner call) once the skill is active.

| Say | Action | Risk |
|---|---|---|
| "next", "skip", "swipe up" | `ui_swipe up` | instant |
| "previous", "go back one" | `ui_swipe down` | instant |
| "pause", "play", "mute", "unmute" | tap the video (or media key), volume key | instant |
| "like", "like this" | like skill: tap the like button if the state is not liked; if already liked say so and do nothing | instant |
| "unlike" | tap only if liked | instant |
| "save", "bookmark" | save button, same state check | instant |
| "share this to <person>" | open the share sheet, pick the person, **ask for a yes**, send | spoken yes |
| "follow", "unfollow" | follow button | spoken yes |
| "comment <text>" | open comments, type, **read it back, ask for a yes**, post | spoken yes |
| "open comments", "read the caption" | open the sheet, read | instant |
| "faster", "slower", "every 5 seconds" | change the dwell | instant |
| "stop", "that is enough" | end the session | instant |

### 6.3 Detecting the feed and the controls generically

No app names in the rules, as in `docs/design/app-skills.md`. The affordance layer (`nf-screen::afford`, classifier `classify(&[Element]) -> Analysis`) gains Android affordances, each judged from the tree the executor already returns:

- `FeedContainer`: a vertical scrollable (`ScrollArea` or `List` with `[scrollable]`) whose frame covers at least 70 percent of the window, with one child much larger than the others (a paging layout).
- `LikeButton`, `SaveButton`, `ShareButton`, `CommentButton`, `FollowButton`, `MoreButton`: a `Button` in the right-edge action column (x centre beyond 80 percent of the width, several similar sized buttons stacked, each about 48 dp), classified by label words (Like, Unlike, Liked, Heart, Save, Bookmark, Share, Send, Comment, Follow, Following) with the resource id tail (`like_button`) as a second vote, then by position in the stack (heart first, comment, share, save, more) when labels are missing. Words come from the term list with a locale parameter, since a phone in another language labels these differently.
- `CreatorName` and `Caption`: text rows near the bottom left, used to say who the video is by and to read the caption aloud.
- `Sheet`: a bottom sheet or dialog above the feed (comments, share, the app's own prompts), which makes a swipe unsafe: a swipe up inside a comments sheet scrolls the comments instead of moving to the next video.

**State of the like button** is read, in this order: the node's `checked` flag (the tree prints `[checked]` for on and `[checkable]` for off); the label flip (Like to Unlike or Liked); the selected flag; and only if none is available a pixel check by the grounder on a small crop. The `nf-screen::tree::Element` struct has no `checked` field yet; phase 2 adds it (the parser already tolerates the flag). The fake phone fixtures (`exec/android/tests/fixtures/reels_unliked.xml`, `reels_liked.xml`) carry both representations. They are synthetic, shaped after common feed layouts, not captured from a real app; real fixtures come from the user's phone in the recording mode of section 8, which is why the classifier must be tested on real trees before it is trusted.

### 6.4 Verify after every action

Each step reads the screen again before it reports success (the observe-act-verify loop of the perception design, on accessibility events instead of pixels):

- Next video: after the swipe, wait for the settle (about 250 ms of no content events, capped at 1.5 s); success needs a changed caption, creator name or like-count text, or a changed video node description. If nothing changed after the cap, retry once, then report "the feed did not move" (end of the feed, a slow network, or a sheet).
- Like: read the state after the tap; success is a flip from off to on. If it did not flip, try the double tap on the video centre once (a common like gesture, Inference), then report. A second tap on a button that is already on would undo the like, so the skill never taps without the state read first and never retries a tap that might have landed.
- Every action goes through `authorize_and_run` (safety gate, floor, redaction). The floor's drift rule (front app changed since the decision) already fits: if the user switches app mid-session the loop stops.
- Physical-touch yield: gestures the service dispatches are timestamped; touch events outside those spans mean the user touched the screen, and the loop pauses (same idea as `input_yield`, on by default on the phone because the user is holding it).

### 6.5 Safety

The existing floor (`nf-safety`) is the base; the phone adds a profile.

- **Instant, no question** (the user's own account, reversible with one tap): like, unlike, save, next, previous, pause, volume.
- **Spoken yes first**: posting a comment (also reads it back), follow and unfollow, any message or share to a person, anything that publishes, deletes, blocks, reports or subscribes, any purchase or payment screen, joining a group, accepting a call, and any action on a screen that is not the feed that the user did not name. This extends the `confirm_purchase` and `confirm_send_message` proposals: on Android the "social write" family is on by default (a `confirm_social_write` proposal, user decision needed because the desktop defaults leave `confirm_send_message` off).
- **Never**: entering the lock screen PIN, pattern or biometrics, typing into a password field (the executor refuses without the request flag), operating password managers, banking and payment apps, the Settings security panes and Play Protect (the protected-surface list gets Android package names), and answering or placing phone calls without a spoken yes.
- **Rate and volume**: a cap on likes and follows per session and per day, and no "like everything" mode, because automated engagement can breach a platform's terms and get the account limited (Inference: widely reported for automation tools, I did not read the terms of the three apps). Every like is a user command. The loop never decides on its own which video deserves a like.
- **Interruptions**: an ad, a "Sponsored" row, a login prompt, a permission dialog, an app-update dialog or the end of the feed stops the loop and says what stopped it; it does not click through unknown dialogs.

## 7. Training data

### 7.1 What the project already has

`~/nightfoll-data/processed/newaction/odyssey_na.jsonl` (card `docs/data/new-action-card.md`): 1,986 rows from GUI-Odyssey, platform `android`: 1,495 swipes as `ui_drag` with a path (from the dataset's scroll trajectories) and 491 long presses as `ui_click` with an imputed `hold_ms` of 800 (flag `hold_imputed`). Splits: 1,922 train and 65 val; licence CC BY 4.0; domains Multi_Apps, Information_Management, Web_Shopping, General_Tool, Social_Sharing, Media_Entertainment; devices include Pixel 8 Pro. Images live in the Kaggle job outputs named in each row (`image_job: naodyssey`). It is a small, down-weighted slice (tagged `mobile_swipe`, `mobile_long_press`). The Aguvis and OS-Atlas mobile folders were counted in the project notes but not trained on.

### 7.2 Public datasets

| Dataset | Content | Size | Licence | Gating | Use |
|---|---|---|---|---|---|
| [GUI-Odyssey](https://huggingface.co/datasets/OpenGVLab/GUI-Odyssey) (the authors recommend the newer [hflqf88888/GUIOdyssey](https://huggingface.co/datasets/hflqf88888/GUIOdyssey)) | 7,735 episodes, 6 devices, 201 apps, actions CLICK, SCROLL, LONG_PRESS, TYPE, HOME, BACK, coordinates normalised to 0 to 1000 | 171 GB | CC BY 4.0 (both repos) | none | planner traces and swipes; partly in use |
| [AndroidControl](https://github.com/google-research/google-research/tree/master/android_control) | 15,283 demonstrations, 833 apps, screenshots, accessibility trees, goal and step instructions, actions click, long_press, scroll, open_app, input_text, navigate_home, navigate_back, wait | GCS bucket (HF mirrors about 50 to 67 GB) | Apache-2.0 (repo licence; the README does not state a separate data licence) | none (public GCS) | best match to our need: real trees with actions, so the tree-to-action mapping is learnable |
| [AITW](https://github.com/google-research/google-research/tree/master/android_in_the_wild) | 715,142 episodes, 5.7M screens, 30,378 instructions | GCS, large | repo Apache-2.0; the README states no data licence: **check before use** | none | breadth; older UI; pixel-only, no trees |
| [AMEX](https://huggingface.co/datasets/Yuxiang007/AMEX) | element annotations with bounding boxes and functionality descriptions, instruction and GUI-action chains | 93.6 GB | CC BY 4.0 | none | grounding (small elements); **check whether the descriptions were written by a closed model** (not verified) |
| OS-Genesis mobile | synthesised mobile trajectories | 2.7 GB | MIT per the project notes | none | **provenance check first**: synthesised with an LLM, which may be closed |
| Aguvis stage 2 (Android slices) | conversions of AndroidControl, AMEX, Odyssey, AITW with reasoning text | tens of GB per slice | Apache-2.0 | none | only the action columns; the reasoning text was generated by a model whose openness is unverified, so drop it |
| ScaleCUA Android | labelled by a closed model | | no tag | | excluded by the open-models-only rule |

Evaluation environments (not training data):

| Benchmark | What | Licence | Cost to run |
|---|---|---|---|
| [AndroidWorld](https://github.com/google-research/android_world) | 116 tasks over 20 apps, live emulator (Pixel 6, API 33, gRPC on 8554), parameterised tasks | Apache-2.0 | an emulator; arm64 image on the M1; heavy on the laptop |
| [AndroidLab](https://github.com/THUDM/Android-Lab) | 138 tasks over 9 offline apps, AVD on Mac arm64 or Docker on x86 Linux, about 6 GB RAM and 9 GB disk per session; also an instruction-tuning set | MIT (the tuning set's licence is not stated) | emulator on the Mac |
| ScreenSpot-v2 mobile split | grounding on phone screens | already in the eval suite | the existing grounder harness, cheap |

Rules that carry over from the project: no closed-model labels, the eval-leak filter (perceptual hash against the eval sets) runs on every Android source, and the three Odyssey-derived sources (Odyssey, Aguvis-Odyssey, GUIOdyssey) are the same screens and must be deduplicated by hash.

### 7.3 What a phone-specific fine-tune needs

Planner (Underdog-Poodle-4B plus LoRA, warm start W):

- New tools and conventions: rows teaching `ui_swipe`, `device_nav`, `device_info`, `app_list_installed`, `ui_click` with `hold_ms`, `ui_key` with Android names, and the Android prompt block. Conversions: AndroidControl click, scroll, long_press, open_app, input_text, navigate_home, navigate_back map to `ui_click`, `ui_swipe`, `ui_click hold_ms`, `app_open`, `ui_type`, `device_nav`.
- Phone-specific intents with no public data: feed control and social phrases in spoken Indian English ("agla reel", "like kar do" are code-mixed examples to consider), ask-first behaviour (rows where the right answer is a question), refusals (PIN, password, banking), and "the fast path declined this" cases. These are synthetic from templates plus the user's own phrasings, labelled as such.
- Mix with 30 percent general data and the forgetting probe (`configs/plan_sft_v2.yaml` rule in the project notes), and keep the macOS and Windows sealed suites as regression gates. One adapter with the platform in the prompt is the simplest; a separate Android LoRA that the host swaps per request (llama.cpp supports applying a LoRA per server start, per-request scaling is Inference) is the fallback if the single adapter regresses desktop.

Grounder (Holo-3.1-4B plus LoRA):

- First measure, do not train: score the current grounder on the ScreenSpot-v2 mobile split and on a few hundred AndroidControl screens. Desktop-trained grounders usually transfer to phones worse on tiny icon targets and on 20:9 aspect (Inference).
- If it is weak: AndroidControl and AMEX grounding rows (element boxes), Odyssey taps, with the label audit used for GUIrilla (`docs/data/label-quality-filter.md`) because about 13 percent of that test set was mislabelled. Phone screens at 1080x2400 need the `max_pixels` and aspect handling tested; coordinates convert with `screen_per_pixel`.

Perception and affordance (not a neural model): real Reels, Shorts and TikTok trees from the user's phone, recorded with consent, reduced to label and geometry fixtures, drive the like-button classifier tests the same way the chat-app fixtures drive `affordance.rs`.

## 8. Phased plan

**Phase 0: ADB harness (scaffold done, needs a phone for the trial).**
- Done here: `exec/android` (Rust, MCP stdio, `Adb` trait, mock ADB, fake feed phone, 69 tests, clippy and fmt clean), spec 0.4.0 draft, Android term starter set, `scripts/smoke.sh` (read-only by default).
- Needs the user: enable Developer options, USB debugging or Wireless debugging, `adb devices` shows the phone, run `smoke.sh`.
- Next, host side, ordered (items 1 and 2 done in session 2): (1) agent: `Platform::Android`, `DeviceTarget`, `[devices]` config, `validate_tool_list` on the Android slice, a `--target phone` flag; (2) measure on the phone: adb round trip, `uiautomator dump` time, `screencap` time, swipe latency, `input` process cost; (3) a recording mode (`nf-exec-android --record`, off by default, writes only trees and action logs under `~/nightfoll-data/android/`, never to git, with screenshots opt-in) to collect real feed trees; (4) first live trial: "open Instagram", "swipe up", "go back", then a supervised like.
- Exit: the agent runs a 10-step phone task by voice or text through `nf-exec-android`, every call logged, no stuck touch, no real action outside the trial.

**Phase 1: the Android app (Kotlin).** Ordered work, protocol and risks: `docs/design/android-app-phase1.md`.
- Modules: `app` (onboarding and permissions), `a11y` (AccessibilityService: tree mapper, gesture dispatcher, global actions, screenshots, event stream), `voice` (push to talk tile, foreground microphone service, VAD, Opus, optional wake word), `link` (WebSocket client, pairing, reconnect), `tools` (the 19 tools with the exact JSON results of `exec/android`), `fallback` (fast path, offline notice).
- Onboarding asks, in this order, with a plain reason for each: accessibility (with the restricted-settings walkthrough of section 2.2), microphone, notifications (for the foreground service), battery optimisation exemption, optional assistant role, and shows the privacy notice about the system warning for non-accessibility tools. It then detects the device profile and tells the host.
- Conformance: the same golden fixtures drive both implementations. `exec/android/tests/fixtures/*.xml` and the expected `ui_tree` text become shared golden files; the app's node mapper must produce the same lines (JVM unit tests on a recorded node dump), and `executor.rs` runs against the app through `--link` the way it runs against the fake phone.
- Exit: install on the user's phone, grant permissions, say "open YouTube, next video, like it", all three verified, link survives Wi-Fi roaming.

**Phase 2: doomscroll and social skills.**
- `nf-screen`: `checked` on `Element`, the affordances of section 6.3, fixtures from real recordings plus the synthetic ones, held-out apps for the classifier test.
- `nf-screen::skills`: `FeedAdvance`, `FeedLike`, `FeedSave`, `FeedFollow`, `FeedComment`, `FeedShare` step machines with the simulator in `tests/common/sim.rs` extended by the fake phone state machine (`exec/android/src/mock_phone.rs` already toggles like and advances the video).
- `nf-safety`: Android protected surfaces, `confirm_social_write`, per-session caps.
- Fast path: feed words, session state, dwell timer.
- Exit: a 30-minute timed session on each of two apps with zero double-likes, zero unverified successes reported as done, and every ask-first action asked.

**Phase 3: training.**
- Measure the grounder on phone screens first; build the planner conversion and synthetic phone intents; train a planner v3 candidate with the Android tool list on the Vast box under the training supervisor; compare against W on the macOS, Windows and Android sealed sets with the paired rule; decide the single-versus-two adapter question; evaluate on AndroidWorld or AndroidLab on the Mac emulator.
- Later: on-device small models and a wake word.

## 9. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| Play policy forbids the agent on the Accessibility API | no Play listing | sideload only (decided) |
| Android 16 Advanced Protection or sensitive-view blanking | service blocked or screens look empty | detect in `device_info`, say so, grounder fallback on pixels |
| Restricted settings flow confusing | user cannot enable the service | scripted walkthrough, runbook with screenshots from the real phone |
| Vendor background kills (Samsung, Xiaomi) | link and microphone die | exemption instructions per vendor, foreground service, reconnect with state |
| Feed apps change labels | like detection breaks | position and state features, real fixtures, canary check at session start ("I could not find the like button, so I will only scroll") |
| Automated engagement against app terms | account limits | user-commanded actions only, caps, no autonomous liking |
| Double-tap or path timing over ADB | flaky gestures in phase 0 | documented; exact in the app |
| Wi-Fi off by an agent command on wireless ADB | session cut | `system_toggle` not offered on Android; the spec rule already asks |
| Always-on microphone drain and privacy | battery, trust | push to talk default, wake word opt-in, visible notification, nothing stored |

## 10. Files in this change

- `exec/android/` the phase 0 executor and its tests (`cargo test`, `cargo clippy --all-targets -- -D warnings`).
- `spec/tools.json` (generated by `exec/android/scripts/gen_spec.py`), `spec/proposals/os_terms_android.json`.

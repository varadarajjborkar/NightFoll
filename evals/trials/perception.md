# User trial: live screen perception on the real Mac

Nothing here has run against the real screen. Every step below posts real input or opens windows, so schedule a window. The agent never starts a capture by itself in tests; in this trial it does.

What you will see: macOS shows its purple "screen is being recorded" indicator while the agent runs (ScreenCaptureKit, 10 fps ceiling, low resolution, nothing saved). If you do not want that, set `[perception] stream = false`; refs and the `[screen]` block still work, only the change events and settle waits go.

## Setup (5 minutes)

1. Build the executor and agent: `cd exec/mac && swift build -c release` and `cd agent && cargo build --release -p nightfoll-agent`.
2. Permissions: the terminal that runs the agent needs Screen Recording and Accessibility (already granted). Check without prompting: `exec/mac/.build/release/nf-exec-mac --permissions`.
3. Planner host `holo` on http://192.168.1.20:8081 (also the grounder). Start the REPL with the executor and `--json` so the report shows the perception counters:
   `agent/target/release/nightfoll-agent --planner-url http://192.168.1.20:8081 --planner-model holo --json repl`
   (your usual config file works too; `[perception]` is on by default, see `agent/config.example.toml`).
4. For the profile picker: quit Chrome first, and make sure at least two Chrome profiles exist (a Guest profile does not count).
5. For WhatsApp: open WhatsApp Desktop and put it in front yourself (the agent must not be the one to bring it up in this trial, so you test the chat list, not the launch).

## Requests

Type or say each one. Note what happened and the `perception` object of the JSON report (`rounds`, `events`, `settled`, `target`, `block_tokens`, `reads`, `ms`).

| # | Request | Setup | Pass when |
|---|---|---|---|
| 1 | "open chrome" | Chrome quit, shows its profile picker | Chrome opens, the agent then asks which profile (names them), and does not click anything; `rounds` 2, `block_tokens` under 1500 |
| 2 | "pick the first profile" (or the profile name) | picker still up | that profile opens, no planner call (`route` = screen target, `target` = ref) |
| 3 | "open the chat named me" | WhatsApp in front, a chat called "Me" | the Me chat opens; no `app_focus`, no error |
| 4 | "open any chat" | same | the first chat row opens |
| 5 | "open the second chat" and "open the last chat" | same | the second visible row; the last row of the visible list |
| 6 | "open the chat named zzz" | no such chat | no click happens by ref; the grounder tries (`target` = vision) or the agent says it cannot find it; nothing wrong is opened |
| 7 | "click the search field" in any app with one | any | focus moves to the field; `target` = ref |
| 8 | "click the blue rocket icon" | an app without one | no click lands on a wrong control (a vision click on a made-up target is a failure; note what it clicked) |
| 9 | play a video in the browser, then "turn the volume down" | video playing | the volume request is the fast path and finishes with no extra screen reads (`perception` absent from the report) |
| 10 | send yourself a notification (Messages from another device, or `osascript -e 'display notification "hi" with title "t"'`), then say "what is on the screen" | any | the answer mentions the notification (`new: notification`) |
| 11 | start a video, then "click the pause button" in the player | video visible | the click happens; the loop does not wait for the video to stop (`settled` 1, `ms` under 3000) |
| 12 | "open the downloads folder" then "click the first file" | Finder | the first file row is selected |

## Measurements to record

- `perception_poll` cost: in the JSON report `reads` and `ms` for requests 1, 3 and 12. Expect `ui_tree` 20 to 150 ms; a chat list with hundreds of rows can take longer (the agent reads at most 400 nodes).
- CPU while idle: with the agent in the REPL and the screen still, `top -pid $(pgrep nf-exec-mac)` should stay near 0 percent; while a video plays near a few percent (the detector masks the video region).
- Whether the indicator appears at start-up of the agent (it does by design: the first poll starts the stream) and goes away about 10 minutes after the last request.
- Accessibility quality: for 1 and 3 save the output of `ui_tree` (use the executor directly: `nf-exec-mac` over MCP, call `ui_tree`) and check the picker buttons and chat rows have labels. If WhatsApp rows come back without labels, note the element roles; the row label is built from the text inside the row.
- Chrome: the first `ui_tree` of a freshly started Chrome may come back almost empty; the executor then sets `AXManualAccessibility` once and reads again (Chrome may stay slightly slower to render accessibility data afterwards; quit and relaunch Chrome to undo).

## Failure modes to look for

- A click on the wrong chat or profile (note which labels the element list had: the prompt text is not logged, so read it from the planner host's own request log; labels never go to the JSONL telemetry).
- The agent keeps asking questions after the picker is gone (the stream missed the close event; note the app and window title).
- The settle wait feels long: look at `perception.ms`; the caps are `settle_cap_ms` 2500 and `launch_wait_ms` 1500.
- Safety: a click on Keychain Access or System Settings Privacy panes through "click unlock" must be refused with `floor.protected_surface`.

## Cleanup

Quit Chrome and WhatsApp if you opened them for the trial. Nothing is stored: the agent keeps screen state in memory only.

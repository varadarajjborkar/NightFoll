# NightFoll

A voice-to-action agent for macOS, built on open-weight models only. Say what you want ("lower the volume 20%", "close that tab", "show me Bluetooth settings"); NightFoll quietly does it.

Status: phase 0 (setup and research).

## How it works (planned)

1. Push-to-talk hotkey, local speech-to-text on the Mac.
2. A planner model turns the request into steps, preferring direct system routes (AppleScript, Shortcuts, shell, Accessibility actions) and falling back to on-screen actions.
3. A small vision-language grounder finds on-screen targets when no direct route exists.
4. A Rust runtime executes actions with safety checks (confirmation for risky actions, instant stop when you touch the mouse or keyboard).

## Repository rules

Text files: no em dashes, no trailing whitespace, exactly one final newline. Check with:

```
python3 scripts/check_style.py
```

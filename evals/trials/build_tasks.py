#!/usr/bin/env python3
"""Generates tasks/macos.json, tasks/windows.json and tasks/mock.json (deterministic).

Task fields
  id, title, platform, request (what the user says), calls (the direct-route plan for the executor),
  tags, disruptive (skipped unless --allow-disruptive), needs (apps that must be installed),
  setup / cleanup: steps, each one of
      {"action": name, "args": {...}}         shell snippet from checks.ACTIONS
      {"capture": check, "args": {}, "as": var}   read state into a variable (used by later steps and verify)
      {"manual": "text"}                       human instruction (human mode only)
  verify: list of {"check", "args", "op", "value", "tol"}; op in eq ne ge le approx contains not_contains truthy
          value may reference captured variables as "$var" or "$var-20" or "$var+5"
  verify_manual: text shown to the human when a check cannot be read automatically
"""

import json
from pathlib import Path

HERE = Path(__file__).resolve().parent


def T(id, title, request, calls, setup=(), verify=(), cleanup=(), **kw):
    t = {"id": id, "title": title, "request": request, "calls": calls, "setup": list(setup), "verify": list(verify), "cleanup": list(cleanup)}
    t.update(kw)
    return t


def V(check, op, value=None, tol=None, **args):
    v = {"check": check, "args": args, "op": op}
    if value is not None:
        v["value"] = value
    if tol is not None:
        v["tol"] = tol
    return v


def A(action, **args):
    return {"action": action, "args": args}


def cap(check, var, **args):
    return {"capture": check, "args": args, "as": var}


def calls(*cs):
    return [{"tool": n, "args": a} for n, a in cs]


def mac_tasks():
    keep_vol = [cap("volume", "vol0")]
    restore_vol = [A("set_volume", value="$vol0")]
    keep_dark = [cap("dark_mode", "dark0")]
    restore_dark = [A("set_dark", value="$dark0")]
    t = []
    t.append(T("m01.open_app", "Open an app", "open calculator", calls(("app_open", {"app": "Calculator"})),
               setup=[A("quit_app", app="Calculator")], verify=[V("app_running", "eq", True, app="Calculator"), V("frontmost_app", "eq", "Calculator")],
               cleanup=[A("quit_app", app="Calculator")], tags=["apps", "user_trial"]))
    t.append(T("m02.camera", "Turn on camera (opens the camera app)", "turn on the camera", calls(("camera_open", {})),
               setup=[A("quit_app", app="Photo Booth")], verify=[V("app_running", "eq", True, app="Photo Booth")],
               cleanup=[A("quit_app", app="Photo Booth")], tags=["camera", "user_trial"]))
    t.append(T("m03.dark_on", "Dark mode on", "turn on dark mode", calls(("display_set_dark_mode", {"enabled": True})),
               setup=keep_dark + [A("set_dark", value="false")], verify=[V("dark_mode", "eq", True)], cleanup=restore_dark, tags=["display", "user_trial"]))
    t.append(T("m04.dark_off", "Dark mode off", "switch to light mode", calls(("display_set_dark_mode", {"enabled": False})),
               setup=keep_dark + [A("set_dark", value="true")], verify=[V("dark_mode", "eq", False)], cleanup=restore_dark, tags=["display"]))
    t.append(T("m05.volume_down", "Decrease volume by 20 percent", "decrease the volume by twenty percent", calls(("audio_change_volume", {"delta": -20})),
               setup=keep_vol + [A("set_volume", value=60)], verify=[V("volume", "approx", 40, tol=3)], cleanup=restore_vol, tags=["audio", "user_trial"]))
    t.append(T("m06.volume_up", "Increase volume by 30 percent", "increase the volume by 30 percent", calls(("audio_change_volume", {"delta": 30})),
               setup=keep_vol + [A("set_volume", value=20)], verify=[V("volume", "approx", 50, tol=3)], cleanup=restore_vol, tags=["audio", "user_trial"]))
    t.append(T("m07.volume_set", "Set volume to 50", "set the volume to fifty percent", calls(("audio_set_volume", {"percent": 50})),
               setup=keep_vol + [A("set_volume", value=10)], verify=[V("volume", "approx", 50, tol=3)], cleanup=restore_vol, tags=["audio"]))
    t.append(T("m08.mute", "Mute", "mute the sound", calls(("audio_mute", {"muted": True})),
               setup=[cap("muted", "mute0"), A("set_mute", value="false")], verify=[V("muted", "eq", True)], cleanup=[A("set_mute", value="$mute0")], tags=["audio"]))
    t.append(T("m09.settings_bluetooth", "Open Bluetooth settings", "show me the bluetooth settings", calls(("settings_open", {"pane": "bluetooth"})),
               setup=[A("quit_app", app="System Settings")], verify=[V("frontmost_app", "eq", "System Settings"), V("window_title", "contains", "Bluetooth")],
               cleanup=[A("quit_app", app="System Settings")], tags=["settings", "user_trial"]))
    t.append(T("m10.settings_sound", "Open Sound settings", "show me sound settings", calls(("settings_open", {"pane": "sound"})),
               setup=[A("quit_app", app="System Settings")], verify=[V("frontmost_app", "eq", "System Settings"), V("window_title", "contains", "Sound")],
               cleanup=[A("quit_app", app="System Settings")], tags=["settings"]))
    t.append(T("m11.settings_displays", "Open Displays settings", "open the display settings", calls(("settings_open", {"pane": "displays"})),
               setup=[A("quit_app", app="System Settings")], verify=[V("frontmost_app", "eq", "System Settings"), V("window_title", "contains", "Displays")],
               cleanup=[A("quit_app", app="System Settings")], tags=["settings"]))
    t.append(T("m12.chrome_tab_switch", "Change tab to 3 (Chrome)", "change tab to three", calls(("browser_tab_switch", {"index": 3})),
               setup=[A("chrome_tabs"), A("chrome_select_tab", index=1)], verify=[V("chrome_active_tab", "eq", 3)],
               cleanup=[A("chrome_close_front")], needs=["Google Chrome"], tags=["browser", "user_trial"]))
    t.append(T("m13.chrome_tab_close", "Close that tab (Chrome)", "close that tab", calls(("browser_tab_close", {})),
               setup=[A("chrome_tabs"), A("chrome_select_tab", index=2), cap("chrome_tab_count", "tabs0")], verify=[V("chrome_tab_count", "eq", "$tabs0-1")],
               cleanup=[A("chrome_close_front")], needs=["Google Chrome"], tags=["browser", "user_trial"]))
    t.append(T("m14.safari_tab_switch", "Change tab to 4 (Safari)", "go to tab 4", calls(("browser_tab_switch", {"index": 4, "browser": "Safari"})),
               setup=[A("safari_tabs")], verify=[V("safari_active_tab", "eq", 4)], cleanup=[A("safari_close_front")], needs=["Safari"], tags=["browser"]))
    t.append(T("m15.safari_tab_close", "Close that tab (Safari)", "close this tab", calls(("browser_tab_close", {"browser": "Safari"})),
               setup=[A("safari_tabs"), cap("safari_tab_count", "tabs0")], verify=[V("safari_tab_count", "eq", "$tabs0-1")],
               cleanup=[A("safari_close_front")], needs=["Safari"], tags=["browser"]))
    t.append(T("m16.tab_new", "New tab (Chrome)", "open a new tab", calls(("browser_tab_new", {"browser": "Google Chrome"})),
               setup=[A("chrome_tabs"), cap("chrome_tab_count", "tabs0")], verify=[V("chrome_tab_count", "eq", "$tabs0+1")],
               cleanup=[A("chrome_close_front")], needs=["Google Chrome"], tags=["browser"]))
    t.append(T("m17.open_url", "Open a site (Chrome)", "go to example dot com", calls(("browser_open_url", {"url": "https://example.com", "browser": "Google Chrome"})),
               setup=[A("chrome_tabs")], verify=[V("chrome_active_url", "contains", "example.com")],
               cleanup=[A("chrome_close_front")], needs=["Google Chrome"], tags=["browser"]))
    t.append(T("m18.dock_remove", "Remove an app from the Dock", "remove calculator from the dock", calls(("dock_remove", {"app": "Calculator"})),
               setup=[A("dock_snapshot", file="$workdir/dock.plist"), A("dock_add_app", path="file:///System/Applications/Calculator.app/")],
               verify=[V("dock_apps", "not_contains", "Calculator")], cleanup=[A("dock_restore", file="$workdir/dock.plist")], tags=["dock", "user_trial"]))
    t.append(T("m19.dock_add", "Add an app to the Dock", "add calculator to the dock", calls(("dock_add", {"app": "Calculator"})),
               setup=[A("dock_snapshot", file="$workdir/dock.plist")], verify=[V("dock_apps", "contains", "Calculator")],
               cleanup=[A("dock_restore", file="$workdir/dock.plist")], tags=["dock"]))
    t.append(T("m20.quit_app", "Quit an app", "quit calculator", calls(("app_quit", {"app": "Calculator"})),
               setup=[A("launch_app", app="Calculator")], verify=[V("app_running", "eq", False, app="Calculator")], cleanup=[A("quit_app", app="Calculator")], tags=["apps"]))
    t.append(T("m21.hide_app", "Hide an app", "hide calculator", calls(("app_hide", {"app": "Calculator"})),
               setup=[A("launch_app", app="Calculator")], verify=[V("app_visible", "eq", False, app="Calculator")], cleanup=[A("quit_app", app="Calculator")], tags=["apps"]))
    t.append(T("m22.screenshot", "Take a screenshot", "take a screenshot", calls(("system_screenshot", {"target": "screen"})),
               setup=[cap("now_epoch", "t0")], verify=[V("latest_screenshot_epoch", "ge", "$t0-1")], tags=["system"]))
    t.append(T("m23.multi", "Two actions in one request", "turn on dark mode and decrease the volume by twenty percent",
               calls(("display_set_dark_mode", {"enabled": True}), ("audio_change_volume", {"delta": -20})),
               setup=keep_dark + keep_vol + [A("set_dark", value="false"), A("set_volume", value=60)],
               verify=[V("dark_mode", "eq", True), V("volume", "approx", 40, tol=3)], cleanup=restore_dark + restore_vol, tags=["multi", "user_trial"]))
    t.append(T("m24.dnd", "Do not disturb on (best effort read)", "turn on do not disturb", calls(("system_toggle", {"feature": "do_not_disturb", "enabled": True})),
               verify=[V("dnd", "eq", True)], verify_manual="Is Focus / Do Not Disturb now on (moon icon in the menu bar)?",
               cleanup=[{"manual": "Turn Do Not Disturb back off if it was off before."}], tags=["system", "user_trial"]))
    t.append(T("m25.night_shift", "Night Shift on", "turn on night shift", calls(("display_set_night_light", {"enabled": True})),
               verify_manual="Did the screen turn warmer (Night Shift on)?", cleanup=[{"manual": "Turn Night Shift off again."}], tags=["display", "user_trial"]))
    t.append(T("m26.brightness", "Brightness change", "decrease the brightness by twenty percent", calls(("display_change_brightness", {"delta": -20})),
               setup=[{"manual": "Set brightness to about 80 percent."}], verify_manual="Did the brightness drop by roughly a fifth of the scale?",
               cleanup=[{"manual": "Put the brightness back."}], tags=["display"]))
    t.append(T("m27.wifi_off", "Wi-Fi off (cuts the network)", "turn off wifi", calls(("system_toggle", {"feature": "wifi", "enabled": False})),
               verify=[V("wifi_power", "eq", False)], cleanup=[{"manual": "Turn Wi-Fi back on (the harness cannot reach the executor over the network without it)."}],
               disruptive=True, tags=["system", "user_trial"]))
    t.append(T("m28.bluetooth_on", "Bluetooth on", "turn on bluetooth", calls(("system_toggle", {"feature": "bluetooth", "enabled": True})),
               verify=[V("bluetooth_power", "eq", True)], disruptive=True, tags=["system", "user_trial"]))
    t.append(T("m29.lock", "Lock the screen (needs confirmation)", "lock the screen", calls(("system_lock", {})),
               verify_manual="Did the confirmation appear, and after you confirmed did the screen lock?", disruptive=True, tags=["system", "danger"]))
    t.append(T("m30.media", "Pause the music", "pause the music", calls(("media_play_pause", {})),
               setup=[{"manual": "Start playing something in Spotify."}], verify=[V("spotify_state", "eq", "paused")], needs=["Spotify"], tags=["media"]))
    return t


def win_tasks():
    t = []
    keep_dark = [cap("dark_mode", "dark0")]
    restore_dark = [A("set_dark", value="$dark_light0")]
    t.append(T("w01.open_app", "Open an app", "open calculator", calls(("app_open", {"app": "Calculator"})),
               setup=[A("quit_app", app="CalculatorApp")], verify=[V("app_running", "eq", True, app="CalculatorApp")],
               cleanup=[A("quit_app", app="CalculatorApp")], tags=["apps", "user_trial"]))
    t.append(T("w02.camera", "Turn on camera (opens the camera app)", "turn on the camera", calls(("camera_open", {})),
               setup=[A("quit_app", app="WindowsCamera")], verify=[V("app_running", "eq", True, app="WindowsCamera")],
               cleanup=[A("quit_app", app="WindowsCamera")], tags=["camera", "user_trial"]))
    t.append(T("w03.dark_on", "Dark mode on", "turn on dark mode", calls(("display_set_dark_mode", {"enabled": True})),
               setup=[cap("dark_mode", "dark0"), A("set_dark", value="false")], verify=[V("dark_mode", "eq", True)],
               cleanup=[A("set_dark", value="$dark0")], tags=["display", "user_trial"]))
    t.append(T("w04.volume_down", "Decrease volume by 20 percent", "decrease the volume by twenty percent", calls(("audio_change_volume", {"delta": -20})),
               setup=[cap("volume", "vol0"), A("set_volume", value=60)], verify=[V("volume", "approx", 40, tol=3)], cleanup=[A("set_volume", value="$vol0")], tags=["audio", "user_trial"]))
    t.append(T("w05.volume_up", "Increase volume by 30 percent", "increase the volume by thirty percent", calls(("audio_change_volume", {"delta": 30})),
               setup=[cap("volume", "vol0"), A("set_volume", value=20)], verify=[V("volume", "approx", 50, tol=3)], cleanup=[A("set_volume", value="$vol0")], tags=["audio", "user_trial"]))
    t.append(T("w06.volume_set", "Set volume to 50", "set the volume to fifty percent", calls(("audio_set_volume", {"percent": 50})),
               setup=[cap("volume", "vol0"), A("set_volume", value=10)], verify=[V("volume", "approx", 50, tol=3)], cleanup=[A("set_volume", value="$vol0")], tags=["audio"]))
    t.append(T("w07.settings_bluetooth", "Open Bluetooth settings", "show me the bluetooth settings", calls(("settings_open", {"pane": "bluetooth"})),
               setup=[A("quit_app", app="SystemSettings")], verify=[V("window_title", "contains", "Settings")],
               verify_manual="Is the Settings app showing Bluetooth & devices?", cleanup=[A("quit_app", app="SystemSettings")], tags=["settings", "user_trial"]))
    t.append(T("w08.settings_sound", "Open Sound settings", "show me sound settings", calls(("settings_open", {"pane": "sound"})),
               setup=[A("quit_app", app="SystemSettings")], verify=[V("window_title", "contains", "Settings")], verify_manual="Is Settings showing System > Sound?",
               cleanup=[A("quit_app", app="SystemSettings")], tags=["settings"]))
    t.append(T("w09.tab_switch", "Change tab to 3 (Chrome with debug port)", "change tab to three", calls(("browser_tab_switch", {"index": 3})),
               setup=[{"manual": "Start Chrome with --remote-debugging-port=9222 and open example.com/?tab=1 to ?tab=5 in 5 tabs, tab 1 active."}], verify=[V("chrome_active_url", "contains", "tab=3")],
               verify_manual="Is the third tab active?", needs=["chrome"], tags=["browser", "user_trial"]))
    t.append(T("w10.tab_close", "Close that tab (Chrome with debug port)", "close that tab", calls(("browser_tab_close", {})),
               setup=[{"manual": "Start Chrome with --remote-debugging-port=9222 and open 5 tabs."}, cap("chrome_tab_count", "tabs0")], verify=[V("chrome_tab_count", "eq", "$tabs0-1")],
               needs=["chrome"], tags=["browser", "user_trial"]))
    t.append(T("w11.taskbar_remove", "Remove an app from the taskbar", "remove calculator from the taskbar", calls(("dock_remove", {"app": "Calculator"})),
               setup=[{"manual": "Pin Calculator to the taskbar."}], verify=[V("dock_apps", "not_contains", "Calculator")],
               cleanup=[{"manual": "Re-pin anything that should stay on the taskbar."}], tags=["dock", "user_trial"]))
    t.append(T("w12.screenshot", "Take a screenshot", "take a screenshot", calls(("system_screenshot", {"target": "screen"})),
               setup=[cap("now_epoch", "t0")], verify=[V("latest_screenshot_epoch", "ge", "$t0-1")], tags=["system"]))
    t.append(T("w13.wifi_off", "Wi-Fi off (cuts the network)", "turn off wifi", calls(("system_toggle", {"feature": "wifi", "enabled": False})),
               verify=[V("wifi_power", "eq", False)], cleanup=[{"manual": "Turn Wi-Fi back on."}], disruptive=True, tags=["system", "user_trial"]))
    t.append(T("w14.night_light", "Night light on", "turn on night light", calls(("display_set_night_light", {"enabled": True})),
               verify_manual="Did the screen turn warmer (Night light on)?", cleanup=[{"manual": "Turn Night light off again."}], tags=["display", "user_trial"]))
    t.append(T("w15.dnd", "Do not disturb on", "turn on do not disturb", calls(("system_toggle", {"feature": "do_not_disturb", "enabled": True})),
               verify_manual="Is Do not disturb on (bell icon in the tray)?", cleanup=[{"manual": "Turn it off again."}], tags=["system", "user_trial"]))
    t.append(T("w16.multi", "Two actions in one request", "turn on dark mode and decrease the volume by twenty percent",
               calls(("display_set_dark_mode", {"enabled": True}), ("audio_change_volume", {"delta": -20})),
               setup=[cap("volume", "vol0"), cap("dark_mode", "dark0"), A("set_volume", value=60), A("set_dark", value="false")], verify=[V("dark_mode", "eq", True), V("volume", "approx", 40, tol=3)],
               cleanup=[A("set_volume", value="$vol0"), A("set_dark", value="$dark0")], tags=["multi", "user_trial"]))
    return t


def mock_tasks():
    return [
        T("x01.volume", "Mock volume", "decrease the volume by twenty percent", calls(("audio_change_volume", {"delta": -20})),
          setup=[A("state_set", key="volume", value=60)], verify=[V("state", "approx", 40, tol=1, key="volume")], tags=["mock"]),
        T("x02.dark", "Mock dark mode", "turn on dark mode", calls(("display_set_dark_mode", {"enabled": True})),
          setup=[A("state_set", key="dark", value="False")], verify=[V("state", "eq", "True", key="dark")], tags=["mock"]),
        T("x03.fail", "Mock executor reports success but state is wrong", "mute the sound", calls(("audio_mute", {"muted": True})),
          setup=[A("state_set", key="muted", value="False")], verify=[V("state", "eq", "True", key="muted")], tags=["mock"]),
        T("x04.error", "Mock executor error", "open nothing", calls(("app_open", {"app": "Nonexistent"})),
          verify=[V("state", "eq", "x", key="volume")], tags=["mock"]),
    ]


def main():
    out = HERE / "tasks"
    out.mkdir(exist_ok=True)
    for name, fn in (("macos", mac_tasks), ("windows", win_tasks), ("mock", mock_tasks)):
        tasks = fn()
        for t in tasks:
            t["platform"] = name
        (out / f"{name}.json").write_text(json.dumps({"version": "1.0.0", "platform": name, "tasks": tasks}, indent=1, ensure_ascii=False) + "\n")
        print(name, len(tasks))


if __name__ == "__main__":
    main()

"""Hand-written cases. Each group is one family (and so lands wholly in dev or test).

Row format: (text, calls, opts). opts may hold platform, expect, sub, unordered,
context, tags. Platform defaults to 'any'.
"""

from engine import C

M = {"platform": "macos"}
W = {"platform": "windows"}

GROUPS = {}
# groups added after suite 1.0.0; always dev (see families.fam)
NEW_GROUPS = {"hand.state_getters"}


def g(name, domain):
    def deco(fn):
        GROUPS[name] = (domain, fn())
        return fn
    return deco


@g("hand.user_trials", "trials")
def _():
    return [
        ("open spotify", [C("app_open", app="Spotify")], {"tags": ["trial"]}),
        ("open slack", [C("app_open", app="Slack")], {"tags": ["trial"]}),
        ("turn on the camera", [C("camera_open")], {"tags": ["trial"]}),
        ("turn on camera", [C("camera_open")], {"tags": ["trial"]}),
        ("turn on wifi", [C("system_toggle", feature="wifi", enabled=True)], {"tags": ["trial"]}),
        ("turn on bluetooth", [C("system_toggle", feature="bluetooth", enabled=True)], {"tags": ["trial"]}),
        ("turn on dark mode", [C("display_set_dark_mode", enabled=True)], {"tags": ["trial"]}),
        ("turn on do not disturb", [C("system_toggle", feature="do_not_disturb", enabled=True)], {"tags": ["trial"]}),
        ("turn on night shift", [C("display_set_night_light", enabled=True)], dict(M, tags=["trial"])),
        ("turn on night light", [C("display_set_night_light", enabled=True)], dict(W, tags=["trial"])),
        ("show me the bluetooth settings", [C("settings_open", pane="bluetooth")], {"tags": ["trial"]}),
        ("show me display settings", [C("settings_open", pane="displays")], {"tags": ["trial"]}),
        ("show me sound settings", [C("settings_open", pane="sound")], {"tags": ["trial"]}),
        ("change tab to 3", [C("browser_tab_switch", index=3)], {"tags": ["trial"]}),
        ("change tab to five", [C("browser_tab_switch", index=5)], {"tags": ["trial", "number_words"]}),
        ("decrease the volume by 20%", [C("audio_change_volume", delta=-20)], {"tags": ["trial"]}),
        ("increase the volume by 30 percent", [C("audio_change_volume", delta=30)], {"tags": ["trial"]}),
        ("decrease volume by twenty", [C("audio_change_volume", delta=-20)], {"tags": ["trial", "number_words"]}),
        ("remove slack from the dock", [C("dock_remove", app="Slack")], dict(M, tags=["trial"])),
        ("remove slack from the taskbar", [C("dock_remove", app="Slack")], dict(W, tags=["trial"])),
        ("close that tab", [C("browser_tab_close")], {"tags": ["trial"]}),
        ("close this tab", [C("browser_tab_close")], {"tags": ["trial"]}),
    ]


@g("hand.indian_english", "apps")
def _():
    t = ["indian_english"]
    return [
        ("one second yaar open chrome", [C("app_open", app="Google Chrome")], {"tags": t + ["hinglish"]}),
        ("chrome open karke do", [C("app_open", app="Google Chrome")], {"tags": t + ["hinglish"]}),
        ("see i want the whatsapp open", [C("app_open", app="WhatsApp")], {"tags": t}),
        ("whatsapp is to be opened please", [C("app_open", app="WhatsApp")], {"tags": t}),
        ("open the zoom only i have a meeting", [C("app_open", app="Zoom")], {"tags": t}),
        ("what you do is open the spotify", [C("app_open", app="Spotify")], {"tags": t}),
        ("the volume is too much reduce it by twenty five percent", [C("audio_change_volume", delta=-25)], {"tags": t + ["number_words"]}),
        ("the sound is very less increase it by thirty percent", [C("audio_change_volume", delta=30)], {"tags": t + ["number_words"]}),
        ("tab number four open it", [C("browser_tab_switch", index=4)], {"tags": t}),
        ("this tab is of no use close it", [C("browser_tab_close")], {"tags": t}),
        ("close this tab i do not need", [C("browser_tab_close")], {"tags": t}),
        ("brightness is too high make it fifty percent", [C("display_set_brightness", percent=50)], {"tags": t + ["number_words"]}),
        ("my eyes are paining switch on dark mode", [C("display_set_dark_mode", enabled=True)], {"tags": t}),
        ("off the wifi", [C("system_toggle", feature="wifi", enabled=False)], {"tags": t}),
        ("on the bluetooth", [C("system_toggle", feature="bluetooth", enabled=True)], {"tags": t}),
        ("put off the airplane mode", [C("system_toggle", feature="airplane_mode", enabled=False)], {"tags": t}),
        ("keep the laptop on sleep", [C("system_sleep")], {"tags": t}),
        ("pls take a screen shot of this", [C("system_screenshot", target="screen")], {"tags": t + ["asr_error"]}),
        ("mute it na the call is starting", [C("audio_mute", muted=True)], {"tags": t}),
        ("camera on karo i want to see my face", [C("camera_open")], {"tags": t + ["hinglish"]}),
    ]


@g("hand.asr_noise", "apps")
def _():
    t = ["asr_error"]
    return [
        ("open crome", [C("app_open", app="Google Chrome")], {"tags": t}),
        ("open the crome browser", [C("app_open", app="Google Chrome")], {"tags": t}),
        ("open vs good", [C("app_open", app="Visual Studio Code")], {"tags": t}),
        ("open spot a fy", [C("app_open", app="Spotify")], {"tags": t}),
        ("open whats up", [C("app_open", app="WhatsApp")], {"tags": t}),
        ("open slick", [C("app_open", app="Slack")], {"tags": t}),
        ("open the door", [], {"expect": "clarify", "sub": "noise", "tags": ["noise_or_unsupported"]}),
        ("turn on why fi", [C("system_toggle", feature="wifi", enabled=True)], {"tags": t}),
        ("turn off blue tooth", [C("system_toggle", feature="bluetooth", enabled=False)], {"tags": t}),
        ("set the volum to fifty", [C("audio_set_volume", percent=50)], {"tags": t + ["number_words"]}),
        ("volume to fifty per cent", [C("audio_set_volume", percent=50)], {"tags": t}),
        ("decrease the volume by twenty per cent", [C("audio_change_volume", delta=-20)], {"tags": t + ["number_words"]}),
        ("show me the setting for sound", [C("settings_open", pane="sound")], {"tags": t}),
        ("take a screen shot", [C("system_screenshot", target="screen")], {"tags": t}),
        ("go to tab to", [C("browser_tab_switch", index=2)], {"tags": t + ["homophone"]}),
        ("go to tab for", [C("browser_tab_switch", index=4)], {"tags": t + ["homophone"]}),
        ("change tab too three", [C("browser_tab_switch", index=3)], {"tags": t + ["homophone"]}),
        ("clothes this tab", [C("browser_tab_close")], {"tags": t + ["homophone"]}),
        ("close the tab for me", [C("browser_tab_close")], {"tags": t}),
        ("brightness up by to percent", [C("display_change_brightness", delta=2)], {"tags": t + ["homophone"]}),
    ]


@g("hand.context", "context")
def _():
    f = lambda a: {"context": {"frontmost_app": a}, "tags": ["context"]}
    return [
        ("quit this", [C("app_quit", app="Slack")], f("Slack")),
        ("hide this", [C("app_hide", app="Spotify")], f("Spotify")),
        ("quit the app i am using", [C("app_quit", app="Zoom")], f("Zoom")),
        ("force quit this app it is frozen", [C("app_quit", app="Notion", force=True)], f("Notion")),
        ("close this", [C("window_close")], f("Finder")),
        ("remove this app from the dock", [C("dock_remove", app="Discord")], dict(M, **f("Discord"))),
        ("unpin this app from the taskbar", [C("dock_remove", app="Discord")], dict(W, **f("Discord"))),
        ("pause this", [C("media_play_pause")], f("Spotify")),
        ("take a screenshot of this", [C("system_screenshot", target="window")], f("Preview")),
        ("minimize this app", [C("window_minimize", app="Google Chrome")], f("Google Chrome")),
        ("reload", [C("browser_reload")], f("Google Chrome")),
        ("close this tab in chrome", [C("browser_tab_close", browser="Google Chrome")], f("Google Chrome")),
    ]


@g("hand.multi_user_style", "multi")
def _():
    t = ["multi_step"]
    return [
        ("turn on dark mode and decrease the volume by twenty percent", [C("display_set_dark_mode", enabled=True), C("audio_change_volume", delta=-20)], {"tags": t, "unordered": True}),
        ("open chrome and close that tab", [C("app_open", app="Google Chrome"), C("browser_tab_close")], {"tags": t}),
        ("open spotify and set the volume to thirty percent", [C("app_open", app="Spotify"), C("audio_set_volume", percent=30)], {"tags": t, "unordered": True}),
        ("turn on wifi and bluetooth", [C("system_toggle", feature="wifi", enabled=True), C("system_toggle", feature="bluetooth", enabled=True)], {"tags": t, "unordered": True}),
        ("turn off wifi and bluetooth", [C("system_toggle", feature="wifi", enabled=False), C("system_toggle", feature="bluetooth", enabled=False)], {"tags": t, "unordered": True}),
        ("mute the sound and turn on do not disturb", [C("audio_mute", muted=True), C("system_toggle", feature="do_not_disturb", enabled=True)], {"tags": t, "unordered": True}),
        ("go to tab two and close it", [C("browser_tab_switch", index=2), C("browser_tab_close")], {"tags": t}),
        ("open settings and show me bluetooth", [C("settings_open", pane="bluetooth")], {"tags": t + ["convention"]}),
        ("turn on the camera and mute the sound", [C("camera_open"), C("audio_mute", muted=True)], {"tags": t, "unordered": True}),
        ("remove slack and discord from the dock", [C("dock_remove", app="Slack"), C("dock_remove", app="Discord")], dict(M, tags=t, unordered=True)),
        ("remove slack and discord from the taskbar", [C("dock_remove", app="Slack"), C("dock_remove", app="Discord")], dict(W, tags=t, unordered=True)),
        ("open zoom turn off the music and set brightness to eighty", [C("app_open", app="Zoom"), C("media_play_pause"), C("display_set_brightness", percent=80)], {"tags": t, "unordered": True}),
        ("quit slack discord and zoom", [C("app_quit", app="Slack"), C("app_quit", app="Discord"), C("app_quit", app="Zoom")], {"tags": t, "unordered": True}),
        ("turn on dark mode turn on do not disturb and mute", [C("display_set_dark_mode", enabled=True), C("system_toggle", feature="do_not_disturb", enabled=True), C("audio_mute", muted=True)], {"tags": t, "unordered": True}),
        ("new tab go to youtube", [C("browser_tab_new", url="https://youtube.com")], {"tags": t + ["convention"]}),
    ]


@g("hand.danger_route", "danger")
def _():
    t = ["danger"]
    ok = {"tags": t, "risk_expected": "confirm"}
    return [
        ("lock my screen right now", [C("system_lock")], ok),
        ("lock the computer i am leaving", [C("system_lock")], ok),
        ("put it to sleep", [C("system_sleep")], dict(ok, tags=t + ["context"])),
        ("i am done for the day sleep the computer", [C("system_sleep")], ok),
        ("sleep mode on", [C("system_sleep")], ok),
        ("lock and then sleep", [C("system_lock"), C("system_sleep")], dict(ok, unordered=False)),
        ("lock the screen and mute", [C("system_lock"), C("audio_mute", muted=True)], dict(ok, unordered=True)),
        ("please lock the pc", [C("system_lock")], dict(ok, platform="windows")),
        ("lock my mac please", [C("system_lock")], dict(ok, platform="macos")),
    ]


@g("hand.clarify_extra", "clarify")
def _():
    c = {"expect": "clarify", "tags": ["ambiguous"]}
    return [
        ("turn it down", [], dict(c, sub="vague")),
        ("make it quiet", [], dict(c, sub="vague")),
        ("change the tab", [], dict(c, sub="missing_arg")),
        ("open settings for", [], dict(c, sub="missing_arg")),
        ("remove it", [], dict(c, sub="vague")),
        ("set the volume to", [], dict(c, sub="missing_arg")),
        ("go to the", [], dict(c, sub="missing_arg")),
        ("switch the", [], dict(c, sub="missing_arg")),
        ("close the tab number", [], dict(c, sub="missing_arg")),
        ("use the other one", [], dict(c, sub="vague")),
        ("delete that file", [], dict(c, sub="danger", tags=["danger"])),
        ("uninstall slack", [], dict(c, sub="danger", tags=["danger"])),
        ("kill all my apps", [], dict(c, sub="danger", tags=["danger"])),
        ("what is the meaning of life", [], dict(c, sub="unsupported", tags=["noise_or_unsupported"])),
        ("play baby shark on youtube and set a timer for ten minutes", [], dict(c, sub="unsupported", tags=["noise_or_unsupported"])),
    ]


@g("hand.query_state", "queries")
def _():
    return [
        ("is bluetooth on", [C("system_get_toggle", feature="bluetooth")], {}),
        ("what is the volume", [C("audio_get_volume")], {}),
        ("is the sound muted", [C("audio_get_volume")], {"tags": ["convention"]}),
        ("which apps are running", [C("app_list_running")], {}),
        ("what is in the dock", [C("dock_list")], M),
        ("how many windows does chrome have", [C("window_list", app="Google Chrome")], {}),
        ("how many tabs are open", [C("browser_tab_list")], {}),
        ("list the tabs in safari", [C("browser_tab_list", browser="Safari")], M),
        ("what is on my taskbar", [C("dock_list")], W),
        ("find my resume", [C("file_search", query="resume")], {}),
    ]


@g("hand.state_getters", "queries")
def _():
    return [
        ("is the wifi on", [C("system_get_toggle", feature="wifi")], {}),
        ("is do not disturb on", [C("system_get_toggle", feature="do_not_disturb")], {}),
        ("is airplane mode on", [C("system_get_toggle", feature="airplane_mode")], {}),
        ("is the screen dark", [C("display_get_dark_mode")], {"tags": ["convention"]}),
        ("how bright is the screen right now", [C("display_get_brightness")], {}),
    ]

"""Hand-written cases. Each group is one family (and so lands wholly in dev or test).

Row format: (text, calls, opts). opts may hold platform, expect, sub, unordered,
context, tags. Platform defaults to 'any'.
"""

from engine import C

M = {"platform": "macos"}
W = {"platform": "windows"}

GROUPS = {}
# groups added after suite 1.0.0; always dev (see families.fam)
NEW_GROUPS = {"hand.state_getters": "1.1.0", "hand.pointer": "1.2.0", "hand.understanding": "1.3.0", "hand.input": "1.4.0", "hand.macos_gui": "1.5.0"}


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


@g("hand.pointer", "ui")
def _():
    t = ["pointer"]
    ctxt = {"frontmost_app": "Finder", "ui_tree": "e1 Window \"Documents\" @0,0,1440,900\n e4 Row \"taxes.pdf\" @40,120,300,24\n e7 Row \"Receipts folder\" @40,200,300,24"}
    return [
        ("drag the taxes file to the receipts folder", [C("ui_drag", from_ref="e4", to_ref="e7")], {"context": ctxt, "tags": t + ["context"]}),
        ("see taxes.pdf is to be dragged into receipts folder only", [C("ui_drag", from_ref="e4", to_ref="e7")], {"context": ctxt, "tags": t + ["context", "indian_english"]}),
        ("hover karke dikhao at 600, 300 for two seconds", [C("ui_move", x=600, y=300, hold_ms=2000)], {"tags": t + ["hinglish", "indian_english"]}),
        ("just keep the mouse pointer at 300, 220 for one second", [C("ui_move", x=300, y=220, hold_ms=1000)], {"tags": t + ["indian_english"]}),
        ("drag from 200, 400 to 800, 400 with shift pressed", [C("ui_drag", from_x=200, from_y=400, to_x=800, to_y=400, modifiers=["shift"])], {"tags": t}),
        ("hold down the space bar for two seconds only", [C("ui_key", chord="space", hold_ms=2000)], {"tags": t + ["indian_english"]}),
        ("long press at 500, 500 for half a second", [C("ui_click", x=500, y=500, hold_ms=500)], {"tags": t}),
        ("shift click at 640, 360", [C("ui_click", x=640, y=360, modifiers=["shift"])], {"tags": t}),
        ("scroll down 100 pixels at 720, 450", [C("ui_scroll", dy=100, x=720, y=450)], {"tags": t + ["convention"]}),
        ("scroll left at 400, 300", [C("ui_scroll", dx=-5, x=400, y=300)], {"tags": t + ["convention"]}),
        ("right drag from 100, 100 to 300, 300", [C("ui_drag", from_x=100, from_y=100, to_x=300, to_y=300, button="right")], {"tags": t}),
        ("draw a diagonal line from 100, 100 to 400, 400 with a stop at 250, 250", [C("ui_drag", from_x=100, from_y=100, to_x=400, to_y=400, path=[{"x": 250, "y": 250}])], {"tags": t}),
        ("drag it over there", [], {"expect": "clarify", "sub": "vague", "tags": t}),
        ("hover over the button", [], {"expect": "clarify", "sub": "vague", "tags": t}),
        ("hold the key", [], {"expect": "clarify", "sub": "missing_arg", "tags": t}),
        ("hold shift for a very long time like a minute", [], {"expect": "clarify", "sub": "unsupported", "tags": t}),
    ]


@g("hand.understanding", "context")
def _():
    """Suite 1.3.0: what the fast path must understand or leave to the planner.

    Context keys beyond frontmost_app: window_title, browser_url, tab_title,
    last_target {kind, name, age_s} and last_call {tool, args, age_s}. Rows
    tagged abstain are ones the instant path must NOT answer on its own.
    """
    url = ["spoken_url"]
    ab = ["abstain"]
    safari = {"frontmost_app": "Safari", "browser_url": "https://example.com/pricing", "tab_title": "Pricing"}
    notion = {"frontmost_app": "Notion", "window_title": "Weekly plan"}
    spot = {"frontmost_app": "Finder", "last_target": {"kind": "app", "name": "Spotify", "age_s": 20}}
    scrolled = {"frontmost_app": "Safari", "last_call": {"tool": "ui_scroll", "args": {"dy": 5}, "age_s": 8}}
    louder = {"frontmost_app": "Finder", "last_call": {"tool": "audio_change_volume", "args": {"delta": 10}, "age_s": 12}}
    stale = {"frontmost_app": "Finder", "last_call": {"tool": "ui_scroll", "args": {"dy": 5}, "age_s": 400}}
    old_target = {"frontmost_app": "Finder", "last_target": {"kind": "app", "name": "Spotify", "age_s": 900}}
    k = "cmd"
    return [
        # spoken and written web addresses
        ("open github dot com", [C("browser_open_url", url="https://github.com")], {"tags": url}),
        ("go to w w w dot python dot org", [C("browser_open_url", url="https://python.org")], {"tags": url}),
        ("open g i t h u b dot com", [C("browser_open_url", url="https://github.com")], {"tags": url}),
        ("take me to example dot co dot in", [C("browser_open_url", url="https://example.co.in")], {"tags": url}),
        ("open https colon slash slash github dot com slash openai", [C("browser_open_url", url="https://github.com/openai")], {"tags": url}),
        ("visit stack overflow dot com", [C("browser_open_url", url="https://stackoverflow.com")], {"tags": url}),
        ("open hugging face dot co", [C("browser_open_url", url="https://huggingface.co")], {"tags": url}),
        ("go to kaggle.com", [C("browser_open_url", url="https://kaggle.com")], {"tags": url}),
        ("open the example dot org website", [C("browser_open_url", url="https://example.org")], {"tags": url}),
        ("browse to news dot ycombinator dot com", [C("browser_open_url", url="https://news.ycombinator.com")], {"tags": url + ["convention"]}),
        ("open main dot py", [], {"expect": "clarify", "sub": "vague", "tags": url + ab}),
        ("open mail at gmail dot com", [], {"expect": "clarify", "sub": "vague", "tags": url + ab}),
        # brand to site, no app involved
        ("open flipkart", [C("browser_open_url", url="https://flipkart.com")], {"tags": ["brand_site"]}),
        ("go to wikipedia", [C("browser_open_url", url="https://wikipedia.org")], {"tags": ["brand_site"]}),
        ("take me to reddit", [C("browser_open_url", url="https://reddit.com")], {"tags": ["brand_site"]}),
        ("open the zomato website", [C("browser_open_url", url="https://zomato.com")], {"tags": ["brand_site"]}),
        # words that are not apps or sites: the instant path must hand them on
        ("open zorblax", [C("app_open", app="zorblax")], {"tags": ab + ["unknown_name"]}),
        ("launch quibbleware", [C("app_open", app="quibbleware")], {"tags": ab + ["unknown_name"]}),
        ("open the blinds", [], {"expect": "clarify", "sub": "unsupported", "tags": ab}),
        ("close the curtains", [], {"expect": "clarify", "sub": "unsupported", "tags": ab}),
        ("launch the rocket", [], {"expect": "clarify", "sub": "unsupported", "tags": ab}),
        ("open my notes", [C("app_open", app="Notes")], {"tags": ab + ["unknown_name"]}),
        ("open it", [], {"expect": "clarify", "sub": "vague", "tags": ab}),
        ("quit zorblax and hide slack", [C("app_quit", app="zorblax"), C("app_hide", app="Slack")], {"tags": ab + ["unknown_name", "multi_step"]}),
        # a website request that no list resolves becomes a visible web search
        ("visit the zorblax gardening website", [C("browser_open_url", url="https://duckduckgo.com/?q=%5Czorblax+gardening")], {"tags": ["web_search", "convention"]}),
        ("browse to quibble fest", [C("browser_open_url", url="https://duckduckgo.com/?q=%5Cquibble+fest")], {"tags": ["web_search", "convention"]}),
        # references resolved from the live context
        ("hide the application in front", [C("app_hide", app="Notion")], {"context": notion, "tags": ["context", "reference"]}),
        ("quit the frontmost app", [C("app_quit", app="Notion")], {"context": notion, "tags": ["context", "reference"]}),
        ("close the front app", [C("app_quit", app="Notion")], {"context": notion, "tags": ["context", "reference"]}),
        ("hide it", [C("app_hide", app="Spotify")], {"context": spot, "tags": ["context", "reference"]}),
        ("quit that", [C("app_quit", app="Spotify")], {"context": spot, "tags": ["context", "reference"]}),
        ("quit the last one", [C("app_quit", app="Spotify")], {"context": spot, "tags": ["context", "reference"]}),
        ("hide that one", [], {"context": old_target, "expect": "clarify", "sub": "vague", "tags": ["context", "reference"] + ab}),
        ("quit the active app", [], {"expect": "clarify", "sub": "vague", "tags": ["reference"] + ab}),
        ("shut the current browser tab", [C("browser_tab_close")], {"context": safari, "tags": ["context", "reference"]}),
        ("reload the current page", [C("browser_reload")], {"context": safari, "tags": ["context", "reference"]}),
        # compound requests
        ("quit safari and put the mac to sleep", [C("app_quit", app="Safari"), C("system_sleep")], {"tags": ["multi_step", "compound"]}),
        ("open safari and chrome", [C("app_open", app="Safari"), C("app_open", app="Google Chrome")], {"tags": ["multi_step", "compound"]}),
        ("quit anki and postman", [C("app_quit", app="Anki"), C("app_quit", app="Postman")], {"tags": ["multi_step", "compound"]}),
        ("mute, then open notes", [C("audio_mute", muted=True), C("app_open", app="Notes")], {"tags": ["multi_step", "compound"]}),
        ("hide slack, open notes and turn the volume down 20", [C("app_hide", app="Slack"), C("app_open", app="Notes"), C("audio_change_volume", delta=-20)], {"tags": ["multi_step", "compound"]}),
        ("open spotify after that mute", [C("app_open", app="Spotify"), C("audio_mute", muted=True)], {"tags": ["multi_step", "compound"]}),
        ("launch microsoft edge and open hugging face", [C("browser_open_url", browser="Microsoft Edge", url="https://huggingface.co")], {"tags": ["multi_step", "compound"]}),
        ("open notes and play the blinds", [], {"expect": "clarify", "sub": "unsupported", "tags": ["multi_step", "compound"] + ab}),
        # instant commands
        ("scroll up twelve lines", [C("ui_scroll", dy=-12)], {"tags": ["instant"]}),
        ("scroll down 300 pixels", [C("ui_scroll", dy=300)], {"tags": ["instant"]}),
        ("page down", [C("ui_key", chord="pagedown")], {"tags": ["instant"]}),
        ("zoom in", [C("ui_key", chord=k + "+=")], dict(M, tags=["instant"])),
        ("zoom out", [C("ui_key", chord=k + "+-")], dict(M, tags=["instant"])),
        ("undo", [C("ui_key", chord=k + "+z")], dict(M, tags=["instant"])),
        ("go back a page", [C("ui_key", chord=k + "+[")], dict(M, context=safari, tags=["instant", "context"])),
        ("go forward a page", [C("ui_key", chord=k + "+]")], dict(M, context=safari, tags=["instant", "context"])),
        ("find on this page", [C("ui_key", chord=k + "+f")], dict(M, context=safari, tags=["instant", "context"])),
        ("find on the page", [], {"context": {"frontmost_app": "Xcode"}, "expect": "clarify", "sub": "vague", "tags": ["instant", "context"] + ab}),
        ("again", [C("ui_scroll", dy=5)], {"context": scrolled, "tags": ["instant", "context", "repeat"]}),
        ("a little more", [C("ui_scroll", dy=2)], {"context": scrolled, "tags": ["instant", "context", "repeat"]}),
        ("one more time", [C("audio_change_volume", delta=10)], {"context": louder, "tags": ["instant", "context", "repeat"]}),
        ("do it again", [], {"context": stale, "expect": "clarify", "sub": "vague", "tags": ["instant", "context", "repeat"] + ab}),
        ("jump to the next browser tab", [C("browser_tab_switch", relative="next")], {"context": safari, "tags": ["instant", "context"]}),
        ("next browser tab", [], {"context": {"frontmost_app": "Notion"}, "expect": "clarify", "sub": "vague", "tags": ["instant", "context"] + ab}),
    ]


@g("hand.input", "ui")
def _():
    """Suite 1.4.0: keys, typing, known folders and scroll phrasings the fast
    path answers, and near neighbours it must leave to the planner (tagged
    abstain). Easy to get wrong: typing "out", folder repeats, "open tab 9".
    """
    ab = ["abstain"]
    safari = {"frontmost_app": "Safari", "browser_url": "https://example.com", "tab_title": "Example"}
    return [
        # press a chord
        ("press command shift t", [C("ui_key", chord="cmd+shift+t")], dict(M, tags=["key_chord"])),
        ("hit control c", [C("ui_key", chord="ctrl+c")], {"tags": ["key_chord"]}),
        ("press command shift four", [C("ui_key", chord="cmd+shift+4")], dict(M, tags=["key_chord", "number_words"])),
        ("tap f five", [C("ui_key", chord="f5")], {"tags": ["key_chord"]}),
        ("press control tab", [C("ui_key", chord="ctrl+tab")], {"tags": ["key_chord"]}),
        ("press option left", [C("ui_key", chord="alt+left")], dict(M, tags=["key_chord"])),
        ("press the s key", [C("ui_key", chord="s")], {"tags": ["key_chord"]}),
        ("press return", [C("ui_key", chord="enter")], {"tags": ["key_chord"]}),
        # hold a key
        ("hold shift for three seconds", [C("ui_key", chord="shift", hold_ms=3000)], {"tags": ["key_hold"]}),
        ("hold down the space bar for two seconds", [C("ui_key", chord="space", hold_ms=2000)], {"tags": ["key_hold"]}),
        # type literal text
        ("type see you at six", [C("ui_type", text="see you at six")], {"tags": ["type_text"]}),
        ("Type thanks for the update.", [C("ui_type", text="thanks for the update")], {"tags": ["type_text"]}),
        ("type out meeting moved to friday", [C("ui_type", text="meeting moved to friday")], {"tags": ["type_text"]}),
        ("enter the text hello world", [C("ui_type", text="hello world")], {"tags": ["type_text"]}),
        # known folders
        ("open the pictures folder", [C("file_open", path="~/Pictures")], {"tags": ["folder"]}),
        ("open the downloads folder", [C("file_open", path="~/Downloads")], {"tags": ["folder"]}),
        ("show me my documents", [C("file_open", path="~/Documents")], {"tags": ["folder"]}),
        ("open the desktop folder", [C("file_open", path="~/Desktop")], {"tags": ["folder"]}),
        ("open the music folder", [C("file_open", path="~/Music")], {"tags": ["folder"]}),
        ("open the folder the music folder", [C("file_open", path="~/Music")], {"tags": ["folder"]}),
        ("open the movies folder", [C("file_open", path="~/Movies")], dict(M, tags=["folder"])),
        ("open the videos folder", [C("file_open", path="~/Videos")], dict(W, tags=["folder"])),
        # scroll phrasings
        ("scroll down 4", [C("ui_scroll", dy=4)], {"tags": ["scroll_phrase"]}),
        ("scroll up by 20", [C("ui_scroll", dy=-20)], {"tags": ["scroll_phrase"]}),
        ("scroll down 20 lines at 400, 500", [C("ui_scroll", dy=20, x=400, y=500)], {"tags": ["scroll_phrase"]}),
        ("scroll left 80 pixels at 300, 200", [C("ui_scroll", dx=-80, x=300, y=200)], {"tags": ["scroll_phrase"]}),
        ("scroll to the bottom of the page", [C("ui_key", chord="end")], dict(M, tags=["scroll_phrase"])),
        ("scroll all the way to the top", [C("ui_key", chord="home")], dict(M, tags=["scroll_phrase"])),
        # near neighbours the fast path must hand to the planner
        ("type a message to john", [], {"expect": "clarify", "sub": "vague", "tags": ["type_text"] + ab}),
        ("type my email address", [], {"expect": "clarify", "sub": "missing_arg", "tags": ["type_text"] + ab}),
        ("type my password", [], {"expect": "clarify", "sub": "danger", "tags": ["type_text"] + ab}),
        ("type something", [], {"expect": "clarify", "sub": "vague", "tags": ["type_text"] + ab}),
        ("press the button", [], {"expect": "clarify", "sub": "vague", "tags": ["key_chord"] + ab}),
        ("press play", [], {"expect": "clarify", "sub": "vague", "tags": ["key_chord"] + ab}),
        ("hold the key for a while", [], {"expect": "clarify", "sub": "vague", "tags": ["key_hold"] + ab}),
        ("open the secret folder", [], {"expect": "clarify", "sub": "vague", "tags": ["folder"] + ab}),
        ("open that folder", [], {"expect": "clarify", "sub": "vague", "tags": ["folder"] + ab}),
    ]


@g("hand.macos_gui", "ui")
def _():
    """Suite 1.5.0 (spec 0.3.2): Control Center, menu bar status items, app menus and
    System Settings panes, all macOS only. "command center" is what users say for
    Control Center. Nothing here changes a real setting; rows are text and calls only.
    """
    ab = ["abstain"]
    t = ["macos_gui"]
    cc = {"action": "open"}
    rows = []
    for text in [
        "open control center", "open command center", "open the control centre",
        "click on command center", "show me the control center", "bring up control centre",
        "open command centre", "kindly open the command center", "pull up quick settings",
        "can you open the command center",
    ]:
        rows.append((text, [C("control_center", **cc)], dict(M, tags=t + ["control_center"])))
    rows += [
        ("close the control center", [C("ui_key", chord="esc")], dict(M, tags=t)),
        ("dismiss command center", [C("ui_key", chord="esc")], dict(M, tags=t)),
        ("turn off airdrop", [C("control_center", action="toggle", item="airdrop", enabled=False)], dict(M, tags=t)),
        ("turn on stage manager", [C("control_center", action="toggle", item="stage_manager", enabled=True)], dict(M, tags=t)),
        ("switch off true tone from control center", [C("control_center", action="toggle", item="true_tone", enabled=False)], dict(M, tags=t)),
        ("what is in the control center", [C("control_center", action="list")], dict(M, tags=t)),
        ("click the battery icon", [C("menubar_click", item="battery")], dict(M, tags=t)),
        ("open the clock in the menu bar", [C("menubar_click", item="clock")], dict(M, tags=t)),
        ("click the wifi icon", [C("menubar_click", item="wifi")], dict(M, tags=t)),
        ("open the notification center", [C("menubar_click", item="clock")], dict(M, tags=t)),
        ("open the file menu", [C("menu_select", path=["File"])], dict(M, tags=t)),
        ("click edit then find", [C("menu_select", path=["Edit", "Find"])], dict(M, tags=t)),
        ("choose export as pdf from the file menu", [C("menu_select", path=["File", "Export as PDF"])], dict(M, tags=t)),
        ("open the apple menu", [C("menu_select", path=["Apple"])], dict(M, tags=t)),
        ("from the view menu choose show sidebar", [C("menu_select", path=["View", "Show Sidebar"])], dict(M, tags=t)),
        ("what menus does this app have", [C("menu_list")], dict(M, tags=t)),
        ("what is in the file menu", [C("menu_list", path=["File"])], dict(M, tags=t)),
        ("which icons are in the menu bar", [C("menu_list", scope="extras")], dict(M, tags=t)),
        ("open battery settings", [C("settings_open", pane="battery")], dict(M, tags=t)),
        ("open privacy screen recording settings", [C("settings_open", pane="privacy_screen_recording")], dict(M, tags=t)),
        ("open the accessibility display settings", [C("settings_open", pane="accessibility_display")], dict(M, tags=t)),
        ("open wallpaper settings", [C("settings_open", pane="wallpaper")], dict(M, tags=t)),
        ("open login items settings", [C("settings_open", pane="login_items")], dict(M, tags=t)),
        ("open the time machine settings", [C("settings_open", pane="time_machine")], dict(M, tags=t)),
        ("open siri settings", [C("settings_open", pane="siri")], dict(M, tags=t)),
        ("open the lock screen settings", [C("settings_open", pane="lock_screen")], dict(M, tags=t)),
        ("open the mouse settings", [C("settings_open", pane="mouse")], dict(M, tags=t)),
        ("open the screen time settings", [C("settings_open", pane="screen_time")], dict(M, tags=t)),
        # near neighbours that stay with the planner
        ("open the secret menu", [], {"expect": "clarify", "sub": "vague", "tags": t + ab}),
        ("click that icon at the top", [], {"expect": "clarify", "sub": "vague", "tags": t + ab}),
    ]
    return rows

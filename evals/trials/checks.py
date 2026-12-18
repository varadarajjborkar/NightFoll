"""State checks for trials: each reads real system state through a shell command.

CHECKS[name][platform] = (command template, parse)
  parse: int | float | bool | str | lines | json
  command templates take {placeholders} from the check args (shell-quoted for sh, plain for powershell).
Platform "mock" reads a JSON state file named by $NF_MOCK_STATE, used by the runner tests.
A check that cannot run returns Unverifiable; the runner then asks a human or marks the task unverified.
"""

OSA = "osascript -e '{}'"


def osa(script):
    return "osascript -e " + "'" + script.replace("'", "'\\''") + "'"


def ps(script):
    return script


WIN_AUDIO = "Add-Type -TypeDefinition 'using System.Runtime.InteropServices; [Guid(\"5CDF2C82-841E-4546-9722-0CF74078229A\"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] interface IAudioEndpointVolume { int f(); int g(); int h(); int i(); int SetMasterVolumeLevelScalar(float l, System.Guid c); int j(); int GetMasterVolumeLevelScalar(out float l); int k(); int l(); int m(); int n(); int SetMute([MarshalAs(UnmanagedType.Bool)] bool b, System.Guid c); int GetMute(out bool b); } [Guid(\"D666063F-1587-4E43-81F1-B948E807363F\"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] interface IMMDevice { int Activate(ref System.Guid id, int ctx, int p, out IAudioEndpointVolume v); } [Guid(\"A95664D2-9614-4F35-A746-DE8DB63617E6\"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)] interface IMMDeviceEnumerator { int f(); int GetDefaultAudioEndpoint(int a, int b, out IMMDevice d); } [ComImport, Guid(\"BCDE0395-E52F-467C-8E3D-C4579291692E\")] class MMDeviceEnumeratorComObject { } public class Audio { static IAudioEndpointVolume Vol() { var e = new MMDeviceEnumeratorComObject() as IMMDeviceEnumerator; IMMDevice d; e.GetDefaultAudioEndpoint(0, 1, out d); IAudioEndpointVolume v; var g = typeof(IAudioEndpointVolume).GUID; d.Activate(ref g, 23, 0, out v); return v; } public static int Get { get { float l; Vol().GetMasterVolumeLevelScalar(out l); return (int)System.Math.Round(l * 100); } } public static bool Muted { get { bool b; Vol().GetMute(out b); return b; } } public static void Set(int p) { Vol().SetMasterVolumeLevelScalar(p / 100f, System.Guid.Empty); } }'; "

CHECKS = {
    "volume": {
        "macos": (osa("output volume of (get volume settings)"), "int"),
        "windows": (ps(WIN_AUDIO + "[Audio]::Get"), "int"),
    },
    "muted": {
        "macos": (osa("output muted of (get volume settings)"), "bool"),
    },
    "dark_mode": {
        "macos": (osa('tell application "System Events" to tell appearance preferences to get dark mode'), "bool"),
        "windows": (ps("(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize').AppsUseLightTheme -eq 0"), "bool"),
    },
    "frontmost_app": {
        "macos": (osa('tell application "System Events" to get name of first application process whose frontmost is true'), "str"),
        "windows": (ps("Add-Type 'using System;using System.Runtime.InteropServices;public class FW{[DllImport(\"user32.dll\")]public static extern IntPtr GetForegroundWindow();[DllImport(\"user32.dll\")]public static extern int GetWindowThreadProcessId(IntPtr h,out int p);}'; $p=0; [void][FW]::GetWindowThreadProcessId([FW]::GetForegroundWindow(),[ref]$p); (Get-Process -Id $p).ProcessName"), "str"),
    },
    "window_title": {
        "macos": (osa('tell application "System Events" to tell (first application process whose frontmost is true) to get name of front window'), "str"),
        "windows": (ps("(Get-Process | Where-Object {$_.MainWindowHandle -ne 0} | Sort-Object StartTime -Descending | Select-Object -First 1).MainWindowTitle"), "str"),
    },
    "app_running": {
        "macos": ("pgrep -x {app} >/dev/null && echo true || echo false", "bool"),
        "windows": (ps("[bool](Get-Process -Name {app} -ErrorAction SilentlyContinue)"), "bool"),
    },
    "app_visible": {
        "macos": (osa('tell application "System Events" to get visible of process "{app}"'), "bool"),
    },
    "dock_apps": {
        "macos": ("defaults export com.apple.dock - | plutil -convert json -o - - | python3 -c 'import json,sys; d=json.load(sys.stdin); print(\"\\n\".join(t[\"tile-data\"].get(\"file-label\",\"\") for t in d.get(\"persistent-apps\",[])))'", "lines"),
        "windows": (ps("Get-ChildItem \"$env:APPDATA\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar\" -Filter *.lnk | ForEach-Object { $_.BaseName }"), "lines"),
    },
    "chrome_tab_count": {
        "macos": (osa('tell application "Google Chrome" to get number of tabs of front window'), "int"),
        "windows": ("(Invoke-RestMethod http://localhost:9222/json/list | Where-Object {$_.type -eq 'page'}).Count", "int"),
    },
    "chrome_active_tab": {
        "macos": (osa('tell application "Google Chrome" to get active tab index of front window'), "int"),
    },
    "chrome_active_url": {
        "macos": (osa('tell application "Google Chrome" to get URL of active tab of front window'), "str"),
        "windows": ("(Invoke-RestMethod http://localhost:9222/json/list | Where-Object {$_.type -eq 'page'} | Select-Object -First 1).url", "str"),
    },
    "safari_tab_count": {
        "macos": (osa('tell application "Safari" to get number of tabs of front window'), "int"),
    },
    "safari_active_tab": {
        "macos": (osa('tell application "Safari" to tell front window to get index of current tab'), "int"),
    },
    "wifi_power": {
        "macos": ("networksetup -getairportpower $(networksetup -listallhardwareports | awk '/Wi-Fi/{getline; print $2}') | grep -q 'On' && echo true || echo false", "bool"),
        "windows": (ps("(Get-NetAdapter -Name 'Wi-Fi').Status -eq 'Up'"), "bool"),
    },
    "bluetooth_power": {
        "macos": ("(blueutil -p 2>/dev/null || defaults read /Library/Preferences/com.apple.Bluetooth ControllerPowerState) | grep -q 1 && echo true || echo false", "bool"),
    },
    "dnd": {
        "macos": ("python3 -c \"import json,os;d=json.load(open(os.path.expanduser('~/Library/DoNotDisturb/DB/Assertions.json')));print(bool(d['data'][0].get('storeAssertionRecords')))\"", "bool"),
    },
    "latest_screenshot_epoch": {
        "macos": ("python3 -c \"import glob,os;f=glob.glob(os.path.expanduser('~/Desktop/Screenshot*'))+glob.glob(os.path.expanduser('~/Desktop/Screen Shot*'));print(int(max(map(os.path.getmtime,f))) if f else 0)\"", "int"),
        "windows": (ps("[int][double]::Parse((Get-Date (Get-ChildItem \"$env:USERPROFILE\\Pictures\\Screenshots\" | Sort-Object LastWriteTime -Descending | Select-Object -First 1).LastWriteTimeUtc -UFormat %s))"), "int"),
    },
    "now_epoch": {
        "macos": ("date +%s", "int"),
        "windows": (ps("[int][double]::Parse((Get-Date -UFormat %s))"), "int"),
    },
    "spotify_state": {
        "macos": (osa('tell application "Spotify" to get player state as string'), "str"),
    },
    "state": {  # mock platform
        "mock": ("python3 -c \"import json,os,sys;print(json.load(open(os.environ['NF_MOCK_STATE']))[sys.argv[1]])\" {key}", "str"),
    },
}

# shell snippets used by setup and cleanup steps; {vars} are filled from captured values
ACTIONS = {
    "set_volume": {"macos": osa("set volume output volume {value}"), "windows": ps(WIN_AUDIO.replace("{", "{{").replace("}", "}}") + "[Audio]::Set({value})")},
    "set_mute": {"macos": osa("set volume output muted {value}")},
    "set_dark": {"macos": osa('tell application "System Events" to tell appearance preferences to set dark mode to {value}'),
                 "windows": ps("$d=[bool]::Parse('{value}'); Set-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize' -Name AppsUseLightTheme -Value ([int](-not $d))")},
    "quit_app": {"macos": osa('tell application "{app}" to quit'), "windows": ps("Stop-Process -Name {app} -ErrorAction SilentlyContinue")},
    "launch_app": {"macos": "open -a {app!q}", "windows": ps("Start-Process {app}")},
    "chrome_tabs": {"macos": osa('tell application "Google Chrome" to make new window') + " && " + "for i in 1 2 3 4 5; do " + osa('tell application "Google Chrome" to tell front window to make new tab with properties {{URL:"https://example.com/?tab=\'$i\'"}}') + "; done; sleep 1"},
    "chrome_close_front": {"macos": osa('tell application "Google Chrome" to close front window')},
    "chrome_select_tab": {"macos": osa('tell application "Google Chrome" to set active tab index of front window to {index}')},
    "safari_tabs": {"macos": osa('tell application "Safari" to make new document with properties {{URL:"https://example.com/?tab=1"}}') + "; " + "for i in 2 3 4 5; do " + osa('tell application "Safari" to tell front window to set current tab to (make new tab with properties {{URL:"https://example.com/?tab=\'$i\'"}})') + "; done; sleep 1"},
    "safari_close_front": {"macos": osa('tell application "Safari" to close front window')},
    "dock_snapshot": {"macos": "defaults export com.apple.dock {file!q}"},
    "dock_restore": {"macos": "defaults import com.apple.dock {file!q} && killall Dock; sleep 2"},
    "dock_add_app": {"macos": "defaults write com.apple.dock persistent-apps -array-add '<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>{path}</string><key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>' && killall Dock; sleep 2"},
    "state_set": {"mock": "python3 -c \"import json,os,sys;p=os.environ['NF_MOCK_STATE'];d=json.load(open(p));d[sys.argv[1]]=sys.argv[2];json.dump(d,open(p,'w'))\" {key} {value}"},
}

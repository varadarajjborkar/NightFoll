//! Spoken application names to stable launch targets and process names.
//!
//! Aliases cover the apps people actually ask for by voice. Anything not in
//! the table is resolved against the installed-app index (shell:AppsFolder)
//! by fuzzy name, see `win::apps`.

use crate::fuzzy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// An executable resolved by the shell (App Paths, PATH, System32).
    Exe(&'static str),
    /// A URI scheme handler such as `ms-clock:`.
    Uri(&'static str),
    /// Never launched by alias (system process).
    None,
}

#[derive(Debug)]
pub struct Alias {
    pub canonical: &'static str,
    pub names: &'static [&'static str],
    pub launch: Launch,
    /// Lowercase process image stems (no `.exe`) that belong to the app.
    pub procs: &'static [&'static str],
    /// Quitting must only close windows, never terminate the process.
    pub protected: bool,
}

macro_rules! alias {
    ($canon:expr, [$($n:expr),*], $launch:expr, [$($p:expr),*]) => {
        Alias { canonical: $canon, names: &[$($n),*], launch: $launch, procs: &[$($p),*], protected: false }
    };
    ($canon:expr, [$($n:expr),*], $launch:expr, [$($p:expr),*], protected) => {
        Alias { canonical: $canon, names: &[$($n),*], launch: $launch, procs: &[$($p),*], protected: true }
    };
}

pub const ALIASES: &[Alias] = &[
    alias!("File Explorer", ["file explorer", "explorer", "windows explorer", "files", "file manager", "this pc", "my computer", "folders"], Launch::Exe("explorer.exe"), ["explorer"], protected),
    alias!("Settings", ["settings", "windows settings", "system settings", "preferences"], Launch::Uri("ms-settings:"), ["systemsettings"]),
    alias!("Task Manager", ["task manager", "taskmgr", "processes"], Launch::Exe("taskmgr.exe"), ["taskmgr"]),
    alias!("Notepad", ["notepad", "note pad", "text editor", "notes app"], Launch::Exe("notepad.exe"), ["notepad"]),
    alias!("Calculator", ["calculator", "calc", "calculater"], Launch::Exe("calc.exe"), ["calculatorapp", "calculator", "win32calc"]),
    alias!("Paint", ["paint", "ms paint", "mspaint", "drawing"], Launch::Exe("mspaint.exe"), ["mspaint", "paintstudio.view"]),
    alias!("Snipping Tool", ["snipping tool", "snip", "snips", "screen snip", "snip and sketch", "screenshot tool"], Launch::Exe("snippingtool.exe"), ["snippingtool"]),
    alias!("Terminal", ["terminal", "windows terminal", "wt", "console", "shell"], Launch::Exe("wt.exe"), ["windowsterminal", "wt"]),
    alias!("Command Prompt", ["command prompt", "cmd", "dos prompt", "command line"], Launch::Exe("cmd.exe"), ["cmd"]),
    alias!("PowerShell", ["powershell", "power shell", "pwsh"], Launch::Exe("powershell.exe"), ["powershell", "pwsh"]),
    alias!("Camera", ["camera", "webcam", "cam", "windows camera"], Launch::Uri("microsoft.windows.camera:"), ["windowscamera"]),
    alias!("Clock", ["clock", "alarms", "alarm", "timer", "stopwatch", "alarms and clock"], Launch::Uri("ms-clock:"), ["time"]),
    alias!("Photos", ["photos", "photo viewer", "pictures", "gallery"], Launch::Uri("ms-photos:"), ["photos", "microsoft.photos"]),
    alias!("Microsoft Store", ["store", "microsoft store", "app store", "windows store"], Launch::Uri("ms-windows-store:"), ["winstore.app", "microsoftstore"]),
    alias!("Mail", ["mail", "email", "e mail", "outlook mail"], Launch::Uri("outlookmail:"), ["olk", "hxoutlook"]),
    alias!("Weather", ["weather", "forecast"], Launch::Uri("msnweather:"), ["microsoft.msn.weather"]),
    alias!("Maps", ["maps", "map", "windows maps"], Launch::Uri("bingmaps:"), ["maps"]),
    alias!("Media Player", ["media player", "music player", "music", "groove music", "windows media player"], Launch::Uri("mswindowsmusic:"), ["microsoft.media.player", "wmplayer"]),
    alias!("Xbox", ["xbox", "xbox app", "game pass"], Launch::Uri("xbox:"), ["xboxpcapp", "gamingapp"]),
    alias!("Phone Link", ["phone link", "your phone", "link to windows"], Launch::Uri("ms-phone:"), ["phoneexperiencehost", "yourphone"]),
    alias!("Windows Security", ["windows security", "defender", "windows defender", "antivirus", "security center"], Launch::Uri("windowsdefender:"), ["sechealthui"]),
    alias!("Control Panel", ["control panel", "classic control panel"], Launch::Exe("control.exe"), ["control"]),
    alias!("Device Manager", ["device manager", "devices manager"], Launch::Exe("devmgmt.msc"), ["mmc"]),
    alias!("Registry Editor", ["registry editor", "regedit", "registry"], Launch::Exe("regedit.exe"), ["regedit"]),
    alias!("Services", ["services", "windows services"], Launch::Exe("services.msc"), ["mmc"]),
    alias!("Event Viewer", ["event viewer", "event log", "logs"], Launch::Exe("eventvwr.msc"), ["mmc"]),
    alias!("Resource Monitor", ["resource monitor", "resmon", "performance monitor"], Launch::Exe("resmon.exe"), ["resmon"]),
    alias!("System Information", ["system information", "msinfo", "msinfo32"], Launch::Exe("msinfo32.exe"), ["msinfo32"]),
    alias!("Magnifier", ["magnifier", "magnify", "zoom in tool"], Launch::Exe("magnify.exe"), ["magnify"]),
    alias!("On-Screen Keyboard", ["on screen keyboard", "onscreen keyboard", "osk", "virtual keyboard"], Launch::Exe("osk.exe"), ["osk"]),
    alias!("Narrator", ["narrator", "screen reader"], Launch::Exe("narrator.exe"), ["narrator"]),
    alias!("WordPad", ["wordpad", "word pad"], Launch::Exe("wordpad.exe"), ["wordpad"]),
    alias!("Google Chrome", ["chrome", "google chrome", "chrome browser", "google"], Launch::Exe("chrome.exe"), ["chrome"]),
    alias!("Microsoft Edge", ["edge", "microsoft edge", "ms edge", "internet explorer", "ie"], Launch::Exe("msedge.exe"), ["msedge"]),
    alias!("Firefox", ["firefox", "mozilla firefox", "fire fox", "mozilla"], Launch::Exe("firefox.exe"), ["firefox"]),
    alias!("Brave", ["brave", "brave browser"], Launch::Exe("brave.exe"), ["brave"]),
    alias!("Opera", ["opera", "opera browser", "opera gx"], Launch::Exe("opera.exe"), ["opera"]),
    alias!("Vivaldi", ["vivaldi"], Launch::Exe("vivaldi.exe"), ["vivaldi"]),
    alias!("Word", ["word", "microsoft word", "ms word", "winword"], Launch::Exe("winword.exe"), ["winword"]),
    alias!("Excel", ["excel", "microsoft excel", "ms excel", "spreadsheet"], Launch::Exe("excel.exe"), ["excel"]),
    alias!("PowerPoint", ["powerpoint", "power point", "microsoft powerpoint", "ppt", "slides", "presentation"], Launch::Exe("powerpnt.exe"), ["powerpnt"]),
    alias!("Outlook", ["outlook", "microsoft outlook", "classic outlook"], Launch::Exe("outlook.exe"), ["outlook", "olk"]),
    alias!("OneNote", ["onenote", "one note", "microsoft onenote"], Launch::Exe("onenote.exe"), ["onenote", "onenoteim"]),
    alias!("Visual Studio Code", ["vs code", "vscode", "visual studio code", "code", "vs cod", "v s code", "code editor"], Launch::Exe("code.exe"), ["code"]),
    alias!("Visual Studio", ["visual studio", "vs", "devenv", "visual studio 2022"], Launch::Exe("devenv.exe"), ["devenv"]),
    alias!("Notepad Plus Plus", ["notepad plus plus", "notepad pp", "notepad plusplus"], Launch::Exe("notepad++.exe"), ["notepad++"]),
    alias!("Spotify", ["spotify", "spotty fi", "spotify music"], Launch::Exe("spotify.exe"), ["spotify"]),
    alias!("Discord", ["discord", "disc ord"], Launch::Uri("discord:"), ["discord"]),
    alias!("Slack", ["slack"], Launch::Uri("slack:"), ["slack"]),
    alias!("WhatsApp", ["whatsapp", "whats app", "watsapp", "whatsap", "what s app", "wa"], Launch::Uri("whatsapp:"), ["whatsapp", "whatsapp.root"]),
    alias!("Telegram", ["telegram", "telegram desktop", "tg"], Launch::Exe("telegram.exe"), ["telegram"]),
    alias!("Microsoft Teams", ["teams", "microsoft teams", "ms teams"], Launch::Uri("msteams:"), ["ms-teams", "teams"]),
    alias!("Zoom", ["zoom", "zoom meeting", "zoom meetings"], Launch::Exe("zoom.exe"), ["zoom"]),
    alias!("Steam", ["steam", "steam client"], Launch::Uri("steam:"), ["steam"]),
    alias!("Notion", ["notion"], Launch::Uri("notion:"), ["notion"]),
    alias!("Obsidian", ["obsidian"], Launch::Uri("obsidian:"), ["obsidian"]),
    alias!("VLC", ["vlc", "vlc media player", "v l c"], Launch::Exe("vlc.exe"), ["vlc"]),
    alias!("OBS Studio", ["obs", "obs studio", "o b s"], Launch::Exe("obs64.exe"), ["obs64"]),
    alias!("Postman", ["postman"], Launch::Exe("postman.exe"), ["postman"]),
    alias!("Git Bash", ["git bash", "bash"], Launch::Exe("git-bash.exe"), ["git-bash", "mintty"]),
];

#[derive(Debug)]
pub enum AliasMatch {
    Exact(&'static Alias),
    Fuzzy(&'static Alias, f64),
    Ambiguous(Vec<&'static Alias>),
    None,
}

/// Canonical app name for a spoken name when the alias table knows it.
pub fn canonical_for(spoken: &str) -> Option<String> {
    match resolve_alias(spoken) {
        AliasMatch::Exact(a) => Some(a.canonical.to_string()),
        AliasMatch::Fuzzy(a, s) if s >= 0.9 => Some(a.canonical.to_string()),
        _ => None,
    }
}

/// Look a spoken name up in the alias table.
pub fn resolve_alias(spoken: &str) -> AliasMatch {
    let q = fuzzy::normalize(spoken);
    if q.is_empty() {
        return AliasMatch::None;
    }
    for a in ALIASES {
        if fuzzy::normalize(a.canonical) == q || a.names.iter().any(|n| fuzzy::normalize(n) == q) {
            return AliasMatch::Exact(a);
        }
    }
    // the same lookup without filler words ("the camera", "open chrome")
    let stripped = q
        .strip_prefix("the ")
        .or_else(|| q.strip_prefix("open "))
        .unwrap_or(&q)
        .to_string();
    if stripped != q {
        for a in ALIASES {
            if fuzzy::normalize(a.canonical) == stripped
                || a.names.iter().any(|n| fuzzy::normalize(n) == stripped)
            {
                return AliasMatch::Exact(a);
            }
        }
    }
    // very short queries only match exactly (avoid "v" -> "vlc")
    if q.chars().count() < 3 {
        return AliasMatch::None;
    }
    let mut flat: Vec<(String, usize)> = Vec::new();
    for (i, a) in ALIASES.iter().enumerate() {
        flat.push((a.canonical.to_string(), i));
        for n in a.names {
            flat.push((n.to_string(), i));
        }
    }
    let names: Vec<&str> = flat.iter().map(|(n, _)| n.as_str()).collect();
    match fuzzy::pick(&stripped, &names) {
        fuzzy::Pick::One { index, score } => AliasMatch::Fuzzy(&ALIASES[flat[index].1], score),
        fuzzy::Pick::Ambiguous(v) => {
            let mut idx: Vec<usize> = v.iter().map(|(i, _)| flat[*i].1).collect();
            idx.sort();
            idx.dedup();
            if idx.len() == 1 {
                AliasMatch::Fuzzy(&ALIASES[idx[0]], v[0].1)
            } else {
                AliasMatch::Ambiguous(idx.into_iter().map(|i| &ALIASES[i]).collect())
            }
        }
        fuzzy::Pick::None => AliasMatch::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canon(s: &str) -> String {
        match resolve_alias(s) {
            AliasMatch::Exact(a) | AliasMatch::Fuzzy(a, _) => a.canonical.to_string(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn exact_spoken_forms() {
        assert_eq!(canon("chrome"), "Google Chrome");
        assert_eq!(canon("Google Chrome"), "Google Chrome");
        assert_eq!(canon("vs code"), "Visual Studio Code");
        assert_eq!(canon("what's app"), "WhatsApp");
        assert_eq!(canon("file explorer"), "File Explorer");
        assert_eq!(canon("calc"), "Calculator");
        assert_eq!(canon("the camera"), "Camera");
        assert_eq!(canon("Notepad"), "Notepad");
    }

    #[test]
    fn stt_style_typos_resolve_by_fuzzy_match() {
        assert_eq!(canon("crome"), "Google Chrome");
        assert_eq!(canon("spotfy"), "Spotify");
        assert_eq!(canon("calculater"), "Calculator");
        assert_eq!(canon("microsoft word"), "Word");
    }

    #[test]
    fn nonsense_is_none() {
        assert!(matches!(resolve_alias("qwertyuiop"), AliasMatch::None));
        assert!(matches!(resolve_alias(""), AliasMatch::None));
        assert!(matches!(resolve_alias("v"), AliasMatch::None));
    }

    #[test]
    fn every_alias_is_unique_and_wellformed() {
        let mut seen = std::collections::HashMap::new();
        for a in ALIASES {
            assert!(!a.names.is_empty());
            for n in a.names {
                let k = fuzzy::normalize(n);
                if let Some(prev) = seen.insert(k.clone(), a.canonical) {
                    assert_eq!(prev, a.canonical, "name '{k}' is used by two aliases");
                }
            }
            for p in a.procs {
                assert_eq!(*p, p.to_ascii_lowercase());
            }
        }
    }
}

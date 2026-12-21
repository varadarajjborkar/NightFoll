//! Tool retrieval: offer the planner the tools the request and the screen make likely, plus a
//! small always-on core, so most of a small context window goes to the request and the digest.
//!
//! Tools are grouped by the family in their name (`audio_*`, `browser_*`, `window_*`). A family is
//! offered when a word of the request (or a fact of the screen: tabs on it, a dialog open) points
//! at it. When nothing points at any family beyond the core, retrieval abstains and the caller
//! offers every tool: a wrong trim costs more than a long prompt.

use std::collections::{HashMap, HashSet};

/// Tools offered for every request.
pub const CORE: &[&str] = &[
    "ui_click",
    "ui_type",
    "ui_key",
    "ui_tree",
    "screen_capture",
    "app_open",
    "app_focus",
    "app_quit",
    "browser_open_url",
];

/// Words (stemmed) that point at a tool family. These describe what the tools do, not which app
/// or site a request names.
const CUES: &[(&str, &[&str])] = &[
    (
        "app",
        &[
            "app",
            "application",
            "program",
            "hide",
            "running",
            "installed",
            "list",
            "visible",
            "away",
            "sight",
            "tuck",
        ],
    ),
    (
        "audio",
        &[
            "volume",
            "sound",
            "loud",
            "louder",
            "quiet",
            "quieter",
            "mute",
            "unmute",
            "speaker",
            "headphone",
            "airpod",
            "audio",
            "output",
            "silence",
            "silent",
            "noise",
            "bass",
        ],
    ),
    (
        "display",
        &[
            "brightness",
            "bright",
            "brighter",
            "dim",
            "dimmer",
            "dark",
            "darker",
            "light",
            "mode",
            "night",
            "shift",
            "appearance",
            "theme",
            "display",
            "screen",
        ],
    ),
    (
        "system",
        &[
            "wifi",
            "wi-fi",
            "bluetooth",
            "airplane",
            "flight",
            "focus",
            "disturb",
            "lock",
            "sleep",
            "screenshot",
            "hotspot",
            "vpn",
            "toggle",
            "turn",
            "enable",
            "disable",
            "switch",
            "network",
            "internet",
            "capture",
            "snapshot",
            "dnd",
            "wireless",
            "airdrop",
            "status",
            "stop",
            "start",
        ],
    ),
    (
        "settings",
        &[
            "setting",
            "preference",
            "pane",
            "privacy",
            "general",
            "keyboard",
            "trackpad",
            "notification",
            "battery",
            "accessibility",
            "storage",
            "update",
            "network",
            "microphone",
            "mic",
            "permission",
            "access",
            "camera",
            "location",
            "bluetooth",
            "wifi",
            "wi-fi",
            "sound",
            "display",
        ],
    ),
    ("dock", &["dock", "taskbar", "pin", "unpin", "pinned"]),
    (
        "window",
        &[
            "window",
            "minimize",
            "minimise",
            "maximize",
            "maximise",
            "fullscreen",
            "monitor",
            "desktop",
            "resize",
            "move",
            "tile",
            "snap",
            "hide",
            "close",
            "front",
            "forward",
            "bring",
            "back",
        ],
    ),
    (
        "browser",
        &[
            "tab",
            "browser",
            "website",
            "web",
            "page",
            "reload",
            "refresh",
            "url",
            "link",
            "http",
            "https",
            "www",
            "google",
            "search",
            "bookmark",
            "incognito",
            "private",
            "site",
            "close",
            "reopen",
            "switch",
            "next",
            "previous",
            "left",
            "right",
        ],
    ),
    (
        "media",
        &[
            "play", "pause", "resume", "song", "music", "next", "previous", "skip", "track",
            "video", "podcast", "album", "playlist", "stop", "back",
        ],
    ),
    ("camera", &["camera", "webcam", "photo", "selfie", "booth"]),
    (
        "file",
        &[
            "file", "folder", "finder", "document", "reveal", "pdf", "download", "desktop",
            "explorer", "find", "locate", "where", "trash", "bin", "recycle", "picture", "photo",
            "image", "jpg", "png", "docx", "files", "computer", "look", "thesis",
        ],
    ),
    (
        "menu",
        &[
            "menu", "menubar", "bar", "file", "edit", "view", "format", "help",
        ],
    ),
    (
        "menubar",
        &[
            "menu",
            "menubar",
            "status",
            "icon",
            "tray",
            "battery",
            "clock",
            "wifi",
            "bluetooth",
            "notification",
            "centre",
            "center",
            "panel",
        ],
    ),
    (
        "control",
        &[
            "control",
            "centre",
            "center",
            "mission",
            "launchpad",
            "spotlight",
            "notification",
            "quick",
            "airdrop",
            "panel",
            "widget",
        ],
    ),
    (
        "device",
        &[
            "back",
            "home",
            "recent",
            "notification",
            "shade",
            "quick",
            "swipe",
            "phone",
            "rotate",
            "volume",
            "power",
            "screenshot",
        ],
    ),
];

/// Words that mean "change something that goes up or down" without saying what; several
/// families fit, so all of them are offered.
const DIRECTIONAL: &[&str] = &[
    "up", "down", "more", "less", "higher", "lower", "increase", "decrease", "raise", "reduce",
    "bit", "little",
];

/// Description words that say nothing about which tool is meant.
const GENERIC: &[&str] = &[
    "return",
    "returns",
    "specific",
    "using",
    "given",
    "whether",
    "value",
    "values",
    "current",
    "default",
    "action",
    "element",
    "elements",
    "front",
    "needs",
    "name",
    "names",
    "text",
    "otherwise",
    "instead",
    "optional",
    "returned",
    "must",
    "only",
    "state",
    "level",
];

/// What the screen digest says, as far as tool choice goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScreenHints {
    /// A digest of the screen is in the prompt (something to act on exists, so a request with no
    /// cue of its own is most likely a click, a key or a scroll).
    pub screen: bool,
    /// The front window has a tab strip (a browser, a tabbed app).
    pub tabs: bool,
    /// A dialog, sheet or menu is open.
    pub overlay: bool,
    /// A text field is on the screen.
    pub fields: bool,
    /// A list of rows is on the screen.
    pub lists: bool,
    /// A list has rows outside the window (scrolling would reveal them).
    pub more_rows: bool,
}

/// The tools chosen for one request.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    /// The names to offer, core first and then in catalogue order; `None` means offer
    /// everything (retrieval abstained).
    pub tools: Option<Vec<String>>,
    /// The families that were opened by the request or the screen.
    pub families: Vec<String>,
}

impl Selection {
    /// How many tools are offered of `total`.
    pub fn count(&self, total: usize) -> usize {
        self.tools.as_ref().map_or(total, Vec::len)
    }
}

/// Picks the tools to offer.
#[derive(Debug, Clone)]
pub struct ToolRetriever {
    names: Vec<String>,
    /// Words from each tool's name and description that few other tools share.
    auto: Vec<Vec<String>>,
    family: HashMap<String, Vec<usize>>,
    core: HashSet<String>,
}

fn stem(w: &str) -> String {
    let w = w.to_lowercase();
    for suf in ["ing", "ed", "es", "s"] {
        if w.len() > suf.len() + 2 {
            if let Some(s) = w.strip_suffix(suf) {
                return s.to_string();
            }
        }
    }
    w
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '.'))
        .map(|w| w.trim_matches(|c| c == '.' || c == '-'))
        .filter(|w| !w.is_empty())
        .map(stem)
        .collect()
}

fn matches_cue(word: &str, cue: &str) -> bool {
    let c = stem(cue);
    word == c || (word.len() >= 4 && c.len() >= 4 && (word.starts_with(&c) || c.starts_with(word)))
}

impl ToolRetriever {
    /// A retriever over the tools that are offered at all (spec order), with their descriptions:
    /// a word of a description that at most two tools use points at that tool's family too.
    pub fn with_descriptions(offered: &[(&str, &str)]) -> Self {
        let mut me = Self::new(&offered.iter().map(|(n, _)| *n).collect::<Vec<_>>());
        let per: Vec<HashSet<String>> = offered
            .iter()
            .map(|(n, d)| {
                tokens(&format!("{} {d}", n.replace('_', " ")))
                    .into_iter()
                    .filter(|w| w.len() >= 4)
                    .collect()
            })
            .collect();
        let mut df: HashMap<&String, usize> = HashMap::new();
        for set in &per {
            for w in set {
                *df.entry(w).or_insert(0) += 1;
            }
        }
        me.auto = per
            .iter()
            .map(|set| {
                set.iter()
                    .filter(|w| {
                        df.get(w).copied().unwrap_or(0) <= 2 && !GENERIC.contains(&w.as_str())
                    })
                    .cloned()
                    .collect()
            })
            .collect();
        me
    }

    /// A retriever over the tools that are offered at all (spec order).
    pub fn new(offered: &[&str]) -> Self {
        let names: Vec<String> = offered.iter().map(|s| s.to_string()).collect();
        let mut family: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, n) in names.iter().enumerate() {
            let f = n.split('_').next().unwrap_or(n).to_string();
            family.entry(f).or_default().push(i);
        }
        let core = CORE
            .iter()
            .filter(|c| names.iter().any(|n| n == *c))
            .map(|c| c.to_string())
            .collect();
        Self {
            auto: vec![Vec::new(); names.len()],
            names,
            family,
            core,
        }
    }

    /// Number of tools known.
    pub fn total(&self) -> usize {
        self.names.len()
    }

    /// Choose the tools for `request` and the screen.
    pub fn select(&self, request: &str, hints: ScreenHints) -> Selection {
        let toks = tokens(request);
        let mut open: Vec<String> = Vec::new();
        for (fam, cues) in CUES {
            if !self.family.contains_key(*fam) {
                continue;
            }
            if toks.iter().any(|t| cues.iter().any(|c| matches_cue(t, c))) {
                open.push(fam.to_string());
            }
        }
        for (i, words) in self.auto.iter().enumerate() {
            let fam = self.names[i].split('_').next().unwrap_or("");
            if !open.iter().any(|o| o == fam)
                && toks.iter().any(|t| words.iter().any(|w| matches_cue(t, w)))
            {
                open.push(fam.to_string());
            }
        }
        // Words that name a thing to change but not which: every changeable family fits.
        if toks.iter().any(|t| DIRECTIONAL.contains(&t.as_str())) {
            for fam in ["audio", "display", "media"] {
                if self.family.contains_key(fam) && !open.iter().any(|o| o == fam) {
                    open.push(fam.to_string());
                }
            }
        }
        if hints.tabs && self.family.contains_key("browser") && !open.iter().any(|o| o == "browser")
        {
            open.push("browser".into());
        }
        // Families that are only core tools add nothing: nothing pointed anywhere.
        let beyond_core = open.iter().any(|f| {
            self.family[f]
                .iter()
                .any(|&i| !self.core.contains(&self.names[i]))
        });
        let ui_only = toks.iter().any(|t| {
            [
                "click", "tap", "press", "type", "scroll", "open", "close", "quit", "select",
                "write", "enter", "search", "launch", "start", "hit", "go", "pick", "choose",
            ]
            .iter()
            .any(|c| matches_cue(t, c))
        });
        if !beyond_core && !ui_only && !hints.screen {
            return Selection {
                tools: None,
                families: Vec::new(),
            };
        }
        let mut set: HashSet<String> = self.core.clone();
        for f in &open {
            for &i in &self.family[f] {
                set.insert(self.names[i].clone());
            }
        }
        // Drag, move and swipe are rare and large: only when the words ask for them.
        for (tool, cues) in [
            (
                "ui_drag",
                &[
                    "drag", "drop", "move", "slide", "resize", "reorder", "hold", "draw", "line",
                ][..],
            ),
            (
                "ui_move",
                &["move", "hover", "point", "cursor", "mouse", "hold"][..],
            ),
            (
                "ui_swipe",
                &[
                    "swipe", "flick", "slide", "next", "previous", "short", "reel",
                ][..],
            ),
        ] {
            if self.names.iter().any(|n| n == tool)
                && toks.iter().any(|t| cues.iter().any(|c| matches_cue(t, c)))
            {
                set.insert(tool.to_string());
            }
        }
        // Scrolling moves what is on the screen: asked for in words, or a list has more rows.
        if self.names.iter().any(|n| n == "ui_scroll")
            && (hints.more_rows
                || toks.iter().any(|t| {
                    [
                        "scroll",
                        "down",
                        "up",
                        "top",
                        "bottom",
                        "page",
                        "more",
                        "further",
                        "next",
                        "previous",
                        "swipe",
                        "left",
                        "right",
                        "end",
                        "beginning",
                        "rest",
                        "below",
                        "above",
                        "earlier",
                        "older",
                        "newer",
                    ]
                    .iter()
                    .any(|c| matches_cue(t, c))
                }))
        {
            set.insert("ui_scroll".into());
        }
        if hints.overlay && self.names.iter().any(|n| n == "menu_select") {
            set.insert("menu_select".into());
        }
        let mut families = open;
        families.sort();
        let mut ordered: Vec<String> = CORE
            .iter()
            .filter(|c| set.contains(**c))
            .map(|c| c.to_string())
            .collect();
        ordered.extend(
            self.names
                .iter()
                .filter(|n| set.contains(*n) && !CORE.contains(&n.as_str()))
                .cloned(),
        );
        Selection {
            tools: Some(ordered),
            families,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac() -> ToolRetriever {
        let names = [
            "app_open",
            "app_quit",
            "app_focus",
            "app_hide",
            "app_list_running",
            "audio_get_volume",
            "audio_set_volume",
            "audio_change_volume",
            "audio_mute",
            "display_set_brightness",
            "display_change_brightness",
            "system_toggle",
            "settings_open",
            "dock_list",
            "window_list",
            "window_close",
            "browser_tab_list",
            "browser_tab_close",
            "browser_tab_switch",
            "browser_open_url",
            "media_play_pause",
            "media_next",
            "ui_tree",
            "ui_click",
            "ui_type",
            "ui_key",
            "ui_scroll",
            "ui_move",
            "ui_drag",
            "screen_capture",
            "menu_select",
        ];
        ToolRetriever::new(&names)
    }

    fn picked(r: &ToolRetriever, req: &str, h: ScreenHints) -> HashSet<String> {
        r.select(req, h)
            .tools
            .expect("not abstained")
            .into_iter()
            .collect()
    }

    #[test]
    fn a_volume_request_opens_the_audio_family_only() {
        let r = mac();
        let s = picked(&r, "turn the volume down by twenty", ScreenHints::default());
        assert!(s.contains("audio_change_volume") && s.contains("audio_mute"));
        assert!(!s.contains("browser_tab_close") && !s.contains("ui_drag"));
        assert!(s.contains("ui_click"), "core stays");
        assert!(s.len() < r.total());
    }

    #[test]
    fn a_tab_request_opens_the_browser_family() {
        let r = mac();
        let s = picked(&r, "close the other tab", ScreenHints::default());
        assert!(s.contains("browser_tab_close") && s.contains("browser_tab_switch"));
    }

    #[test]
    fn tabs_on_the_screen_open_the_browser_family_for_a_vague_request() {
        let r = mac();
        let h = ScreenHints {
            tabs: true,
            ..ScreenHints::default()
        };
        let s = picked(&r, "close that", h);
        assert!(s.contains("browser_tab_close"));
        let s = picked(&r, "close that", ScreenHints::default());
        assert!(s.contains("window_close"), "close also opens window tools");
    }

    #[test]
    fn a_vague_change_offers_every_changeable_family() {
        let r = mac();
        let s = picked(&r, "make it a bit lower", ScreenHints::default());
        assert!(s.contains("audio_change_volume") && s.contains("display_change_brightness"));
    }

    #[test]
    fn drag_only_when_asked() {
        let r = mac();
        assert!(!picked(&r, "click the send button", ScreenHints::default()).contains("ui_drag"));
        assert!(
            picked(&r, "drag the file onto the folder", ScreenHints::default()).contains("ui_drag")
        );
    }

    #[test]
    fn no_cue_at_all_offers_everything() {
        let r = mac();
        let s = r.select("hmm what about that", ScreenHints::default());
        assert!(s.tools.is_none());
        assert_eq!(s.count(r.total()), r.total());
    }

    #[test]
    fn with_a_screen_a_cueless_request_gets_the_core_not_everything() {
        let r = mac();
        let h = ScreenHints {
            screen: true,
            ..ScreenHints::default()
        };
        let s = r.select("reply to the second one", h);
        let t = s.tools.expect("offered the core");
        assert!(t.contains(&"ui_click".to_string()) && !t.contains(&"audio_mute".to_string()));
        assert_eq!(t[0], "ui_click", "core first, in a fixed order");
    }

    #[test]
    fn inflections_match() {
        let r = mac();
        assert!(picked(&r, "muting the speakers", ScreenHints::default()).contains("audio_mute"));
        assert!(picked(&r, "closing tabs", ScreenHints::default()).contains("browser_tab_close"));
    }
}

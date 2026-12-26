//! `[cursor]`: the separate NightFoll pointer on the Mac and how coordinate input reaches apps.

use serde::{Deserialize, Serialize};

/// Input routes the Mac executor knows (`input_route`).
pub const INPUT_ROUTES: [&str; 5] = ["auto", "ax", "pid", "hid", "legacy"];

/// The agent cursor. Passed to the Mac executor as `NIGHTFOLL_AGENT_CURSOR`, `NIGHTFOLL_CURSOR_MS`,
/// `NIGHTFOLL_CURSOR_IDLE_MS`, `NIGHTFOLL_INPUT_ROUTE`, `NIGHTFOLL_CURSOR_CHROMIUM_PID` and
/// `NIGHTFOLL_CURSOR_BACKGROUND_PID`, `NIGHTFOLL_CURSOR_CAPTION` and `NIGHTFOLL_CURSOR_CAPTION_CHARS`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CursorConfig {
    /// Draw a separate NightFoll cursor and keep the user's own pointer where it is. Off: the old
    /// behaviour (the real pointer moves, nothing is drawn).
    pub agent_cursor: bool,
    /// Time the cursor takes to glide to a target at a long distance, in milliseconds (0 to 800).
    pub glide_ms: u32,
    /// The cursor fades out after this long without an action, in milliseconds.
    pub idle_fade_ms: u32,
    /// `auto` (accessibility action, then events posted to the app's process, then the real pointer
    /// with the user's pointer put back), `ax`, `pid`, `hid` or `legacy`.
    pub input_route: String,
    /// Send events to Chromium and Electron apps by the SkyLight per-process post instead of using the
    /// real pointer for them. Needs a live trial, off by default.
    pub chromium_pid: bool,
    /// Send events to windows of an app that is not in front by the per-process post.
    pub background_pid: bool,
    /// Show a short one-line caption under the cursor ("Opening YouTube", "Already on", "Which
    /// tab?"). It is built from what the agent already knows, rides on the messages it already
    /// sends and never costs a model call or a wait. Off: no caption is sent or drawn.
    pub caption: bool,
    /// Longest caption in characters (12 to 60). A longer one is cut at a word with an ellipsis.
    pub caption_chars: u32,
}

/// Longest caption any executor draws, whatever the setting.
pub const CAPTION_CHARS_MAX: u32 = 60;

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            agent_cursor: true,
            glide_ms: 420,
            idle_fade_ms: 4000,
            input_route: "auto".into(),
            chromium_pid: false,
            background_pid: false,
            caption: true,
            caption_chars: 32,
        }
    }
}

fn flag(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

impl CursorConfig {
    /// Apply the `NIGHTFOLL_*` overrides read through `get`.
    pub fn apply_env(&mut self, get: &impl Fn(&str) -> Option<String>) {
        if let Some(b) = get("NIGHTFOLL_AGENT_CURSOR").as_deref().and_then(flag) {
            self.agent_cursor = b;
        }
        if let Some(n) = get("NIGHTFOLL_CURSOR_MS").and_then(|v| v.trim().parse().ok()) {
            self.glide_ms = n;
        }
        if let Some(n) = get("NIGHTFOLL_CURSOR_IDLE_MS").and_then(|v| v.trim().parse().ok()) {
            self.idle_fade_ms = n;
        }
        if let Some(v) = get("NIGHTFOLL_INPUT_ROUTE").filter(|v| !v.trim().is_empty()) {
            self.input_route = v.trim().to_ascii_lowercase();
        }
        if let Some(b) = get("NIGHTFOLL_CURSOR_CHROMIUM_PID")
            .as_deref()
            .and_then(flag)
        {
            self.chromium_pid = b;
        }
        if let Some(b) = get("NIGHTFOLL_CURSOR_BACKGROUND_PID")
            .as_deref()
            .and_then(flag)
        {
            self.background_pid = b;
        }
        if let Some(b) = get("NIGHTFOLL_CURSOR_CAPTION").as_deref().and_then(flag) {
            self.caption = b;
        }
        if let Some(n) = get("NIGHTFOLL_CURSOR_CAPTION_CHARS").and_then(|v| v.trim().parse().ok()) {
            self.caption_chars = n;
        }
    }

    /// Problems with the values, for `Config::validate`.
    pub fn problems(&self) -> Vec<String> {
        let mut errs = Vec::new();
        if self.glide_ms > 800 {
            errs.push("cursor.glide_ms must be at most 800".into());
        }
        if !(300..=30_000).contains(&self.idle_fade_ms) {
            errs.push("cursor.idle_fade_ms must be within 300..=30000".into());
        }
        if !INPUT_ROUTES.contains(&self.input_route.as_str()) {
            errs.push(format!(
                "cursor.input_route must be one of {}",
                INPUT_ROUTES.join(", ")
            ));
        }
        if !(12..=CAPTION_CHARS_MAX).contains(&self.caption_chars) {
            errs.push(format!(
                "cursor.caption_chars must be within 12..={CAPTION_CHARS_MAX}"
            ));
        }
        errs
    }

    /// The environment the Mac executor reads.
    pub fn executor_env(&self) -> Vec<(String, String)> {
        let b = |v: bool| if v { "1" } else { "0" }.to_string();
        vec![
            ("NIGHTFOLL_AGENT_CURSOR".into(), b(self.agent_cursor)),
            ("NIGHTFOLL_CURSOR_MS".into(), self.glide_ms.to_string()),
            (
                "NIGHTFOLL_CURSOR_IDLE_MS".into(),
                self.idle_fade_ms.to_string(),
            ),
            ("NIGHTFOLL_INPUT_ROUTE".into(), self.input_route.clone()),
            ("NIGHTFOLL_CURSOR_CHROMIUM_PID".into(), b(self.chromium_pid)),
            (
                "NIGHTFOLL_CURSOR_BACKGROUND_PID".into(),
                b(self.background_pid),
            ),
            ("NIGHTFOLL_CURSOR_CAPTION".into(), b(self.caption)),
            (
                "NIGHTFOLL_CURSOR_CAPTION_CHARS".into(),
                self.caption_chars.to_string(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn on_by_default_with_auto_route() {
        let c = Config::default().cursor;
        assert!(c.agent_cursor);
        assert_eq!((c.glide_ms, c.idle_fade_ms), (420, 4000));
        assert_eq!(c.input_route, "auto");
        assert!(!c.chromium_pid && !c.background_pid);
        assert!(c.problems().is_empty());
    }

    #[test]
    fn reads_the_cursor_block_and_rejects_unknown_keys() {
        let c = Config::from_toml(
            "[cursor]\nagent_cursor = false\nglide_ms = 200\ninput_route = \"hid\"\nchromium_pid = true\n",
            "t",
        )
        .unwrap();
        assert!(!c.cursor.agent_cursor);
        assert_eq!(c.cursor.glide_ms, 200);
        assert_eq!(c.cursor.input_route, "hid");
        assert!(c.cursor.chromium_pid);
        assert!(Config::from_toml("[cursor]\nbogus = 1\n", "t").is_err());
    }

    #[test]
    fn env_overrides_and_validation() {
        let mut c = Config::default();
        c.apply_env(|k| match k {
            "NIGHTFOLL_AGENT_CURSOR" => Some("0".into()),
            "NIGHTFOLL_CURSOR_MS" => Some("90".into()),
            "NIGHTFOLL_INPUT_ROUTE" => Some(" PID ".into()),
            _ => None,
        });
        assert!(!c.cursor.agent_cursor);
        assert_eq!(c.cursor.glide_ms, 90);
        assert_eq!(c.cursor.input_route, "pid");
        c.validate().unwrap();
        c.cursor.input_route = "teleport".into();
        assert!(c
            .validate()
            .unwrap_err()
            .to_string()
            .contains("input_route"));
        c.cursor.input_route = "auto".into();
        c.cursor.glide_ms = 900;
        assert!(c.validate().unwrap_err().to_string().contains("glide_ms"));
    }

    #[test]
    fn caption_settings_default_read_and_validate() {
        let c = Config::default().cursor;
        assert!(c.caption);
        assert_eq!(c.caption_chars, 32);
        let c = Config::from_toml("[cursor]\ncaption = false\ncaption_chars = 24\n", "t").unwrap();
        assert!(!c.cursor.caption);
        assert_eq!(c.cursor.caption_chars, 24);
        let mut c = Config::default();
        c.apply_env(|k| match k {
            "NIGHTFOLL_CURSOR_CAPTION" => Some("off".into()),
            "NIGHTFOLL_CURSOR_CAPTION_CHARS" => Some("40".into()),
            _ => None,
        });
        assert!(!c.cursor.caption);
        assert_eq!(c.cursor.caption_chars, 40);
        c.validate().unwrap();
        c.cursor.caption_chars = 5;
        assert!(c
            .validate()
            .unwrap_err()
            .to_string()
            .contains("caption_chars"));
        c.cursor.caption_chars = 200;
        assert!(c.validate().is_err());
    }

    #[test]
    fn executor_env_carries_every_setting() {
        let env = CursorConfig::default().executor_env();
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("NIGHTFOLL_AGENT_CURSOR"), Some("1"));
        assert_eq!(get("NIGHTFOLL_CURSOR_MS"), Some("420"));
        assert_eq!(get("NIGHTFOLL_INPUT_ROUTE"), Some("auto"));
        assert_eq!(get("NIGHTFOLL_CURSOR_CHROMIUM_PID"), Some("0"));
        assert_eq!(get("NIGHTFOLL_CURSOR_CAPTION"), Some("1"));
        assert_eq!(get("NIGHTFOLL_CURSOR_CAPTION_CHARS"), Some("32"));
        assert_eq!(env.len(), 8);
    }
}

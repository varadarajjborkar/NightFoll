//! A fake phone for tests and `nf-exec-android --mock`: a Reels-style feed with a like button
//! that really toggles when tapped and a next video that really advances on a swipe up. It lets
//! the agent, the doomscroll skill and the executor be exercised end to end with no device. The
//! screens are synthetic (shaped after common feed layouts, not captured from a real app).

use crate::adb::Adb;
use crate::image::solid_png;
use crate::result::ToolError;
use std::sync::Mutex;

const UNLIKED: &str = include_str!("../tests/fixtures/reels_unliked.xml");
const LIKED: &str = include_str!("../tests/fixtures/reels_liked.xml");
const LOGIN: &str = include_str!("../tests/fixtures/login.xml");

#[derive(Debug, Clone, Default)]
pub struct PhoneState {
    pub liked: bool,
    /// Index of the video on screen; a swipe up moves to the next one and clears the like.
    pub video: u32,
    pub taps: Vec<(i64, i64)>,
    pub swipes: Vec<(i64, i64, i64, i64, i64)>,
    pub login_screen: bool,
}

pub struct FakePhone {
    state: Mutex<PhoneState>,
    log: Mutex<Vec<String>>,
}

const LIKE_BOX: (i64, i64, i64, i64) = (920, 1180, 1040, 1300);

impl FakePhone {
    pub fn new() -> Self {
        FakePhone {
            state: Mutex::new(PhoneState::default()),
            log: Mutex::new(Vec::new()),
        }
    }

    /// Start on a login screen with a focused password field instead of the feed.
    pub fn on_login() -> Self {
        let p = Self::new();
        p.state.lock().unwrap().login_screen = true;
        p
    }

    pub fn state(&self) -> PhoneState {
        self.state.lock().unwrap().clone()
    }

    pub fn commands(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn xml(&self) -> String {
        let s = self.state.lock().unwrap();
        if s.login_screen {
            return LOGIN.to_string();
        }
        let base = if s.liked { LIKED } else { UNLIKED };
        base.replace(
            "Sunrise at the lake",
            &format!("Video number {} at the lake", s.video + 1),
        )
    }

    fn numbers(command: &str, prefix: &str) -> Vec<i64> {
        command
            .split(prefix)
            .nth(1)
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .filter_map(|t| t.parse::<i64>().ok())
            .collect()
    }

    fn handle(&self, command: &str) -> String {
        self.log.lock().unwrap().push(command.to_string());
        if command.contains("getprop ro.product.model") {
            return "model=Pixel 8\nmanufacturer=Google\nrelease=14\nsdk=34\npatch=2026-10-05\nlocale=en-IN\nlocale_default=\ndevice=shiba\n\
Physical size: 1080x2400\nPhysical density: 420\n  SurfaceOrientation: 0\n    level: 76\n  mWakefulness=Awake\n  mCurrentFocus=Window{9a1 u0 com.demo.reels/com.demo.reels.MainActivity}\n"
                .to_string();
        }
        if command.starts_with("wm size") {
            return "Physical size: 1080x2400\nPhysical density: 420\n  SurfaceOrientation: 0\n"
                .to_string();
        }
        if command.contains("uiautomator dump") {
            return self.xml();
        }
        if command.starts_with("dumpsys window | grep -m1 mCurrentFocus") {
            return "  mCurrentFocus=Window{9a1 u0 com.demo.reels/com.demo.reels.MainActivity}\n    * Recent #0: I{cmp=com.demo.reels/com.demo.reels.MainActivity}\n    * Recent #1: I{cmp=com.android.chrome/.Main}\n".to_string();
        }
        if command.starts_with("pm list packages -3") {
            return "package:com.demo.reels\npackage:com.android.chrome\n".to_string();
        }
        if command.starts_with("pm list packages") {
            return "package:com.demo.reels\npackage:com.android.chrome\npackage:com.android.settings\npackage:com.instagram.android\n".to_string();
        }
        if command.starts_with("cmd package resolve-activity") {
            let pkg = command.split_whitespace().last().unwrap_or("");
            return format!("priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=true\n{pkg}/.MainActivity\n");
        }
        if command.starts_with("am start") {
            return "Starting: Intent { cmp=com.demo.reels/.MainActivity }\n".to_string();
        }
        if command.starts_with("input tap") {
            let n = Self::numbers(command, "input tap");
            if n.len() >= 2 {
                let mut s = self.state.lock().unwrap();
                s.taps.push((n[0], n[1]));
                let (l, t, r, b) = LIKE_BOX;
                if !s.login_screen && n[0] >= l && n[0] < r && n[1] >= t && n[1] < b {
                    s.liked = !s.liked;
                }
            }
            return String::new();
        }
        if command.starts_with("input swipe") {
            let n = Self::numbers(command, "input swipe");
            if n.len() >= 4 {
                let mut s = self.state.lock().unwrap();
                s.swipes
                    .push((n[0], n[1], n[2], n[3], n.get(4).copied().unwrap_or(0)));
                if n[1] - n[3] >= 400 && !s.login_screen {
                    s.video += 1;
                    s.liked = false;
                }
            }
            return String::new();
        }
        String::new()
    }
}

impl Default for FakePhone {
    fn default() -> Self {
        Self::new()
    }
}

impl Adb for FakePhone {
    fn shell(&self, command: &str) -> Result<String, ToolError> {
        Ok(self.handle(command))
    }
    fn exec_out(&self, command: &str) -> Result<Vec<u8>, ToolError> {
        self.log.lock().unwrap().push(command.to_string());
        if command.starts_with("screencap") {
            Ok(solid_png(1080, 2400, [30, 60, 90]))
        } else {
            Ok(Vec::new())
        }
    }
    fn serial(&self) -> Option<String> {
        Some("fake-phone".to_string())
    }
}

//! A fake phone for tests and `nf-exec-android --mock`: a Reels-style feed with a like button
//! that really toggles when tapped and a next video that really advances on a swipe up. It lets
//! the agent, the doomscroll skill and the executor be exercised end to end with no device. The
//! screens are synthetic (shaped after common feed layouts, not captured from a real app).

use crate::adb::Adb;
use crate::image::{rects_png, rects_raw, solid_png};
use crate::result::ToolError;
use std::sync::Mutex;

const UNLIKED: &str = include_str!("../tests/fixtures/reels_unliked.xml");
const LIKED: &str = include_str!("../tests/fixtures/reels_liked.xml");
const LOGIN: &str = include_str!("../tests/fixtures/login.xml");
const SHORT: &str = include_str!("../tests/fixtures/short_playing.xml");

#[derive(Debug, Clone, Default)]
pub struct PhoneState {
    pub liked: bool,
    /// Index of the video on screen; a swipe up moves to the next one and clears the like.
    pub video: u32,
    pub taps: Vec<(i64, i64)>,
    pub swipes: Vec<(i64, i64, i64, i64, i64)>,
    pub login_screen: bool,
    /// A Short that is playing: the tree holds only the bottom tabs and the progress slider (as
    /// on the real phone), the like button is only in the screenshot, and a tap on its box
    /// toggles it.
    pub short_playing: bool,
}

pub struct FakePhone {
    state: Mutex<PhoneState>,
    log: Mutex<Vec<String>>,
    /// The focused window (`package/activity`) that `dumpsys window` reports.
    focus: Mutex<(String, String)>,
}

const LIKE_BOX: (i64, i64, i64, i64) = (920, 1180, 1040, 1300);

impl FakePhone {
    pub fn new() -> Self {
        FakePhone {
            state: Mutex::new(PhoneState::default()),
            log: Mutex::new(Vec::new()),
            focus: Mutex::new((
                "com.demo.reels".to_string(),
                "com.demo.reels.MainActivity".to_string(),
            )),
        }
    }

    /// Report this package and activity as the focused window (to test what the agent does in a
    /// banking app, a settings screen and so on).
    pub fn focused(self, package: &str, activity: &str) -> Self {
        *self.focus.lock().unwrap() = (package.to_string(), activity.to_string());
        self
    }

    /// Start on a login screen with a focused password field instead of the feed.
    pub fn on_login() -> Self {
        let p = Self::new();
        p.state.lock().unwrap().login_screen = true;
        p
    }

    /// Start on a playing Short: the like button is not in the tree, only in the screenshot.
    pub fn playing_short() -> Self {
        let p = Self::new();
        p.state.lock().unwrap().short_playing = true;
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
        if s.short_playing {
            return SHORT.to_string();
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
            let (pkg, act) = self.focus.lock().unwrap().clone();
            return format!("  mCurrentFocus=Window{{9a1 u0 {pkg}/{act}}}\n    * Recent #0: I{{cmp={pkg}/{act}}}\n    * Recent #1: I{{cmp=com.android.chrome/.Main}}\n");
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
            let raw = command.trim() == "screencap";
            let s = self.state.lock().unwrap();
            let (bg, rects) = if s.short_playing {
                // the heart is drawn in the like box: a small white outline, then a big red fill
                let (l, t, r, b) = LIKE_BOX;
                let (cx, cy) = ((l + r) / 2, (t + b) / 2);
                let (half, colour) = if s.liked {
                    (50, [230, 30, 50])
                } else {
                    (20, [250, 250, 250])
                };
                let (x0, y0) = ((cx - half) as u32, (cy - half) as u32);
                let (x1, y1) = ((cx + half) as u32, (cy + half) as u32);
                (
                    [30, 60, 90],
                    vec![(0, 0, 1080, 160, [20, 20, 20]), (x0, y0, x1, y1, colour)],
                )
            } else {
                ([30, 60, 90], Vec::new())
            };
            return Ok(if raw {
                rects_raw(1080, 2400, bg, &rects)
            } else if rects.is_empty() {
                solid_png(1080, 2400, bg)
            } else {
                rects_png(1080, 2400, bg, &rects)
            });
        }
        Ok(Vec::new())
    }
    fn serial(&self) -> Option<String> {
        Some("fake-phone".to_string())
    }
}

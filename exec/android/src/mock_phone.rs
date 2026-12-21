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
/// Real YouTube trees (anonymised): a Short with the comments sheet open, and one without.
const YT_SHEET: &str = include_str!("../tests/fixtures/yt_comments_open.xml");
const YT_NO_SHEET: &str = include_str!("../tests/fixtures/yt_watch_no_sheet.xml");
/// Where the comments bubble is drawn on the real-YouTube screen (the spot the grounder is
/// given on the real phone), and the Reply icon of the first comment when the sheet is open.
const YT_COMMENT_BOX: (i64, i64, i64, i64) = (940, 1283, 1040, 1383);
const YT_REPLY_ICON: (i64, i64, i64, i64) = (436, 1113, 480, 1157);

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
    /// The chat list screen with named controls (Settings, a search bar, chats, Subscribe).
    pub chats_screen: bool,
    /// A comments sheet is open over the feed or the Short.
    pub comments_open: bool,
    /// How far the comments sheet was scrolled (each swipe up inside it adds one page).
    pub comments_page: u32,
    /// The name of the last named control that a tap hit (`Settings`, `Subscribe`, a chat row).
    pub hit: Option<String>,
    /// Subscribe was tapped (on the chat screen or on the Short).
    pub subscribed: bool,
    /// Taps on the comments sheet's controls count here (never a comment posted).
    pub back_presses: u32,
    /// The video behind the buttons changes between two screenshots (a real Short keeps moving).
    pub moving_background: bool,
    /// Screenshots taken so far.
    pub captures: u32,
    /// The screen is the real YouTube Short tree (see [`FakePhone::on_real_youtube`]).
    pub real_youtube: bool,
    /// Tree reads still to be answered with the screen before the sheet slid in.
    pub sheet_delay_reads: u32,
}

pub struct FakePhone {
    state: Mutex<PhoneState>,
    log: Mutex<Vec<String>>,
    /// The focused window (`package/activity`) that `dumpsys window` reports.
    focus: Mutex<(String, String)>,
}

const LIKE_BOX: (i64, i64, i64, i64) = (920, 1180, 1040, 1300);
/// The comment button of the feed (a node in the tree) and of a playing Short (only drawn).
const COMMENT_BOX: (i64, i64, i64, i64) = (920, 1400, 1040, 1520);
/// The Subscribe pill of a playing Short (only drawn, not in the tree).
const SUBSCRIBE_BOX: (i64, i64, i64, i64) = (60, 2050, 300, 2130);
/// The comments sheet covers the lower part of the screen.
const SHEET_TOP: i64 = 900;

/// Named controls of the chat list screen: (name, bounds).
type Bounds = (i64, i64, i64, i64);

const CHAT_HITS: &[(&str, Bounds)] = &[
    ("Settings", (900, 100, 1040, 220)),
    ("Search", (40, 240, 860, 340)),
    ("Subscribe", (40, 2000, 400, 2100)),
    ("Rahul Sharma", (0, 400, 1080, 560)),
    ("Priya Nair", (0, 560, 1080, 720)),
    ("Rahul Verma", (0, 720, 1080, 880)),
];

fn node(
    class: &str,
    id: &str,
    text: &str,
    desc: &str,
    flags: &str,
    b: (i64, i64, i64, i64),
    children: &str,
) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let has = |f: &str| flags.split(',').any(|x| x == f);
    format!(
        "<node index=\"0\" text=\"{}\" resource-id=\"{}\" class=\"{}\" package=\"com.demo.reels\" content-desc=\"{}\" checkable=\"false\" checked=\"false\" clickable=\"{}\" enabled=\"true\" focusable=\"{}\" focused=\"false\" scrollable=\"{}\" long-clickable=\"false\" password=\"false\" selected=\"false\" bounds=\"[{},{}][{},{}]\"{}",
        esc(text),
        id,
        class,
        esc(desc),
        has("click"),
        has("click"),
        has("scroll"),
        b.0,
        b.1,
        b.2,
        b.3,
        if children.is_empty() {
            " />".to_string()
        } else {
            format!(">{children}</node>")
        }
    )
}

fn hierarchy(children: &str) -> String {
    format!(
        "<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>\n<hierarchy rotation=\"0\">{}</hierarchy>",
        node(
            "android.widget.FrameLayout",
            "",
            "",
            "",
            "",
            (0, 0, 1080, 2400),
            children
        )
    )
}

/// The chat list: Settings, a search bar, three chats (two Rahuls) and a Subscribe button.
fn chats_xml(subscribed: bool) -> String {
    let mut kids = String::new();
    kids.push_str(&node(
        "android.widget.ImageButton",
        "com.demo.reels:id/settings_button",
        "",
        "Settings",
        "click",
        CHAT_HITS[0].1,
        "",
    ));
    kids.push_str(&node(
        "android.widget.EditText",
        "com.demo.reels:id/search_bar",
        "Search",
        "",
        "click",
        CHAT_HITS[1].1,
        "",
    ));
    let rows = [
        ("Rahul Sharma", "hey bro, are you coming", "10:42"),
        ("Priya Nair", "ok see you there", "Yesterday"),
        ("Rahul Verma", "call me when free", "Monday"),
    ];
    for (i, (who, last, when)) in rows.iter().enumerate() {
        let b = CHAT_HITS[3 + i].1;
        let inner = format!(
            "{}{}{}",
            node(
                "android.widget.TextView",
                "",
                who,
                "",
                "",
                (160, b.1 + 10, 800, b.1 + 70),
                ""
            ),
            node(
                "android.widget.TextView",
                "",
                last,
                "",
                "",
                (160, b.1 + 80, 800, b.1 + 140),
                ""
            ),
            node(
                "android.widget.TextView",
                "",
                when,
                "",
                "",
                (860, b.1 + 10, 1040, b.1 + 70),
                ""
            ),
        );
        kids.push_str(&node(
            "android.view.ViewGroup",
            "com.demo.reels:id/chat_row",
            "",
            "",
            "click",
            b,
            &inner,
        ));
    }
    kids.push_str(&node(
        "android.widget.Button",
        "com.demo.reels:id/subscribe",
        if subscribed {
            "Subscribed"
        } else {
            "Subscribe"
        },
        "",
        "click",
        CHAT_HITS[2].1,
        "",
    ));
    hierarchy(&kids)
}

/// One comment as a YouTube-style block: author, age, text, Reply.
fn comment_block(y: i64, author: &str, age: &str, text: &str, extra: &str) -> String {
    let t = |s: &str, y0: i64| {
        node(
            "android.widget.TextView",
            "",
            s,
            "",
            "",
            (140, y0, 980, y0 + 60),
            "",
        )
    };
    let inner = format!(
        "{extra}{}{}{}{}",
        t(author, y),
        t(age, y + 60),
        t(text, y + 120),
        node(
            "android.widget.Button",
            "",
            "Reply",
            "",
            "click",
            (140, y + 190, 300, y + 250),
            ""
        ),
    );
    node(
        "android.view.ViewGroup",
        "com.demo.reels:id/comment",
        "",
        "",
        "",
        (0, y - 10, 1080, y + 260),
        &inner,
    )
}

/// The comments sheet (a bottom sheet over whatever is behind it). Page 0 holds a pinned comment,
/// an ad and three comments; page 1 holds three more.
fn comments_sheet(page: u32) -> String {
    let mut list = String::new();
    let rows: Vec<(&str, &str, &str, &str)> = if page == 0 {
        vec![
            ("@rahul_k", "2 days ago", "This one made my whole week, the edit is unreal", "Pinned by @travel.with.asha"),
            ("@priya.n", "1 day ago", "Which lake is this? I need to go there this summer with my whole family and a very long list of snacks", ""),
            ("@dev_m", "5 hours ago", "first", ""),
        ]
    } else {
        vec![
            ("@meera", "3 hours ago", "Saving this for later", ""),
            ("@arjun.s", "1 hour ago", "The music is perfect", ""),
            ("@zoya", "20 minutes ago", "Beautiful", ""),
        ]
    };
    let mut y = 1300;
    for (i, (a, age, text, pin)) in rows.iter().enumerate() {
        let extra = if pin.is_empty() {
            String::new()
        } else {
            node(
                "android.widget.TextView",
                "",
                pin,
                "",
                "",
                (140, y - 60, 980, y),
                "",
            )
        };
        list.push_str(&comment_block(y, a, age, text, &extra));
        y += 300;
        if page == 0 && i == 0 {
            // a sponsored row between comments: a label, a title and a button
            let ad = format!(
                "{}{}{}",
                node(
                    "android.widget.TextView",
                    "",
                    "Sponsored",
                    "",
                    "",
                    (140, y, 980, y + 50),
                    ""
                ),
                node(
                    "android.widget.TextView",
                    "",
                    "Fast shoes for slow days",
                    "",
                    "",
                    (140, y + 50, 980, y + 110),
                    ""
                ),
                node(
                    "android.widget.Button",
                    "",
                    "Shop now",
                    "",
                    "click",
                    (140, y + 120, 400, y + 190),
                    ""
                ),
            );
            list.push_str(&node(
                "android.view.ViewGroup",
                "com.demo.reels:id/ad",
                "",
                "",
                "",
                (0, y - 10, 1080, y + 200),
                &ad,
            ));
            y += 230;
        }
    }
    let sheet = format!(
        "{}{}{}{}",
        node(
            "android.widget.TextView",
            "com.demo.reels:id/sheet_title",
            "Comments",
            "",
            "",
            (60, SHEET_TOP + 20, 600, SHEET_TOP + 90),
            ""
        ),
        node(
            "android.widget.ImageButton",
            "com.demo.reels:id/sheet_close",
            "",
            "Close",
            "click",
            (940, SHEET_TOP + 20, 1040, SHEET_TOP + 100),
            ""
        ),
        node(
            "android.widget.EditText",
            "com.demo.reels:id/add_comment",
            "Add a comment...",
            "",
            "click",
            (60, SHEET_TOP + 110, 1020, SHEET_TOP + 210),
            ""
        ),
        node(
            "androidx.recyclerview.widget.RecyclerView",
            "com.demo.reels:id/comment_list",
            "",
            "",
            "scroll",
            (0, SHEET_TOP + 220, 1080, 2400),
            &list
        ),
    );
    node(
        "android.view.ViewGroup",
        "com.demo.reels:id/comments_sheet",
        "",
        "",
        "",
        (0, SHEET_TOP, 1080, 2400),
        &sheet,
    )
}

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

    /// A playing Short whose picture keeps moving: the background differs between screenshots.
    pub fn playing_moving_short() -> Self {
        let p = Self::playing_short();
        p.state.lock().unwrap().moving_background = true;
        p
    }

    /// Start on the chat list: Settings, a search bar, chats (two Rahuls) and a Subscribe button.
    pub fn on_chats() -> Self {
        let p = Self::new();
        p.state.lock().unwrap().chats_screen = true;
        p
    }

    /// The real YouTube screens (anonymised trees from a Galaxy M13): a Short with the comments
    /// sheet open (`sheet_open`) or without it. A tap on the comments bubble opens the sheet, but
    /// the first `delay_reads` tree reads after it still show the screen without the sheet (the
    /// slide-in animation). Taps on the sheet change nothing and are logged.
    pub fn on_real_youtube(sheet_open: bool, delay_reads: u32) -> Self {
        let p = Self::new().focused(
            "com.google.android.youtube",
            "com.google.android.youtube.app.honeycomb.Shell$HomeActivity",
        );
        {
            let mut s = p.state.lock().unwrap();
            s.real_youtube = true;
            s.short_playing = true;
            s.comments_open = sheet_open;
            s.sheet_delay_reads = delay_reads;
        }
        p
    }

    pub fn state(&self) -> PhoneState {
        self.state.lock().unwrap().clone()
    }

    pub fn commands(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn xml(&self) -> String {
        let mut s = self.state.lock().unwrap();
        if s.real_youtube {
            if !s.comments_open {
                return YT_NO_SHEET.to_string();
            }
            if s.sheet_delay_reads > 0 {
                s.sheet_delay_reads -= 1;
                return YT_NO_SHEET.to_string();
            }
            return YT_SHEET.to_string();
        }
        if s.login_screen {
            return LOGIN.to_string();
        }
        if s.chats_screen {
            return chats_xml(s.subscribed);
        }
        let base = if s.short_playing {
            SHORT.to_string()
        } else {
            let base = if s.liked { LIKED } else { UNLIKED };
            base.replace(
                "Sunrise at the lake",
                &format!("Video number {} at the lake", s.video + 1),
            )
        };
        if s.comments_open {
            // the sheet sits on top: it goes before the root's closing tags
            if let Some(at) = base.rfind("</node></hierarchy>") {
                let mut out = base.clone();
                out.insert_str(at, &comments_sheet(s.comments_page));
                return out;
            }
        }
        base
    }

    fn inside(b: (i64, i64, i64, i64), x: i64, y: i64) -> bool {
        x >= b.0 && x < b.2 && y >= b.1 && y < b.3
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
                if s.real_youtube {
                    if s.comments_open {
                        s.hit = Some("sheet".to_string());
                    } else if Self::inside(YT_COMMENT_BOX, n[0], n[1]) {
                        s.comments_open = true;
                    }
                } else if s.chats_screen {
                    s.hit = CHAT_HITS
                        .iter()
                        .find(|(_, b)| Self::inside(*b, n[0], n[1]))
                        .map(|(name, _)| (*name).to_string());
                    if s.hit.as_deref() == Some("Subscribe") {
                        s.subscribed = true;
                    }
                } else if s.comments_open {
                    // taps on the sheet change nothing here (the Close button is not modelled:
                    // the agent closes the sheet with back)
                    s.hit = Some("sheet".to_string());
                } else if !s.login_screen {
                    if Self::inside(LIKE_BOX, n[0], n[1]) {
                        s.liked = !s.liked;
                    }
                    if Self::inside(COMMENT_BOX, n[0], n[1]) {
                        s.comments_open = true;
                        s.comments_page = 0;
                    }
                    if s.short_playing && Self::inside(SUBSCRIBE_BOX, n[0], n[1]) {
                        s.subscribed = true;
                        s.hit = Some("Subscribe".to_string());
                    }
                }
            }
            return String::new();
        }
        if command.starts_with("input keyevent 4") {
            let mut s = self.state.lock().unwrap();
            s.back_presses += 1;
            s.comments_open = false;
            return String::new();
        }
        if command.starts_with("input swipe") {
            let n = Self::numbers(command, "input swipe");
            if n.len() >= 4 {
                let mut s = self.state.lock().unwrap();
                s.swipes
                    .push((n[0], n[1], n[2], n[3], n.get(4).copied().unwrap_or(0)));
                if n[1] - n[3] >= 400 && !s.login_screen {
                    if s.comments_open {
                        // inside the sheet a swipe up scrolls the comments, not the feed
                        s.comments_page = (s.comments_page + 1).min(1);
                    } else {
                        s.video += 1;
                        s.liked = false;
                    }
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
            let mut s = self.state.lock().unwrap();
            s.captures += 1;
            // every other picture is bright (a different scene behind the same buttons)
            let bright = s.moving_background && s.captures % 2 == 0;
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
                let (cl, ct, cr, cb) = if s.real_youtube {
                    YT_COMMENT_BOX
                } else {
                    COMMENT_BOX
                };
                let (sl, st, sr, sb) = SUBSCRIBE_BOX;
                let mut icons = vec![(0, 0, 1080, 160, [20, 20, 20]), (x0, y0, x1, y1, colour)];
                if s.real_youtube && s.comments_open && s.sheet_delay_reads == 0 {
                    // the Reply icon of the first comment is white ink too
                    let (rl, rt, rr, rb) = YT_REPLY_ICON;
                    icons.push((rl as u32, rt as u32, rr as u32, rb as u32, [250, 250, 250]));
                }
                (
                    if bright {
                        [225, 235, 240]
                    } else {
                        [30, 60, 90]
                    },
                    [
                        icons,
                        vec![
                            // the comment bubble and the Subscribe pill (white)
                            (
                                ((cl + cr) / 2 - 22) as u32,
                                ((ct + cb) / 2 - 22) as u32,
                                ((cl + cr) / 2 + 22) as u32,
                                ((ct + cb) / 2 + 22) as u32,
                                [250, 250, 250],
                            ),
                            (
                                (sl + 20) as u32,
                                (st + 20) as u32,
                                (sr - 20) as u32,
                                (sb - 20) as u32,
                                [240, 240, 240],
                            ),
                        ],
                    ]
                    .concat(),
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

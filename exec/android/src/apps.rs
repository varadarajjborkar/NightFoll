//! App names to Android package names. `pm list packages` gives packages but not display names,
//! so a spoken name is resolved through an alias table first and a package-segment match second.
//! The phone app (Phase 1) reads real labels from PackageManager and replaces this guess.

/// (spoken names, candidate packages in preference order). The first installed candidate wins.
const ALIASES: &[(&[&str], &[&str])] = &[
    (
        &["instagram", "insta", "ig", "reels"],
        &["com.instagram.android"],
    ),
    (
        &["youtube", "you tube", "shorts", "youtube shorts"],
        &["com.google.android.youtube"],
    ),
    (
        &["youtube music", "yt music"],
        &["com.google.android.apps.youtube.music"],
    ),
    (
        &["tiktok", "tik tok"],
        &["com.zhiliaoapp.musically", "com.ss.android.ugc.trill"],
    ),
    (&["whatsapp", "whats app", "watsapp"], &["com.whatsapp"]),
    (&["whatsapp business"], &["com.whatsapp.w4b"]),
    (&["facebook", "fb"], &["com.facebook.katana"]),
    (&["messenger"], &["com.facebook.orca"]),
    (&["x", "twitter"], &["com.twitter.android"]),
    (&["snapchat", "snap"], &["com.snapchat.android"]),
    (&["telegram"], &["org.telegram.messenger"]),
    (&["signal"], &["org.thoughtcrime.securesms"]),
    (&["discord"], &["com.discord"]),
    (&["reddit"], &["com.reddit.frontpage"]),
    (&["linkedin"], &["com.linkedin.android"]),
    (&["pinterest"], &["com.pinterest"]),
    (&["spotify"], &["com.spotify.music"]),
    (&["netflix"], &["com.netflix.mediaclient"]),
    (
        &["prime video", "amazon prime"],
        &["com.amazon.avod.thirdpartyclient"],
    ),
    (
        &["hotstar", "disney hotstar", "jiohotstar"],
        &["in.startv.hotstar"],
    ),
    (
        &["amazon", "amazon shopping"],
        &[
            "com.amazon.mShop.android.shopping",
            "in.amazon.mShop.android.shopping",
        ],
    ),
    (&["flipkart"], &["com.flipkart.android"]),
    (&["swiggy"], &["in.swiggy.android"]),
    (&["zomato"], &["com.application.zomato"]),
    (&["paytm"], &["net.one97.paytm"]),
    (&["phonepe", "phone pe"], &["com.phonepe.app"]),
    (
        &["google pay", "gpay", "g pay"],
        &["com.google.android.apps.nbu.paisa.user"],
    ),
    (&["uber"], &["com.ubercab"]),
    (&["ola"], &["com.olacabs.customer"]),
    (
        &["chrome", "google chrome", "browser"],
        &["com.android.chrome"],
    ),
    (&["firefox"], &["org.mozilla.firefox"]),
    (&["gmail", "mail"], &["com.google.android.gm"]),
    (&["maps", "google maps"], &["com.google.android.apps.maps"]),
    (
        &["photos", "google photos", "gallery"],
        &[
            "com.google.android.apps.photos",
            "com.sec.android.gallery3d",
        ],
    ),
    (
        &["play store", "google play", "playstore"],
        &["com.android.vending"],
    ),
    (&["settings"], &["com.android.settings"]),
    (
        &["camera"],
        &[
            "com.google.android.GoogleCamera",
            "com.android.camera",
            "com.sec.android.app.camera",
        ],
    ),
    (
        &["clock", "alarm"],
        &[
            "com.google.android.deskclock",
            "com.android.deskclock",
            "com.sec.android.app.clockpackage",
        ],
    ),
    (
        &["calendar", "google calendar"],
        &[
            "com.google.android.calendar",
            "com.samsung.android.calendar",
        ],
    ),
    (
        &["calculator"],
        &[
            "com.google.android.calculator",
            "com.android.calculator2",
            "com.sec.android.app.popupcalculator",
        ],
    ),
    (
        &["contacts"],
        &[
            "com.google.android.contacts",
            "com.android.contacts",
            "com.samsung.android.contacts",
        ],
    ),
    (
        &["phone", "dialer", "call"],
        &[
            "com.google.android.dialer",
            "com.android.dialer",
            "com.samsung.android.dialer",
        ],
    ),
    (
        &["messages", "sms", "text messages"],
        &[
            "com.google.android.apps.messaging",
            "com.samsung.android.messaging",
            "com.android.mms",
        ],
    ),
    (
        &["files", "file manager"],
        &[
            "com.google.android.apps.nbu.files",
            "com.android.documentsui",
            "com.sec.android.app.myfiles",
        ],
    ),
    (
        &["drive", "google drive"],
        &["com.google.android.apps.docs"],
    ),
    (
        &["keep", "google keep", "notes"],
        &["com.google.android.keep"],
    ),
    (
        &["meet", "google meet"],
        &["com.google.android.apps.tachyon"],
    ),
    (&["zoom"], &["us.zoom.videomeetings"]),
    (&["teams", "microsoft teams"], &["com.microsoft.teams"]),
    (&["slack"], &["com.Slack"]),
];

/// A display name for a package: the first alias that lists it, else the last package segment.
pub fn display_name(pkg: &str) -> String {
    for (names, pkgs) in ALIASES {
        if pkgs.contains(&pkg) {
            let n = names[0];
            return n.split(' ').map(cap).collect::<Vec<_>>().join(" ");
        }
    }
    pkg.rsplit('.')
        .next()
        .map(cap)
        .unwrap_or_else(|| pkg.to_string())
}

fn cap(w: &str) -> String {
    let mut c = w.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

pub fn norm(s: &str) -> String {
    s.to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, PartialEq, Eq)]
pub enum Resolved {
    One(String),
    Ambiguous(Vec<String>),
    None,
}

/// Resolve what the user said to an installed package.
pub fn resolve(spoken: &str, installed: &[String]) -> Resolved {
    let s = norm(spoken);
    if s.is_empty() {
        return Resolved::None;
    }
    let has = |p: &str| installed.iter().any(|i| i == p);
    // an exact package name
    if s.contains('.') && has(&s) {
        return Resolved::One(s);
    }
    // the alias table
    for (names, pkgs) in ALIASES {
        if names.iter().any(|n| norm(n) == s) {
            if let Some(p) = pkgs.iter().find(|p| has(p)) {
                return Resolved::One((*p).to_string());
            }
        }
    }
    // a package whose segment equals the name ("whatsapp" in com.whatsapp), else contains it
    let squashed = s.replace(' ', "");
    let exact: Vec<String> = installed
        .iter()
        .filter(|p| p.split('.').any(|seg| seg.eq_ignore_ascii_case(&squashed)))
        .cloned()
        .collect();
    let hits = if exact.is_empty() {
        installed
            .iter()
            .filter(|p| squashed.len() >= 3 && p.to_ascii_lowercase().contains(&squashed))
            .cloned()
            .collect()
    } else {
        exact
    };
    match hits.len() {
        0 => Resolved::None,
        1 => Resolved::One(hits[0].clone()),
        _ => Resolved::Ambiguous(hits.into_iter().take(6).collect()),
    }
}

/// `pm list packages` lines (`package:com.x`) to package names.
pub fn parse_packages(text: &str) -> Vec<String> {
    let mut v: Vec<String> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:"))
        .map(|p| p.split_whitespace().next().unwrap_or("").to_string())
        .filter(|p| !p.is_empty())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The launcher component from `cmd package resolve-activity --brief`: the last line holding a `/`.
pub fn parse_component(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .rev()
        .find(|l| l.contains('/') && !l.contains(' ') && !l.starts_with("No activity"))
        .map(String::from)
}

/// True when the output of `am start` or `monkey` (stdout and stderr together) says the launch
/// did not happen: `Error type 3`, `does not exist`, an exception, `monkey aborted`.
pub fn launch_failed(out: &str) -> bool {
    out.contains("Error")
        || out.contains("Exception")
        || out.contains("does not exist")
        || out.contains("aborted")
        || out.contains("not found")
}

/// Package names (`cmp=pkg/Activity`) from `dumpsys activity recents`, newest first, deduplicated.
pub fn parse_recent_packages(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        let mut rest = l;
        while let Some(i) = rest.find("cmp=") {
            let tail = &rest[i + 4..];
            let pkg: String = tail
                .chars()
                .take_while(|c| *c != '/' && !c.is_whitespace() && *c != '}')
                .collect();
            let used = pkg.len().min(tail.len());
            if pkg.contains('.') && !out.contains(&pkg) {
                out.push(pkg);
            }
            rest = &tail[used..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pk(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn alias_picks_the_first_installed_candidate() {
        let inst = pk(&[
            "com.android.settings",
            "com.samsung.android.messaging",
            "com.instagram.android",
        ]);
        assert_eq!(
            resolve("Instagram", &inst),
            Resolved::One("com.instagram.android".into())
        );
        assert_eq!(
            resolve("reels", &inst),
            Resolved::One("com.instagram.android".into())
        );
        assert_eq!(
            resolve("messages", &inst),
            Resolved::One("com.samsung.android.messaging".into())
        );
        assert_eq!(
            resolve("settings", &inst),
            Resolved::One("com.android.settings".into())
        );
        assert_eq!(resolve("youtube", &inst), Resolved::None);
    }

    #[test]
    fn segment_and_ambiguity() {
        let inst = pk(&[
            "com.whatsapp",
            "com.whatsapp.w4b",
            "org.foo.zaptalk",
            "com.a.notes",
            "com.b.notes",
        ]);
        assert_eq!(
            resolve("whatsapp", &inst),
            Resolved::One("com.whatsapp".into())
        );
        assert_eq!(
            resolve("Zap Talk", &inst),
            Resolved::One("org.foo.zaptalk".into())
        );
        assert!(matches!(resolve("notes", &inst), Resolved::Ambiguous(v) if v.len() == 2));
        assert_eq!(
            resolve("com.whatsapp.w4b", &inst),
            Resolved::One("com.whatsapp.w4b".into())
        );
        assert_eq!(resolve("", &inst), Resolved::None);
    }

    #[test]
    fn display_names() {
        assert_eq!(display_name("com.instagram.android"), "Instagram");
        assert_eq!(display_name("org.foo.zaptalk"), "Zaptalk");
        assert_eq!(display_name("com.google.android.youtube"), "Youtube");
    }

    #[test]
    fn parsers() {
        assert_eq!(
            parse_packages("package:com.b\npackage:com.a\n\npackage:com.a"),
            ["com.a", "com.b"]
        );
        assert_eq!(
            parse_component("priority=0 preferredOrder=0 match=0x108000\ncom.instagram.android/.activities.MainTabActivity\n"),
            Some("com.instagram.android/.activities.MainTabActivity".into())
        );
        assert_eq!(parse_component("No activity found"), None);
        let r = "  * Recent #0: Task{1 #5 type=standard A=10 U=0 I{cmp=com.instagram.android/com.x.Main}\n  * Recent #1: I{cmp=com.android.chrome/.Main} I{cmp=com.instagram.android/.Y}";
        assert_eq!(
            parse_recent_packages(r),
            ["com.instagram.android", "com.android.chrome"]
        );
    }
}

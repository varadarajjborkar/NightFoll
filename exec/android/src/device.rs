//! What the phone is: display geometry and the `device_info` facts the agent uses to pick its
//! tool list and OS prompt block. All parsing is pure; the shell calls live in `tools.rs`.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Display {
    /// Width and height in the current rotation, physical pixels.
    pub w: i64,
    pub h: i64,
    pub dpi: i64,
    /// 0..3, quarter turns clockwise from the natural orientation.
    pub rotation: i64,
}

impl Display {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= 0.0 && y >= 0.0 && x < self.w as f64 && y < self.h as f64
    }

    /// Density-independent pixels to pixels.
    pub fn dp(&self, dp: f64) -> f64 {
        dp * self.dpi as f64 / 160.0
    }
}

/// First `<n>x<m>` pair after a label ("Physical size: 1080x2400", "Override size: ...").
/// An override wins over the physical size, as the system uses it.
fn parse_size(text: &str) -> Option<(i64, i64)> {
    let mut physical = None;
    let mut over = None;
    for line in text.lines() {
        let l = line.trim();
        let pair = l.rsplit(':').next().map(str::trim).and_then(|p| {
            let (a, b) = p.split_once('x')?;
            Some((a.trim().parse::<i64>().ok()?, b.trim().parse::<i64>().ok()?))
        });
        if l.starts_with("Override size") {
            over = pair;
        } else if l.starts_with("Physical size") {
            physical = pair;
        }
    }
    over.or(physical)
}

fn parse_density(text: &str) -> Option<i64> {
    let mut physical = None;
    let mut over = None;
    for line in text.lines() {
        let l = line.trim();
        let v = l
            .rsplit(':')
            .next()
            .and_then(|p| p.trim().parse::<i64>().ok());
        if l.starts_with("Override density") {
            over = v;
        } else if l.starts_with("Physical density") {
            physical = v;
        }
    }
    over.or(physical)
}

fn parse_orientation(text: &str) -> Option<i64> {
    text.lines()
        .find(|l| {
            // Android 13 and older: `SurfaceOrientation: N`; Android 14: viewport `Orientation: N`
            let t = l.trim_start();
            t.starts_with("SurfaceOrientation") || t.starts_with("Orientation:")
        })
        .and_then(|l| l.rsplit(':').next())
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|r| (0..4).contains(r))
}

/// Parse the output of `wm size; wm density; dumpsys input | grep SurfaceOrientation`.
pub fn parse_display(text: &str) -> Option<Display> {
    let (nw, nh) = parse_size(text)?;
    let rotation = parse_orientation(text).unwrap_or(0);
    let (w, h) = if rotation % 2 == 1 {
        (nh, nw)
    } else {
        (nw, nh)
    };
    Some(Display {
        w,
        h,
        dpi: parse_density(text).unwrap_or(420),
        rotation,
    })
}

/// `key=value` lines from the device_info script.
pub fn kv(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            let k = k.trim();
            if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !k.is_empty() {
                Some((k.to_string(), v.trim().to_string()))
            } else {
                None
            }
        })
        .collect()
}

/// `mCurrentFocus=Window{4f1 u0 com.app/com.app.Main}` gives `("com.app", "com.app.Main")`.
pub fn parse_focus(text: &str) -> Option<(String, String)> {
    let line = text
        .lines()
        .find(|l| l.contains("mCurrentFocus") || l.contains("mFocusedApp"))?;
    let tok = line.split_whitespace().find(|t| t.contains('/'))?;
    let tok = tok.trim_end_matches('}');
    let (pkg, act) = tok.split_once('/')?;
    // "u0" style tokens never contain '/', but a component may be `pkg/.Main`
    let act = if act.starts_with('.') {
        format!("{pkg}{act}")
    } else {
        act.to_string()
    };
    if pkg.contains('.') {
        Some((pkg.to_string(), act))
    } else {
        None
    }
}

pub fn parse_battery(text: &str) -> Option<i64> {
    text.lines().map(str::trim).find_map(|l| {
        l.strip_prefix("level:")
            .and_then(|v| v.trim().parse::<i64>().ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_prefers_override_and_swaps_on_rotation() {
        let t = "Physical size: 1080x2400\nOverride size: 1080x2340\nPhysical density: 420\nOverride density: 400\n  SurfaceOrientation: 1\n";
        let d = parse_display(t).unwrap();
        assert_eq!((d.w, d.h, d.dpi, d.rotation), (2340, 1080, 400, 1));
        let d = parse_display("Physical size: 1080x2400\nPhysical density: 420\n").unwrap();
        assert_eq!((d.w, d.h, d.dpi, d.rotation), (1080, 2400, 420, 0));
        assert!(parse_display("garbage").is_none());
    }

    #[test]
    fn display_reads_android_14_viewport_orientation() {
        // Android 14 has no SurfaceOrientation line; the viewport prints `Orientation: N`
        let t = "Physical size: 1080x2408\nPhysical density: 450\n      Orientation: 1\n";
        let d = parse_display(t).unwrap();
        assert_eq!((d.w, d.h, d.dpi, d.rotation), (2408, 1080, 450, 1));
        let t =
            "Physical size: 1080x2408\nPhysical density: 450\n        OrientationAware: false\n";
        assert_eq!(parse_display(t).unwrap().rotation, 0);
    }

    #[test]
    fn dp_and_contains() {
        let d = Display {
            w: 1080,
            h: 2400,
            dpi: 480,
            rotation: 0,
        };
        assert_eq!(d.dp(48.0), 144.0);
        assert!(d.contains(0.0, 0.0) && d.contains(1079.0, 2399.0));
        assert!(!d.contains(1080.0, 5.0) && !d.contains(-1.0, 5.0));
    }

    #[test]
    fn focus_battery_and_kv() {
        let f = "  mCurrentFocus=Window{4f1a2 u0 com.instagram.android/com.instagram.mainactivity.MainActivity}";
        assert_eq!(
            parse_focus(f),
            Some((
                "com.instagram.android".into(),
                "com.instagram.mainactivity.MainActivity".into()
            ))
        );
        assert_eq!(
            parse_focus("mCurrentFocus=Window{1 u0 NotificationShade}"),
            None
        );
        assert_eq!(
            parse_battery("  AC powered: false\n  level: 87\n  scale: 100"),
            Some(87)
        );
        let m = kv("model=Pixel 8\nsdk=34\nWindow{x}\nbad key=1");
        assert_eq!(m["model"], "Pixel 8");
        assert_eq!(m["sdk"], "34");
        assert!(!m.contains_key("bad key"));
    }
}

//! Near-miss click snapping (pure geometry, any host).
//!
//! A vision grounder often lands a few pixels outside a small control. When the point is within
//! `radius` pixels of an enabled, actionable control no larger than `max_w` x `max_h`, the click moves to
//! the control's centre. The rule (4 px, 160 x 64)
//! fixes near misses and never changes the target. To keep that promise only
//! actionable control types are candidates, a point already inside a control stays (set `centre_inside`
//! to centre those too), and two controls about equally near mean no snap.
//!
//! The Windows executor feeds this with UI Automation hit-testing (`win::uia::snap_click_point`); the
//! decision here is plain data, unit tested without a desktop. The macOS executor has the same rule in
//! `exec/mac/Sources/NFExecCore/Snap.swift`.

/// UIA control types worth a click. Containers, lists and list rows are never snap targets.
pub fn actionable(control_type: i32) -> bool {
    matches!(
        control_type,
        50000 // button
        | 50002 // check box
        | 50003 // combo box
        | 50004 // edit
        | 50005 // hyperlink
        | 50011 // menu item
        | 50013 // radio button
        | 50015 // slider
        | 50016 // spinner
        | 50019 // tab item
        | 50031 // split button
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapConfig {
    /// Furthest a point may be from a control's rectangle and still snap, in physical pixels. 0 is off.
    pub radius: f64,
    pub max_w: i32,
    pub max_h: i32,
    /// With two candidates, the runner-up must be at least this many times further away.
    pub ambiguity: f64,
    /// Also move points that are already inside a control to its centre.
    pub centre_inside: bool,
}

impl Default for SnapConfig {
    fn default() -> Self {
        SnapConfig { radius: 4.0, max_w: 160, max_h: 64, ambiguity: 1.6, centre_inside: false }
    }
}

impl SnapConfig {
    pub const OFF: SnapConfig = SnapConfig { radius: 0.0, max_w: 160, max_h: 64, ambiguity: 1.6, centre_inside: false };

    /// Defaults unless `NIGHTFOLL_SNAP_PX` says otherwise: `0` or `off` disables, a number up to 64 sets
    /// the radius, anything else keeps the default. `NIGHTFOLL_SNAP_CENTRE_INSIDE=1` centres inside points.
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> SnapConfig {
        let mut c = SnapConfig::default();
        if let Some(v) = get("NIGHTFOLL_SNAP_PX") {
            let v = v.trim().to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "off" | "false" | "no") {
                return SnapConfig::OFF;
            }
            if let Ok(d) = v.parse::<f64>() {
                if d > 0.0 && d <= 64.0 {
                    c.radius = d;
                }
            }
        }
        c.centre_inside = get("NIGHTFOLL_SNAP_CENTRE_INSIDE").as_deref() == Some("1");
        c
    }
}

/// An element found near the click: UIA control type, bounding rectangle (left, top, right, bottom with
/// right and bottom exclusive, as UIA reports it) and whether it is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub control_type: i32,
    pub rect: (i32, i32, i32, i32),
    pub enabled: bool,
}

impl Candidate {
    fn width(&self) -> i32 {
        self.rect.2 - self.rect.0
    }
    fn height(&self) -> i32 {
        self.rect.3 - self.rect.1
    }
    fn area(&self) -> i64 {
        i64::from(self.width()) * i64::from(self.height())
    }
    fn centre(&self) -> (i32, i32) {
        ((self.rect.0 + self.rect.2) / 2, (self.rect.1 + self.rect.3) / 2)
    }
    fn contains(&self, p: (i32, i32)) -> bool {
        p.0 >= self.rect.0 && p.0 < self.rect.2 && p.1 >= self.rect.1 && p.1 < self.rect.3
    }
    /// Distance from the pixel `p` to the rectangle (0 inside).
    fn distance(&self, p: (i32, i32)) -> f64 {
        let dx = (self.rect.0 - p.0).max(0).max(p.0 - (self.rect.2 - 1));
        let dy = (self.rect.1 - p.1).max(0).max(p.1 - (self.rect.3 - 1));
        f64::from(dx).hypot(f64::from(dy))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Off,
    NoCandidate,
    Inside,
    Nearest,
    Ambiguous,
    TooFar,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Off => "off",
            Reason::NoCandidate => "noCandidate",
            Reason::Inside => "inside",
            Reason::Nearest => "nearest",
            Reason::Ambiguous => "ambiguous",
            Reason::TooFar => "tooFar",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapResult {
    pub point: (i32, i32),
    pub reason: Reason,
    /// Control type of the element the decision is about, when there is one.
    pub control_type: Option<i32>,
}

impl SnapResult {
    pub fn moved(&self, from: (i32, i32)) -> bool {
        self.point != from
    }
}

impl SnapResult {
    /// Tool-result fields, the same keys as the macOS executor: `snap` is the decision; when the point
    /// moved, the original point, the control role and the distance moved follow, so a trial can measure
    /// every snap. Nothing is reported when snapping is off.
    pub fn fields(&self, from: (i32, i32), role: Option<&str>) -> Vec<(&'static str, serde_json::Value)> {
        use serde_json::json;
        if self.reason == Reason::Off {
            return Vec::new();
        }
        let mut v = vec![("snap", json!(self.reason.as_str()))];
        if self.moved(from) {
            let d = f64::from(self.point.0 - from.0).hypot(f64::from(self.point.1 - from.1));
            v.push(("snap_from_x", json!(from.0)));
            v.push(("snap_from_y", json!(from.1)));
            v.push(("snap_role", json!(role.unwrap_or("element"))));
            v.push(("snap_moved", json!((d * 10.0).round() / 10.0)));
        }
        v
    }
}

fn usable(c: &Candidate, cfg: &SnapConfig) -> bool {
    c.enabled
        && actionable(c.control_type)
        && c.width() >= 2
        && c.height() >= 2
        && c.width() <= cfg.max_w
        && c.height() <= cfg.max_h
}

/// Where to click for the predicted point `p` given the elements found around it.
pub fn apply(p: (i32, i32), candidates: &[Candidate], cfg: &SnapConfig) -> SnapResult {
    let stay = |reason, control_type| SnapResult { point: p, reason, control_type };
    if cfg.radius <= 0.0 {
        return stay(Reason::Off, None);
    }
    let mut pool: Vec<Candidate> = candidates.iter().copied().filter(|c| usable(c, cfg)).collect();
    pool.dedup();
    if pool.is_empty() {
        return stay(Reason::NoCandidate, None);
    }
    // Inside one or more controls: the smallest is the target; the point stays unless `centre_inside`.
    if let Some(c) = pool.iter().filter(|c| c.contains(p)).min_by_key(|c| c.area()) {
        let point = if cfg.centre_inside { c.centre() } else { p };
        return SnapResult { point, reason: Reason::Inside, control_type: Some(c.control_type) };
    }
    // Outside every control: the nearest within the radius, unless the runner-up is about as near.
    let mut ranked: Vec<(f64, Candidate)> = pool.iter().map(|c| (c.distance(p), *c)).collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (best_d, best) = ranked[0];
    if best_d > cfg.radius {
        return stay(Reason::TooFar, None);
    }
    if let Some((d2, c2)) = ranked.get(1) {
        if *d2 <= cfg.radius && *d2 < best_d * cfg.ambiguity && c2.rect != best.rect {
            return stay(Reason::Ambiguous, None);
        }
    }
    SnapResult { point: best.centre(), reason: Reason::Nearest, control_type: Some(best.control_type) }
}

/// Points to hit-test: the click itself and eight neighbours `radius` pixels away. A control whose
/// rectangle is within `radius` of the click always covers at least one of them.
pub fn probe_points(p: (i32, i32), radius: f64) -> Vec<(i32, i32)> {
    let r = radius.ceil().max(1.0) as i32;
    let mut out = vec![p];
    for dy in [-r, 0, r] {
        for dx in [-r, 0, r] {
            if dx != 0 || dy != 0 {
                out.push((p.0 + dx, p.1 + dy));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn btn(l: i32, t: i32, w: i32, h: i32) -> Candidate {
        Candidate { control_type: 50000, rect: (l, t, l + w, t + h), enabled: true }
    }
    fn cfg() -> SnapConfig {
        SnapConfig::default()
    }

    #[test]
    fn defaults() {
        let c = cfg();
        assert_eq!((c.radius, c.max_w, c.max_h), (4.0, 160, 64));
    }

    #[test]
    fn near_miss_within_four_pixels_goes_to_the_centre() {
        let b = btn(100, 100, 100, 40);
        let r = apply((97, 120), &[b], &cfg());
        assert_eq!((r.reason, r.point), (Reason::Nearest, (150, 120)));
        assert_eq!(r.control_type, Some(50000));
        // The last pixel of the rectangle is 99 + 100; 4 px past it still snaps, 5 does not.
        assert_eq!(apply((203, 120), &[b], &cfg()).reason, Reason::Nearest);
        assert_eq!(apply((204, 120), &[b], &cfg()).reason, Reason::TooFar);
        assert_eq!(apply((95, 120), &[b], &cfg()).reason, Reason::TooFar);
    }

    #[test]
    fn corner_distance_is_euclidean() {
        let b = btn(100, 100, 20, 20);
        // 3 px left and 3 px above the corner is 4.24 px away.
        assert_eq!(apply((97, 97), &[b], &cfg()).reason, Reason::TooFar);
        assert_eq!(apply((98, 98), &[b], &cfg()).reason, Reason::Nearest);
    }

    #[test]
    fn size_limit_and_state_and_type_filters() {
        let p = (97, 120);
        assert_eq!(apply(p, &[btn(100, 100, 160, 64)], &cfg()).reason, Reason::Nearest);
        assert_eq!(apply(p, &[btn(100, 100, 161, 40)], &cfg()).reason, Reason::NoCandidate);
        assert_eq!(apply(p, &[btn(100, 100, 100, 65)], &cfg()).reason, Reason::NoCandidate);
        let off = Candidate { enabled: false, ..btn(100, 100, 100, 40) };
        assert_eq!(apply(p, &[off], &cfg()).reason, Reason::NoCandidate);
        let group = Candidate { control_type: 50026, ..btn(100, 100, 100, 40) };
        let list_item = Candidate { control_type: 50007, ..btn(100, 100, 100, 40) };
        assert_eq!(apply(p, &[group, list_item], &cfg()).reason, Reason::NoCandidate);
    }

    #[test]
    fn inside_stays_unless_centre_inside() {
        let b = btn(100, 100, 100, 40);
        let r = apply((101, 101), &[b], &cfg());
        assert_eq!((r.reason, r.point), (Reason::Inside, (101, 101)));
        assert!(!r.moved((101, 101)));
        let c = SnapConfig { centre_inside: true, ..cfg() };
        assert_eq!(apply((101, 101), &[b], &c).point, (150, 120));
    }

    #[test]
    fn smallest_containing_control_wins() {
        let outer = Candidate { control_type: 50031, ..btn(90, 90, 120, 60) };
        let inner = btn(100, 100, 20, 20);
        let c = SnapConfig { centre_inside: true, ..cfg() };
        assert_eq!(apply((101, 101), &[outer, inner], &c).point, (110, 110));
    }

    #[test]
    fn two_equally_near_controls_mean_no_snap() {
        // Point 2 px from the first and 3 px from the second: ratio 1.5 < 1.6.
        let a = btn(100, 100, 20, 20);
        let b = btn(125, 100, 20, 20);
        assert_eq!(apply((122, 110), &[a, b], &cfg()).reason, Reason::Ambiguous);
        // 1 px from the first and 4 px from the second: a clear winner.
        let r = apply((121, 110), &[a, btn(126, 100, 20, 20)], &cfg());
        assert_eq!((r.reason, r.point), (Reason::Nearest, (110, 110)));
        // The same control reported twice (by two probes) is not ambiguity.
        assert_eq!(apply((97, 110), &[a, a], &cfg()).reason, Reason::Nearest);
    }

    #[test]
    fn off_and_env() {
        let r = apply((97, 120), &[btn(100, 100, 100, 40)], &SnapConfig::OFF);
        assert_eq!((r.reason, r.point), (Reason::Off, (97, 120)));
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            SnapConfig::from_env(move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()))
        };
        assert_eq!(env(&[]), SnapConfig::default());
        assert_eq!(env(&[("NIGHTFOLL_SNAP_PX", "0")]).radius, 0.0);
        assert_eq!(env(&[("NIGHTFOLL_SNAP_PX", "off")]).radius, 0.0);
        assert_eq!(env(&[("NIGHTFOLL_SNAP_PX", "9")]).radius, 9.0);
        assert_eq!(env(&[("NIGHTFOLL_SNAP_PX", "9999")]).radius, 4.0);
        assert_eq!(env(&[("NIGHTFOLL_SNAP_PX", "x")]).radius, 4.0);
        assert!(env(&[("NIGHTFOLL_SNAP_CENTRE_INSIDE", "1")]).centre_inside);
    }

    #[test]
    fn result_fields_mirror_the_mac_keys() {
        let b = btn(100, 100, 100, 40);
        let r = apply((97, 120), &[b], &cfg());
        let f: std::collections::BTreeMap<_, _> = r.fields((97, 120), Some("button")).into_iter().collect();
        assert_eq!(f["snap"], "nearest");
        assert_eq!((f["snap_from_x"].as_i64(), f["snap_from_y"].as_i64()), (Some(97), Some(120)));
        assert_eq!(f["snap_role"], "button");
        assert_eq!(f["snap_moved"].as_f64(), Some(53.0));
        // A decision that did not move the point reports only the reason; off reports nothing.
        let stay = apply((101, 101), &[b], &cfg());
        assert_eq!(stay.fields((101, 101), Some("button")).len(), 1);
        assert!(apply((1, 1), &[b], &SnapConfig::OFF).fields((1, 1), None).is_empty());
    }

    #[test]
    fn probes_cover_the_radius() {
        let pts = probe_points((50, 50), 4.0);
        assert_eq!(pts.len(), 9);
        assert!(pts.contains(&(50, 50)) && pts.contains(&(46, 46)) && pts.contains(&(54, 54)) && pts.contains(&(46, 50)));
        assert_eq!(probe_points((0, 0), 0.2).len(), 9);
    }
}

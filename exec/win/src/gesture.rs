//! Pointer and key gestures as plain data (spec 0.3.0): moves, drags, holds and
//! modified clicks are built as a list of [`Step`]s and run against a [`Sink`].
//! The Windows sink posts SendInput events; tests use a recording sink, so all
//! of this is checked on any host without touching a desktop.
//!
//! Every run ends by releasing whatever is still pressed (buttons and keys),
//! whether the steps finished, failed, or were aborted by a timeout.

use crate::keys::{self, Key, VK_LWIN, VK_MENU};
use serde_json::{Map, Value};

/// Longest hold, drag duration or dwell. The schema caps it too.
pub const MAX_MS: u64 = 10_000;
pub const MAX_PATH_POINTS: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    pub fn parse(name: &str) -> Button {
        match name {
            "right" => Button::Right,
            "middle" => Button::Middle,
            _ => Button::Left,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Move(i32, i32),
    ButtonDown(Button),
    ButtonUp(Button),
    KeyDown(Key),
    KeyUp(Key),
    /// Wheel delta units (120 per notch): vertical first, positive scrolls down; then horizontal.
    Wheel { dy: i32, dx: i32 },
    Sleep(u64),
}

/// Where steps go.
pub trait Sink {
    fn apply(&mut self, step: &Step) -> Result<(), String>;
    /// True once the call was abandoned (timeout). The run stops and releases.
    fn aborted(&self) -> bool {
        false
    }
}

/// Validate a time argument: 0 to [`MAX_MS`].
pub fn check_ms(name: &str, v: i64) -> Result<u64, String> {
    if !(0..=MAX_MS as i64).contains(&v) {
        return Err(format!(
            "{name} must be between 0 and {MAX_MS} ms (a held input is always released by the end of the call)"
        ));
    }
    Ok(v as u64)
}

/// Modifier names (spec conventions.modifiers) to keys: cmd and ctrl are Control, win and super the
/// Windows key, alt and option Alt. Duplicates collapse.
pub fn modifier_keys(names: &[String]) -> Result<Vec<Key>, String> {
    let mut out: Vec<Key> = Vec::new();
    for n in names {
        let k = keys::modifier(&n.to_ascii_lowercase())
            .ok_or_else(|| format!("unknown modifier '{n}' (use cmd, shift, option, alt, ctrl, win or super)"))?;
        if !out.contains(&k) {
            out.push(k);
        }
    }
    Ok(out)
}

/// `modifiers` argument (array of names) to keys.
pub fn args_modifiers(a: &Map<String, Value>) -> Result<Vec<Key>, String> {
    let names: Vec<String> = a
        .get("modifiers")
        .and_then(|v| v.as_array())
        .map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    modifier_keys(&names)
}

/// Optional time argument in ms, 0 to [`MAX_MS`].
pub fn args_ms(a: &Map<String, Value>, key: &str, default: u64) -> Result<u64, String> {
    match a.get(key).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))) {
        Some(v) => check_ms(key, v),
        None => Ok(default),
    }
}

/// `path` argument: waypoints as screen pixels.
pub fn args_path(a: &Map<String, Value>) -> Result<Vec<(i32, i32)>, String> {
    let Some(arr) = a.get("path").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };
    if arr.len() > MAX_PATH_POINTS {
        return Err(format!("path has {} points, the limit is {MAX_PATH_POINTS}", arr.len()));
    }
    arr.iter()
        .map(|p| match (p.get("x").and_then(|v| v.as_f64()), p.get("y").and_then(|v| v.as_f64())) {
            (Some(x), Some(y)) => Ok((x.round() as i32, y.round() as i32)),
            _ => Err("every path point needs x and y".to_string()),
        })
        .collect()
}

fn is_menu_trigger(k: &Key) -> bool {
    k.vk == VK_LWIN || k.vk == VK_MENU
}

/// Modifier presses around `inner`. A bare Alt or Windows key release opens a menu, so an unassigned
/// key (0xE8) is tapped before those are released.
fn with_modifiers(mods: &[Key], inner: Vec<Step>) -> Vec<Step> {
    if mods.is_empty() {
        return inner;
    }
    let unassigned = Key { vk: 0xE8, extended: false };
    let mut v = Vec::new();
    for m in mods {
        v.push(Step::KeyDown(*m));
    }
    v.push(Step::Sleep(10));
    v.extend(inner);
    if mods.iter().any(is_menu_trigger) {
        v.push(Step::KeyDown(unassigned));
        v.push(Step::KeyUp(unassigned));
    }
    for m in mods.iter().rev() {
        v.push(Step::KeyUp(*m));
    }
    v
}

/// Click `count` times; with `hold_ms` the press is held before the release (count 1 only).
pub fn click_steps(x: i32, y: i32, button: Button, count: u32, mods: &[Key], hold_ms: u64) -> Vec<Step> {
    let mut inner = Vec::new();
    for _ in 0..count.clamp(1, 3) {
        inner.push(Step::ButtonDown(button));
        inner.push(Step::Sleep(if hold_ms > 0 { hold_ms } else { 8 }));
        inner.push(Step::ButtonUp(button));
        inner.push(Step::Sleep(20));
    }
    let mut v = vec![Step::Move(x, y), Step::Sleep(15)];
    v.extend(with_modifiers(mods, inner));
    v
}

/// Points from `from` to `to` through `path`: `steps` moves in total, every waypoint hit, start excluded.
pub fn route(from: (i32, i32), to: (i32, i32), path: &[(i32, i32)], steps: usize) -> Vec<(i32, i32)> {
    let mut way = vec![from];
    way.extend_from_slice(path);
    way.push(to);
    let segs = way.len() - 1;
    let total = steps.max(segs);
    let len = |a: (i32, i32), b: (i32, i32)| (((b.0 - a.0) as f64).powi(2) + ((b.1 - a.1) as f64).powi(2)).sqrt();
    let lengths: Vec<f64> = (0..segs).map(|i| len(way[i], way[i + 1])).collect();
    let sum: f64 = lengths.iter().sum();
    let mut out = Vec::new();
    for i in 0..segs {
        let n = if sum > 0.0 {
            ((total as f64 * lengths[i] / sum).round() as usize).max(1)
        } else {
            (total / segs).max(1)
        };
        for k in 1..=n {
            let t = k as f64 / n as f64;
            out.push((
                (way[i].0 as f64 + (way[i + 1].0 - way[i].0) as f64 * t).round() as i32,
                (way[i].1 as f64 + (way[i + 1].1 - way[i].1) as f64 * t).round() as i32,
            ));
        }
    }
    out
}

/// Smooth pointer move from `from`, then dwell.
pub fn move_steps(from: (i32, i32), to: (i32, i32), mods: &[Key], hold_ms: u64) -> Vec<Step> {
    let mut inner = Vec::new();
    for p in route(from, to, &[], 6) {
        inner.push(Step::Move(p.0, p.1));
        inner.push(Step::Sleep(8));
    }
    inner.push(Step::Sleep(hold_ms));
    with_modifiers(mods, inner)
}

pub fn drag_steps(
    from: (i32, i32),
    to: (i32, i32),
    path: &[(i32, i32)],
    button: Button,
    mods: &[Key],
    duration_ms: u64,
    hold_ms: u64,
) -> Vec<Step> {
    let steps = (path.len() + 1).max(((duration_ms / 8) as usize).min(400));
    let pts = route(from, to, path, steps);
    let per = if duration_ms > 0 { (duration_ms / pts.len().max(1) as u64).max(1) } else { 0 };
    let mut inner = vec![
        Step::Move(from.0, from.1),
        Step::Sleep(30),
        Step::ButtonDown(button),
        Step::Sleep(if hold_ms > 0 { hold_ms } else { 30 }),
    ];
    for p in pts {
        inner.push(Step::Move(p.0, p.1));
        inner.push(Step::Sleep(per));
    }
    inner.push(Step::Sleep(30));
    inner.push(Step::ButtonUp(button));
    with_modifiers(mods, inner)
}

/// Hold a chord: modifiers down, key down, wait, key up, modifiers up.
pub fn key_hold_steps(chord: &keys::Chord, hold_ms: u64) -> Vec<Step> {
    let mut v = Vec::new();
    for m in &chord.mods {
        v.push(Step::KeyDown(*m));
    }
    v.push(Step::KeyDown(chord.key));
    v.push(Step::Sleep(hold_ms.max(8)));
    v.push(Step::KeyUp(chord.key));
    for m in chord.mods.iter().rev() {
        v.push(Step::KeyUp(*m));
    }
    v
}

/// Scroll at an optional point (the pointer moves there first).
pub fn scroll_steps(at: Option<(i32, i32)>, dx: i32, dy: i32) -> Vec<Step> {
    let mut v = Vec::new();
    if let Some((x, y)) = at {
        v.push(Step::Move(x, y));
        v.push(Step::Sleep(20));
    }
    v.push(Step::Wheel { dy, dx });
    v
}

/// Run steps; always release what is still held afterwards. Returns the first error, if any.
pub fn run(sink: &mut dyn Sink, steps: &[Step]) -> Result<(), String> {
    let mut buttons: Vec<Button> = Vec::new();
    let mut keys: Vec<Key> = Vec::new();
    let mut result = Ok(());
    for s in steps {
        if sink.aborted() {
            result = Err("the call was abandoned (timeout); held input was released".into());
            break;
        }
        match sink.apply(s) {
            Ok(()) => match s {
                Step::ButtonDown(b) => buttons.push(*b),
                Step::ButtonUp(b) => buttons.retain(|x| x != b),
                Step::KeyDown(k) => keys.push(*k),
                Step::KeyUp(k) => keys.retain(|x| x != k),
                _ => {}
            },
            Err(e) => {
                // a press that failed to send may still be down: treat it as held
                match s {
                    Step::ButtonDown(b) => buttons.push(*b),
                    Step::KeyDown(k) => keys.push(*k),
                    _ => {}
                }
                result = Err(e);
                break;
            }
        }
    }
    for b in buttons.iter().rev() {
        let _ = sink.apply(&Step::ButtonUp(*b));
    }
    for k in keys.iter().rev() {
        let _ = sink.apply(&Step::KeyUp(*k));
    }
    result
}

/// Total waiting time of a plan, for the executor time budget.
pub fn total_sleep_ms(steps: &[Step]) -> u64 {
    steps
        .iter()
        .map(|s| if let Step::Sleep(m) = s { *m } else { 0 })
        .sum()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Records applied steps; can fail at a given index or abort after N steps.
    #[derive(Default)]
    pub struct Recorder {
        pub applied: Vec<Step>,
        pub fail_at: Option<usize>,
        pub abort_after: Option<usize>,
    }

    impl Sink for Recorder {
        fn apply(&mut self, step: &Step) -> Result<(), String> {
            if self.fail_at == Some(self.applied.len()) {
                self.fail_at = None; // a transient failure: the release that follows works
                return Err("blocked".into());
            }
            self.applied.push(*step);
            Ok(())
        }
        fn aborted(&self) -> bool {
            self.abort_after.is_some_and(|n| self.applied.len() >= n)
        }
    }

    fn held(applied: &[Step]) -> (usize, usize) {
        let (mut b, mut k) = (0i32, 0i32);
        for s in applied {
            match s {
                Step::ButtonDown(_) => b += 1,
                Step::ButtonUp(_) => b -= 1,
                Step::KeyDown(_) => k += 1,
                Step::KeyUp(_) => k -= 1,
                _ => {}
            }
        }
        (b.max(0) as usize, k.max(0) as usize)
    }

    fn mods(names: &[&str]) -> Vec<Key> {
        modifier_keys(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn modifier_mapping_on_windows() {
        assert_eq!(mods(&["cmd"]), vec![Key { vk: keys::VK_CONTROL, extended: false }]);
        assert_eq!(mods(&["cmd", "ctrl"]).len(), 1);
        assert_eq!(mods(&["alt"]), mods(&["option"]));
        assert_eq!(mods(&["win"]), mods(&["super"]));
        assert_eq!(mods(&["win"])[0].vk, VK_LWIN);
        assert_eq!(mods(&["shift"])[0].vk, keys::VK_SHIFT);
        assert!(modifier_keys(&["hyper".to_string()]).is_err());
    }

    #[test]
    fn argument_helpers() {
        let a: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "modifiers": ["cmd", "shift"], "hold_ms": 900, "path": [{"x": 1.4, "y": 2.6}, {"x": 5, "y": 6}]
        }))
        .unwrap();
        assert_eq!(args_modifiers(&a).unwrap().len(), 2);
        assert_eq!(args_ms(&a, "hold_ms", 0), Ok(900));
        assert_eq!(args_ms(&a, "duration_ms", 400), Ok(400));
        assert_eq!(args_path(&a).unwrap(), vec![(1, 3), (5, 6)]);
        let bad: Map<String, Value> = serde_json::from_value(serde_json::json!({"hold_ms": 20000, "path": [{"x": 1}]})).unwrap();
        assert!(args_ms(&bad, "hold_ms", 0).is_err());
        assert!(args_path(&bad).is_err());
        let many: Map<String, Value> =
            serde_json::from_value(serde_json::json!({"path": vec![serde_json::json!({"x": 1, "y": 1}); 201]})).unwrap();
        assert!(args_path(&many).is_err());
    }

    #[test]
    fn ms_limits() {
        assert_eq!(check_ms("hold_ms", 0), Ok(0));
        assert_eq!(check_ms("hold_ms", 10_000), Ok(10_000));
        assert!(check_ms("hold_ms", 10_001).is_err());
        assert!(check_ms("hold_ms", -1).is_err());
    }

    #[test]
    fn modified_click_wraps_the_press_in_modifier_keys() {
        let c = mods(&["cmd", "shift"]);
        let steps = click_steps(10, 20, Button::Left, 1, &c, 0);
        let mut r = Recorder::default();
        run(&mut r, &steps).unwrap();
        let down = r.applied.iter().position(|s| *s == Step::ButtonDown(Button::Left)).unwrap();
        let up = r.applied.iter().position(|s| *s == Step::ButtonUp(Button::Left)).unwrap();
        let kd: Vec<_> = r.applied.iter().enumerate().filter(|(_, s)| matches!(s, Step::KeyDown(_))).map(|(i, _)| i).collect();
        let ku: Vec<_> = r.applied.iter().enumerate().filter(|(_, s)| matches!(s, Step::KeyUp(_))).map(|(i, _)| i).collect();
        assert!(kd.iter().all(|i| *i < down), "modifiers go down before the button");
        assert!(ku.iter().all(|i| *i > up), "modifiers come up after the button");
        assert_eq!(r.applied[0], Step::Move(10, 20));
        assert_eq!(held(&r.applied), (0, 0));
        let downs: Vec<Key> = r.applied.iter().filter_map(|s| if let Step::KeyDown(k) = s { Some(*k) } else { None }).collect();
        let ups: Vec<Key> = r.applied.iter().filter_map(|s| if let Step::KeyUp(k) = s { Some(*k) } else { None }).collect();
        assert_eq!(downs.iter().rev().cloned().collect::<Vec<_>>(), ups);
    }

    #[test]
    fn win_and_alt_clicks_tap_an_unassigned_key_before_release() {
        for m in [&["win"][..], &["alt"][..]] {
            let steps = click_steps(1, 1, Button::Left, 1, &mods(m), 0);
            assert!(steps.contains(&Step::KeyDown(Key { vk: 0xE8, extended: false })), "{m:?}");
        }
        let steps = click_steps(1, 1, Button::Left, 1, &mods(&["ctrl"]), 0);
        assert!(!steps.contains(&Step::KeyDown(Key { vk: 0xE8, extended: false })));
    }

    #[test]
    fn plain_click_has_no_key_steps_and_long_press_sleeps_between_edges() {
        let steps = click_steps(5, 5, Button::Right, 2, &[], 0);
        assert!(!steps.iter().any(|s| matches!(s, Step::KeyDown(_))));
        assert_eq!(steps.iter().filter(|s| **s == Step::ButtonDown(Button::Right)).count(), 2);
        let steps = click_steps(5, 5, Button::Left, 1, &[], 750);
        let i = steps.iter().position(|s| *s == Step::ButtonDown(Button::Left)).unwrap();
        assert_eq!(steps[i + 1], Step::Sleep(750));
        assert_eq!(steps[i + 2], Step::ButtonUp(Button::Left));
    }

    #[test]
    fn drag_presses_at_start_and_releases_at_the_end() {
        let steps = drag_steps((100, 100), (300, 100), &[], Button::Left, &[], 400, 0);
        let mut r = Recorder::default();
        run(&mut r, &steps).unwrap();
        assert_eq!(r.applied[0], Step::Move(100, 100));
        let down = r.applied.iter().position(|s| matches!(s, Step::ButtonDown(_))).unwrap();
        let up = r.applied.iter().position(|s| matches!(s, Step::ButtonUp(_))).unwrap();
        let moves: Vec<_> = r.applied[down..up]
            .iter()
            .filter_map(|s| if let Step::Move(x, y) = s { Some((*x, *y)) } else { None })
            .collect();
        assert!(moves.len() > 10);
        assert_eq!(*moves.last().unwrap(), (300, 100));
        assert_eq!(up, r.applied.len() - 1);
        assert_eq!(held(&r.applied), (0, 0));
    }

    #[test]
    fn drag_visits_waypoints_uses_the_button_and_holds_first() {
        let path = [(150, 200), (220, 120)];
        let steps = drag_steps((100, 100), (300, 100), &path, Button::Middle, &[], 200, 500);
        for p in path {
            assert!(steps.contains(&Step::Move(p.0, p.1)), "{p:?}");
        }
        let i = steps.iter().position(|s| *s == Step::ButtonDown(Button::Middle)).unwrap();
        assert_eq!(steps[i + 1], Step::Sleep(500));
        assert!(!steps.contains(&Step::ButtonDown(Button::Left)));
    }

    #[test]
    fn zero_duration_drag_still_moves() {
        let steps = drag_steps((10, 10), (20, 20), &[], Button::Left, &[], 0, 0);
        assert!(steps.contains(&Step::Move(20, 20)));
    }

    #[test]
    fn a_failure_mid_drag_releases_the_button() {
        let steps = drag_steps((0, 0), (100, 0), &[], Button::Left, &[], 100, 0);
        let down = steps.iter().position(|s| matches!(s, Step::ButtonDown(_))).unwrap();
        let mut r = Recorder { fail_at: Some(down + 5), ..Default::default() };
        assert!(run(&mut r, &steps).is_err());
        assert_eq!(*r.applied.last().unwrap(), Step::ButtonUp(Button::Left));
        assert_eq!(held(&r.applied), (0, 0));
    }

    #[test]
    fn a_failed_press_is_still_released() {
        let mut r = Recorder { fail_at: Some(2), ..Default::default() };
        let steps = vec![Step::Move(1, 1), Step::Sleep(1), Step::ButtonDown(Button::Left), Step::ButtonUp(Button::Left)];
        assert!(run(&mut r, &steps).is_err());
        assert_eq!(r.applied.last(), Some(&Step::ButtonUp(Button::Left)));
    }

    #[test]
    fn an_abort_releases_modifiers_and_buttons() {
        let c = mods(&["ctrl", "shift"]);
        let steps = drag_steps((0, 0), (100, 0), &[], Button::Left, &c, 300, 0);
        let mut r = Recorder { abort_after: Some(8), ..Default::default() };
        let res = run(&mut r, &steps);
        assert!(res.is_err());
        assert_eq!(held(&r.applied), (0, 0));
        assert_eq!(r.applied.last(), Some(&Step::KeyUp(c[0])), "modifiers are released last, in reverse order");
    }

    #[test]
    fn key_hold_releases_in_reverse_after_the_hold() {
        let chord = keys::parse_chord("cmd+shift+space").unwrap();
        let steps = key_hold_steps(&chord, 2000);
        let mut r = Recorder::default();
        run(&mut r, &steps).unwrap();
        assert_eq!(total_sleep_ms(&steps), 2000);
        assert_eq!(held(&r.applied), (0, 0));
        assert_eq!(r.applied[2], Step::KeyDown(chord.key));
        assert_eq!(r.applied.iter().filter(|s| matches!(s, Step::KeyDown(_))).count(), 3);
    }

    #[test]
    fn scroll_at_a_point_moves_first() {
        assert_eq!(
            scroll_steps(Some((40, 50)), 0, 120),
            vec![Step::Move(40, 50), Step::Sleep(20), Step::Wheel { dy: 120, dx: 0 }]
        );
        assert_eq!(scroll_steps(None, 0, -120), vec![Step::Wheel { dy: -120, dx: 0 }]);
    }

    #[test]
    fn route_hits_waypoints_and_ends_on_target() {
        let pts = route((0, 0), (100, 0), &[(50, 50)], 20);
        assert_eq!(*pts.last().unwrap(), (100, 0));
        assert!(pts.contains(&(50, 50)));
        assert!(pts.len() >= 20);
        assert_eq!(route((5, 5), (5, 5), &[], 4).last(), Some(&(5, 5)));
    }

    #[test]
    fn long_plans_fit_the_time_budget() {
        let steps = drag_steps((0, 0), (500, 500), &[], Button::Left, &[], 10_000, 10_000);
        let total = total_sleep_ms(&steps);
        assert!(total <= 20_200, "{total}");
    }
}

//! Pure builders: tool arguments to `adb shell input ...` command lines. No device access here,
//! so every mapping is unit tested.
//!
//! Cost to know about: each `input` call starts a Java process on the phone (roughly 100 to 300 ms),
//! so a multi-call script is slow and its timing is approximate. A straight swipe, a tap and a long
//! press are one call each and exact; a path drag or a double tap is best effort over ADB (the
//! Phase 1 app dispatches those as one gesture through the AccessibilityService).

use crate::device::Display;
use crate::result::ToolError;

/// Fraction of a screen side kept clear at the edges so a swipe does not start in the system
/// back-gesture strip or end off screen.
const EDGE: f64 = 0.06;

pub fn tap(x: i64, y: i64, count: i64) -> String {
    let one = format!("input tap {x} {y}");
    (0..count.clamp(1, 3))
        .map(|_| one.clone())
        .collect::<Vec<_>>()
        .join("; sleep 0.05; ")
}

/// A long press is a swipe that does not move.
pub fn long_press(x: i64, y: i64, hold_ms: i64) -> String {
    format!("input swipe {x} {y} {x} {y} {}", hold_ms.max(1))
}

pub fn swipe(x1: i64, y1: i64, x2: i64, y2: i64, duration_ms: i64) -> String {
    format!("input swipe {x1} {y1} {x2} {y2} {}", duration_ms.max(1))
}

/// A drag with waypoints and/or a press-and-hold, as a script of `input motionevent` calls
/// (Android 12 and later). Returns the script and the last point sent, so a timeout can cancel it.
pub fn path_drag(points: &[(i64, i64)], hold_ms: i64, duration_ms: i64) -> (String, (i64, i64)) {
    let mut s = Vec::new();
    let first = points[0];
    let last = *points.last().unwrap_or(&first);
    s.push(format!("input motionevent DOWN {} {}", first.0, first.1));
    if hold_ms > 0 {
        s.push(format!("sleep {}", secs(hold_ms)));
    }
    let moves = points.len().saturating_sub(1).max(1) as i64;
    let gap = duration_ms / moves;
    for p in &points[1..] {
        if gap > 0 {
            s.push(format!("sleep {}", secs(gap)));
        }
        s.push(format!("input motionevent MOVE {} {}", p.0, p.1));
    }
    s.push(format!("input motionevent UP {} {}", last.0, last.1));
    (s.join("; "), last)
}

fn secs(ms: i64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

pub fn cancel_touch(at: (i64, i64)) -> String {
    format!("input motionevent CANCEL {} {}", at.0, at.1)
}

fn clamp_point(d: &Display, x: f64, y: f64) -> (i64, i64) {
    let mx = d.w as f64 * EDGE;
    let my = d.h as f64 * EDGE;
    (
        x.clamp(mx, d.w as f64 - mx).round() as i64,
        y.clamp(my, d.h as f64 - my).round() as i64,
    )
}

/// `ui_scroll` amount to pixels: under 50 is lines (48 dp each, about one list row), 50 or more
/// is pixels. The result is limited to 90 percent of the screen side.
pub fn scroll_pixels(d: &Display, n: i64, side: i64) -> f64 {
    let px = if n.abs() < 50 {
        n as f64 * d.dp(48.0)
    } else {
        n as f64
    };
    px.clamp(-0.9 * side as f64, 0.9 * side as f64)
}

/// `ui_scroll`: dy above 0 scrolls down, so the finger moves up; dx above 0 scrolls right, so the
/// finger moves left. Starts at `at` when given, else centred on the screen.
pub fn scroll_vector(
    d: &Display,
    dx: i64,
    dy: i64,
    at: Option<(f64, f64)>,
) -> Result<(i64, i64, i64, i64), ToolError> {
    if dx == 0 && dy == 0 {
        return Err(ToolError::failed("ui_scroll needs dx or dy other than 0"));
    }
    let vx = -scroll_pixels(d, dx, d.w);
    let vy = -scroll_pixels(d, dy, d.h);
    let (sx, sy) = match at {
        Some((x, y)) => (x, y),
        None => (d.w as f64 / 2.0 - vx / 2.0, d.h as f64 / 2.0 - vy / 2.0),
    };
    let (x1, y1) = clamp_point(d, sx, sy);
    let (x2, y2) = clamp_point(d, sx + vx, sy + vy);
    if (x1, y1) == (x2, y2) {
        return Err(ToolError::failed(
            "the scroll would not move: the start point is at the screen edge",
        ));
    }
    Ok((x1, y1, x2, y2))
}

/// `ui_swipe`: the finger moves in `direction` by `distance` of the screen side, centred on the
/// screen or starting at `at`.
pub fn swipe_vector(
    d: &Display,
    direction: &str,
    distance: f64,
    at: Option<(f64, f64)>,
) -> Result<(i64, i64, i64, i64), ToolError> {
    let (ux, uy) = match direction {
        "up" => (0.0, -1.0),
        "down" => (0.0, 1.0),
        "left" => (-1.0, 0.0),
        "right" => (1.0, 0.0),
        other => {
            return Err(ToolError::failed(format!(
                "direction must be up, down, left or right, not '{other}'"
            )))
        }
    };
    let side = if ux != 0.0 { d.w } else { d.h } as f64;
    let len = (distance.clamp(0.05, 1.0) * side).min(side * (1.0 - 2.0 * EDGE));
    let (sx, sy) = match at {
        Some((x, y)) => (x, y),
        None => (
            d.w as f64 / 2.0 - ux * len / 2.0,
            d.h as f64 / 2.0 - uy * len / 2.0,
        ),
    };
    let (x1, y1) = clamp_point(d, sx, sy);
    let (x2, y2) = clamp_point(d, sx + ux * len, sy + uy * len);
    Ok((x1, y1, x2, y2))
}

/// `ui_type`: device commands for a text. Spaces become `%s`, a newline becomes the Enter key.
/// `input text` types ASCII only, so other text is refused with a pointer to the Phase 1 app.
pub fn type_commands(text: &str) -> Result<Vec<String>, ToolError> {
    if text.is_empty() {
        return Err(ToolError::failed("text must not be empty"));
    }
    if let Some(c) = text
        .chars()
        .find(|c| !(c.is_ascii() && (!c.is_ascii_control() || *c == '\n')))
    {
        return Err(ToolError::unsupported(format!(
            "adb input text cannot type '{}' (ASCII only); the NightFoll phone app types any text",
            c.escape_default()
        )));
    }
    if text.contains("%s") {
        return Err(ToolError::unsupported("adb input text turns the characters %s into a space, so this text cannot be typed exactly"));
    }
    let mut cmds = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            cmds.push("input keyevent 66".to_string());
        }
        if !line.is_empty() {
            cmds.push(format!(
                "input text {}",
                crate::adb::sh_quote(&line.replace(' ', "%s"))
            ));
        }
    }
    Ok(cmds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> Display {
        Display {
            w: 1080,
            h: 2400,
            dpi: 420,
            rotation: 0,
        }
    }

    #[test]
    fn taps_and_long_presses() {
        assert_eq!(tap(10, 20, 1), "input tap 10 20");
        assert_eq!(
            tap(10, 20, 2),
            "input tap 10 20; sleep 0.05; input tap 10 20"
        );
        assert_eq!(tap(1, 2, 9).matches("input tap").count(), 3);
        assert_eq!(long_press(5, 6, 800), "input swipe 5 6 5 6 800");
        assert_eq!(swipe(1, 2, 3, 4, 0), "input swipe 1 2 3 4 1");
    }

    #[test]
    fn path_drag_script_orders_down_move_up_and_remembers_the_last_point() {
        let (s, last) = path_drag(&[(1, 1), (5, 5), (9, 9)], 300, 400);
        assert_eq!(
            s,
            "input motionevent DOWN 1 1; sleep 0.300; sleep 0.200; input motionevent MOVE 5 5; sleep 0.200; input motionevent MOVE 9 9; input motionevent UP 9 9"
        );
        assert_eq!(last, (9, 9));
        assert_eq!(cancel_touch(last), "input motionevent CANCEL 9 9");
    }

    #[test]
    fn scroll_down_moves_the_finger_up() {
        let (x1, y1, x2, y2) = scroll_vector(&d(), 0, 3, None).unwrap();
        assert_eq!(x1, x2);
        assert!(y1 > y2, "finger moves up to scroll down: {y1} -> {y2}");
        // 3 lines of 48 dp at 420 dpi = 3 * 126 = 378 px
        assert_eq!(y1 - y2, 378);
        let (x1, _, x2, _) = scroll_vector(&d(), 5, 0, None).unwrap();
        assert!(x1 > x2, "scroll right moves the finger left");
    }

    #[test]
    fn scroll_pixels_are_raw_and_clamped_and_zero_is_an_error() {
        let (_, y1, _, y2) = scroll_vector(&d(), 0, -500, None).unwrap();
        assert_eq!(y2 - y1, 500);
        let (_, y1, _, y2) = scroll_vector(&d(), 0, 99999, None).unwrap();
        assert!(y1 - y2 <= (2400.0 * 0.88) as i64);
        assert!(scroll_vector(&d(), 0, 0, None).is_err());
    }

    #[test]
    fn scroll_at_a_point_keeps_the_end_on_screen() {
        let (x1, y1, x2, y2) = scroll_vector(&d(), 0, 400, Some((540.0, 300.0))).unwrap();
        assert_eq!((x1, y1), (540, 300));
        assert_eq!(x2, 540);
        assert!(y2 >= (2400.0 * EDGE) as i64 - 1);
    }

    #[test]
    fn swipe_up_is_the_next_video_gesture() {
        let (x1, y1, x2, y2) = swipe_vector(&d(), "up", 0.5, None).unwrap();
        assert_eq!((x1, x2), (540, 540));
        assert_eq!(y1, 1800);
        assert_eq!(y2, 600);
        let (x1, _, x2, _) = swipe_vector(&d(), "left", 0.6, None).unwrap();
        assert!(x1 > x2);
        assert!(swipe_vector(&d(), "sideways", 0.5, None).is_err());
        // a full-screen request is kept off the edges
        let (_, y1, _, y2) = swipe_vector(&d(), "down", 1.0, None).unwrap();
        assert!(y1 >= 144 && y2 <= 2256, "{y1} {y2}");
    }

    #[test]
    fn typing_escapes_spaces_quotes_and_newlines() {
        assert_eq!(
            type_commands("hi there").unwrap(),
            ["input text 'hi%sthere'"]
        );
        assert_eq!(type_commands("it's").unwrap(), ["input text 'it'\\''s'"]);
        assert_eq!(
            type_commands("a\nb").unwrap(),
            ["input text 'a'", "input keyevent 66", "input text 'b'"]
        );
        assert_eq!(
            type_commands("namaste \u{0928}").unwrap_err().code,
            "unsupported"
        );
        assert_eq!(type_commands("100%sure").unwrap_err().code, "unsupported");
        assert!(type_commands("").is_err());
    }
}

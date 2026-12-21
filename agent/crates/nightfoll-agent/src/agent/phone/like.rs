//! Reading a like button from pixels.
//!
//! A playing Short or Reel keeps its buttons out of the accessibility tree, so the like is a
//! tap on a point the grounder found in a screenshot. Nothing in the tree says whether the tap
//! worked, so the skill looks at the pixels around the button before and after: a filled heart
//! turns red, a filled thumb adds white. The video behind the icon keeps moving, which is why
//! the test is a change of the icon's own colours over a small square and a threshold, never a
//! pixel-for-pixel comparison. When the evidence is weak the skill says so and does nothing.

use image::GenericImageView;

/// Colour statistics of the square around a button, as shares of its area (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ink {
    /// Strongly red pixels: a filled heart.
    pub red: f64,
    /// Near-white pixels: an outline icon, or a filled thumb.
    pub white: f64,
}

/// A decoded screenshot.
pub(crate) struct Frame {
    img: image::DynamicImage,
}

impl Frame {
    /// Decode a PNG or JPEG.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        image::load_from_memory(bytes)
            .map(|img| Self { img })
            .map_err(|e| format!("cannot read the screenshot: {e}"))
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.img.dimensions()
    }

    /// Colour statistics of the square of side `side` centred on `(cx, cy)` (clamped to the
    /// image).
    pub fn ink(&self, cx: f64, cy: f64, side: u32) -> Ink {
        let (w, h) = self.size();
        let half = f64::from(side) / 2.0;
        let x0 = (cx - half).max(0.0) as u32;
        let y0 = (cy - half).max(0.0) as u32;
        let x1 = ((cx + half) as u32).min(w);
        let y1 = ((cy + half) as u32).min(h);
        let (mut red, mut white, mut n) = (0u64, 0u64, 0u64);
        for y in y0..y1 {
            for x in x0..x1 {
                let [r, g, b, _] = self.img.get_pixel(x, y).0;
                n += 1;
                if r > 170 && u16::from(r) > u16::from(g) + 80 && g < 100 && b < 120 {
                    red += 1;
                } else if r.min(g).min(b) > 215 {
                    white += 1;
                }
            }
        }
        if n == 0 {
            return Ink {
                red: 0.0,
                white: 0.0,
            };
        }
        Ink {
            red: red as f64 / n as f64,
            white: white as f64 / n as f64,
        }
    }
}

/// Side of the square read around a button, in screenshot pixels.
pub(crate) fn probe_side(frame_w: u32) -> u32 {
    ((f64::from(frame_w) * 0.1).round() as u32).max(24)
}

/// Whether a point could be a like button at all. Like buttons sit in the right-hand column of
/// a Short or Reel, or in the row under a post; never in the status bar, the navigation bar or
/// the top fifth of the screen.
pub(crate) fn plausible_spot(x: f64, y: f64, w: u32, h: u32) -> bool {
    let (fx, fy) = (x / f64::from(w), y / f64::from(h));
    (0.0..=1.0).contains(&fx) && (0.12..=0.93).contains(&fy)
}

/// What the icon looked like before the tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Before {
    /// A red heart: already liked.
    Liked,
    /// Nothing on the icon square looks like an icon.
    NoIcon,
    /// A white heart filling the square (YouTube Shorts fills the liked heart with white, not
    /// red): probably liked, but a bright picture behind an outline looks the same, so a like is
    /// not tapped over it and an unlike is tapped only because the second look must confirm it.
    LikelyLiked,
    /// An icon whose state the pixels do not settle.
    Unknown,
}

/// White share of the square above which an icon with no red in it reads as a filled white
/// heart. Real Short, 1080 px wide, square 108 px: the outline heart read 0.07, the filled one
/// 0.30.
const FILLED_WHITE: f64 = 0.20;

/// Classify the square before the tap.
pub(crate) fn before(ink: Ink) -> Before {
    if ink.red >= 0.10 {
        Before::Liked
    } else if ink.white < 0.005 && ink.red < 0.005 {
        Before::NoIcon
    } else if ink.white >= FILLED_WHITE && ink.red < 0.02 {
        Before::LikelyLiked
    } else {
        Before::Unknown
    }
}

/// What the second screenshot shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// The icon changed the way a like (or an unlike) changes it.
    Confirmed,
    /// The icon did not change enough.
    Unchanged,
    /// The icon changed the wrong way.
    Opposite,
    /// The picture away from the icon changed as much as the icon did (a cut, a new video, a
    /// scroll), so the icon's change says nothing.
    Unreadable,
}

/// A like reported as separate facts, as the executor reports an action (spec 0.5.0): the tap
/// was grounded and dispatched, and it counts as verified only with evidence from a second look.
/// "Native acceptance is not application-level verification": a tap that the phone accepted but
/// the screen does not show is `uncertain`, never `verified`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LikeFacts {
    /// A button was found (tree element or an icon the grounder pointed at) and checked.
    pub grounded: bool,
    /// The tap was sent.
    pub dispatched: bool,
    /// `Some(true)`: the second look shows the change; `Some(false)`: it shows the opposite;
    /// `None`: no evidence either way.
    pub verified: Option<bool>,
    /// Where the evidence came from: `tree`, `icon` or `none`.
    pub evidence: &'static str,
}

impl LikeFacts {
    /// The facts after a tap that read the page again: `now_on` is the like state the tree shows
    /// (`None`: the page could not be read or has no like button).
    pub(crate) fn from_tree(now_on: Option<bool>, want_on: bool) -> Self {
        LikeFacts {
            grounded: true,
            dispatched: true,
            verified: now_on.map(|on| on == want_on),
            evidence: if now_on.is_some() { "tree" } else { "none" },
        }
    }

    /// The facts after a tap that compared two screenshots of the icon.
    pub(crate) fn from_icon(after: After) -> Self {
        let (verified, evidence) = match after {
            After::Confirmed => (Some(true), "icon"),
            After::Opposite => (Some(false), "icon"),
            // the icon did not change, or the picture changed too much to tell: no evidence
            After::Unchanged | After::Unreadable => (None, "none"),
        };
        LikeFacts {
            grounded: true,
            dispatched: true,
            verified,
            evidence,
        }
    }

    /// One word: `verified`, `contradicted`, `uncertain` or `not_dispatched`.
    pub(crate) fn status(&self) -> &'static str {
        match (self.dispatched, self.verified) {
            (false, _) => "not_dispatched",
            (true, Some(true)) => "verified",
            (true, Some(false)) => "contradicted",
            (true, None) => "uncertain",
        }
    }
}

/// A red heart needs at least this share of the square to count as filled after a like. The
/// same bar as [`before`] uses for "already liked", so one number defines "red".
const FILLED_RED: f64 = 0.10;

/// A white fill needs this multiple of the minimum change (a thumb filling adds a lot of white,
/// a highlight in the video adds a little).
const WHITE_FACTOR: f64 = 2.0;

/// Side of the control square, relative to the icon square.
pub(crate) const CONTROL_X: f64 = 0.2;

/// Compare the square before and after a tap. `want_on`: the tap was to like. `control` is the
/// same measurement on a square of plain video away from the buttons (before, after): when it
/// moved by half the minimum change, the whole picture changed and the icon proves nothing.
///
/// The thresholds come from synthetic frames only (no real Short has been measured), so the
/// rules lean towards "I cannot say": a red heart must reach the share that counts as red, a
/// white fill must be twice the minimum change on an icon with no red in it, and a changing
/// background voids the reading. A false "cannot say" costs a sentence; a false "liked" would
/// be a lie, and nothing here ever taps twice.
pub(crate) fn after(
    a: Ink,
    b: Ink,
    control: Option<(Ink, Ink)>,
    want_on: bool,
    min_change: f64,
) -> After {
    let dr = b.red - a.red;
    let dw = b.white - a.white;
    let no_red = a.red < 0.02 && b.red < 0.02;
    let red_on = dr >= min_change && b.red >= FILLED_RED;
    let red_off = dr <= -min_change && a.red >= FILLED_RED;
    let white_on = dw >= min_change * WHITE_FACTOR && no_red;
    let white_off = dw <= -min_change * WHITE_FACTOR && no_red;
    let (on, off) = (red_on || white_on, red_off || white_off);
    // The reading is judged on the icon square. The control square (plain video away from the
    // buttons) only voids it when the background moved in the very channel the icon's change
    // rests on, and by at least half as much: a cut to a red scene fills the control with red
    // too, but a video that keeps moving (as every real Short does) leaves a red heart a heart.
    // Real phone, 2026-12-21: a like that did register was voided because the background moved.
    if let Some((ca, cb)) = control {
        let (moved, icon) = if red_on || red_off {
            ((cb.red - ca.red).abs(), dr.abs())
        } else if white_on || white_off {
            ((cb.white - ca.white).abs(), dw.abs())
        } else {
            (0.0, 0.0)
        };
        if icon > 0.0 && moved >= icon * 0.5 {
            return After::Unreadable;
        }
    }
    match (want_on, on, off) {
        (true, true, _) | (false, _, true) => After::Confirmed,
        (true, false, true) | (false, true, false) => After::Opposite,
        _ => After::Unchanged,
    }
}

#[cfg(test)]
mod tests {
    use super::LikeFacts;

    #[test]
    fn a_like_is_verified_only_with_evidence_from_a_second_look() {
        // the tree shows the wanted state: verified, with the tree as the evidence
        let f = LikeFacts::from_tree(Some(true), true);
        assert_eq!((f.status(), f.evidence), ("verified", "tree"));
        // the tree shows the opposite: contradicted, never "verified"
        assert_eq!(
            LikeFacts::from_tree(Some(false), true).status(),
            "contradicted"
        );
        assert_eq!(
            LikeFacts::from_tree(Some(true), false).status(),
            "contradicted"
        );
        // the page could not be read: the tap was sent and nothing proves it
        let f = LikeFacts::from_tree(None, true);
        assert_eq!((f.status(), f.evidence), ("uncertain", "none"));
        assert!(f.dispatched && f.grounded);
        // the icon: only a clear change counts
        assert_eq!(LikeFacts::from_icon(After::Confirmed).status(), "verified");
        assert_eq!(
            LikeFacts::from_icon(After::Opposite).status(),
            "contradicted"
        );
        assert_eq!(LikeFacts::from_icon(After::Unchanged).status(), "uncertain");
        assert_eq!(
            LikeFacts::from_icon(After::Unreadable).status(),
            "uncertain"
        );
        let none = LikeFacts {
            grounded: true,
            dispatched: false,
            verified: None,
            evidence: "none",
        };
        assert_eq!(none.status(), "not_dispatched");
    }

    use super::*;

    /// A 400x800 dark frame with a `side` square of `colour` at (cx, cy).
    fn frame_with(cx: u32, cy: u32, side: u32, colour: [u8; 3], noise: bool) -> Frame {
        let mut img = image::RgbImage::from_pixel(400, 800, image::Rgb([30, 30, 40]));
        if noise {
            for y in 0..800 {
                for x in 0..400 {
                    if (x / 20 + y / 20) % 2 == 0 {
                        img.put_pixel(x, y, image::Rgb([60, 90, 50]));
                    }
                }
            }
        }
        for y in cy - side / 2..cy + side / 2 {
            for x in cx - side / 2..cx + side / 2 {
                img.put_pixel(x, y, image::Rgb(colour));
            }
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        Frame::decode(&png).unwrap()
    }

    #[test]
    fn ink_counts_red_and_white() {
        let red = frame_with(300, 400, 30, [230, 30, 50], false);
        let i = red.ink(300.0, 400.0, 40);
        assert!(i.red > 0.4 && i.white == 0.0, "{i:?}");
        let white = frame_with(300, 400, 30, [250, 250, 250], false);
        let i = white.ink(300.0, 400.0, 40);
        assert!(i.white > 0.4 && i.red == 0.0, "{i:?}");
        let none = frame_with(300, 400, 30, [30, 30, 40], false);
        assert_eq!(before(none.ink(300.0, 400.0, 40)), Before::NoIcon);
    }

    #[test]
    fn a_red_heart_is_already_liked() {
        let f = frame_with(300, 400, 30, [230, 30, 50], false);
        assert_eq!(before(f.ink(300.0, 400.0, 40)), Before::Liked);
        let w = frame_with(300, 400, 14, [250, 250, 250], false);
        assert_eq!(before(w.ink(300.0, 400.0, 40)), Before::Unknown);
        // the filled white heart of a real Short (0.30 of the square) is "likely liked"
        assert_eq!(before(ink(0.0, 0.30)), Before::LikelyLiked);
        assert_eq!(before(ink(0.0, 0.07)), Before::Unknown);
    }

    const MIN: f64 = 0.08;

    fn ink(red: f64, white: f64) -> Ink {
        Ink { red, white }
    }

    #[test]
    fn a_heart_turning_red_confirms_a_like_and_no_change_does_not() {
        let (off, on) = (ink(0.0, 0.10), ink(0.30, 0.02));
        assert_eq!(after(off, on, None, true, MIN), After::Confirmed);
        assert_eq!(after(off, off, None, true, MIN), After::Unchanged);
        assert_eq!(after(on, off, None, true, MIN), After::Opposite);
        assert_eq!(after(on, off, None, false, MIN), After::Confirmed);
        assert_eq!(after(off, on, None, false, MIN), After::Opposite);
    }

    #[test]
    fn a_thumb_filling_with_white_confirms_a_like() {
        let (outline, filled) = (ink(0.0, 0.08), ink(0.0, 0.30));
        assert_eq!(after(outline, filled, None, true, MIN), After::Confirmed);
        // video noise inside the square stays under the threshold
        assert_eq!(
            after(outline, ink(0.0, 0.10), None, true, MIN),
            After::Unchanged
        );
        // a white highlight of the video that is bigger than the old bar is still not enough
        assert_eq!(
            after(outline, ink(0.0, 0.17), None, true, MIN),
            After::Unchanged
        );
    }

    #[test]
    fn a_reddish_video_is_not_a_filled_heart_and_a_red_thumb_background_is_not_a_like() {
        // red rose by 0.09 but stayed under the filled share: not a heart
        assert_eq!(
            after(ink(0.0, 0.1), ink(0.09, 0.1), None, true, MIN),
            After::Unchanged
        );
        // a white gain next to red pixels is not a thumb
        assert_eq!(
            after(ink(0.05, 0.05), ink(0.05, 0.40), None, true, MIN),
            After::Unchanged
        );
    }

    #[test]
    fn a_background_that_changes_as_much_in_the_same_channel_voids_the_reading() {
        let (off, on) = (ink(0.0, 0.10), ink(0.30, 0.02));
        let still = Some((ink(0.0, 0.20), ink(0.0, 0.21)));
        // a cut to a red scene fills the control with red too
        let red_cut = Some((ink(0.0, 0.20), ink(0.25, 0.20)));
        assert_eq!(after(off, on, still, true, MIN), After::Confirmed);
        assert_eq!(after(off, on, red_cut, true, MIN), After::Unreadable);
        assert_eq!(after(on, off, red_cut, false, MIN), After::Unreadable);
        // a white fill is voided by a control that went white as well
        let (outline, filled) = (ink(0.0, 0.08), ink(0.0, 0.40));
        let white_cut = Some((ink(0.0, 0.20), ink(0.0, 0.60)));
        assert_eq!(
            after(outline, filled, white_cut, true, MIN),
            After::Unreadable
        );
    }

    #[test]
    fn a_moving_video_does_not_void_a_heart_that_turned_red() {
        // real Short: the whole picture moves (control square white 0.2 to 0.9) while the heart
        // goes from an outline to a red fill
        let (off, on) = (ink(0.0, 0.14), ink(0.80, 0.14));
        let moving = Some((ink(0.0, 0.20), ink(0.01, 0.90)));
        assert_eq!(after(off, on, moving, true, MIN), After::Confirmed);
        assert_eq!(after(on, off, moving, false, MIN), After::Confirmed);
    }

    #[test]
    fn spots_in_the_bars_are_rejected() {
        assert!(plausible_spot(980.0, 1500.0, 1080, 2408));
        assert!(!plausible_spot(980.0, 40.0, 1080, 2408));
        assert!(!plausible_spot(540.0, 2400.0, 1080, 2408));
        assert!(!plausible_spot(-4.0, 1200.0, 1080, 2408));
    }

    #[test]
    fn a_moving_video_behind_the_icon_is_not_a_like() {
        let a = frame_with(300, 400, 14, [250, 250, 250], false);
        let b = frame_with(300, 400, 14, [250, 250, 250], true);
        let (ia, ib) = (a.ink(300.0, 400.0, 40), b.ink(300.0, 400.0, 40));
        assert_eq!(after(ia, ib, None, true, MIN), After::Unchanged);
    }
}

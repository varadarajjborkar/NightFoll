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
    /// An icon whose state the pixels do not settle.
    Unknown,
}

/// Classify the square before the tap.
pub(crate) fn before(ink: Ink) -> Before {
    if ink.red >= 0.10 {
        Before::Liked
    } else if ink.white < 0.005 && ink.red < 0.005 {
        Before::NoIcon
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
    if let Some((ca, cb)) = control {
        let moved = (cb.red - ca.red).abs().max((cb.white - ca.white).abs());
        if moved >= min_change * 0.5 {
            return After::Unreadable;
        }
    }
    let dr = b.red - a.red;
    let dw = b.white - a.white;
    let no_red = a.red < 0.02 && b.red < 0.02;
    let on =
        (dr >= min_change && b.red >= FILLED_RED) || (dw >= min_change * WHITE_FACTOR && no_red);
    let off =
        (dr <= -min_change && a.red >= FILLED_RED) || (dw <= -min_change * WHITE_FACTOR && no_red);
    match (want_on, on, off) {
        (true, true, _) | (false, _, true) => After::Confirmed,
        (true, false, true) | (false, true, false) => After::Opposite,
        _ => After::Unchanged,
    }
}

#[cfg(test)]
mod tests {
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
    fn a_background_that_changes_as_much_voids_the_reading() {
        let (off, on) = (ink(0.0, 0.10), ink(0.30, 0.02));
        let still = Some((ink(0.0, 0.20), ink(0.0, 0.21)));
        let cut = Some((ink(0.0, 0.20), ink(0.0, 0.60)));
        assert_eq!(after(off, on, still, true, MIN), After::Confirmed);
        assert_eq!(after(off, on, cut, true, MIN), After::Unreadable);
        assert_eq!(after(on, off, cut, false, MIN), After::Unreadable);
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

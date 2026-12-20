//! Accepting a board position found by something else (an accessibility frame, two corner
//! points from the grounder, a hint in the config): the guess is snapped onto the real
//! checkerboard and refused unless the picture there really is an 8x8 grid of alternating
//! squares of the size expected. A wrong guess must end in a question, never in a drag.

use crate::grid::Rect;
use crate::pixels::Pixels;
use crate::vision::{checker_contrast, refine_rect};

/// The smallest board side, in pixels of the picture, that can be played by dragging.
pub const MIN_SIDE: f64 = 96.0;

/// Samples in [`checker_contrast`]: 7 inner lines times 8 cells times 2 directions.
const SAMPLES: f64 = 112.0;

/// The mean brightness step across the grid lines of a checkerboard at `r`.
pub fn grid_score(px: &Pixels, r: Rect) -> f64 {
    checker_contrast(px, r) / SAMPLES
}

/// A rough rectangle from two opposite corner points (the grounder's "top-left corner of the
/// board" and "bottom-right corner of the board"), in any order.
pub fn rect_from_corners(a: (f64, f64), b: (f64, f64)) -> Rect {
    Rect::from_corners(a, b)
}

/// Snap `guess` onto the checkerboard in `px` and check it. `square` is the expected side of one
/// square in the same units as the picture, when known. `Err` says what is wrong, in words for a
/// question to the user.
pub fn accept(px: &Pixels, guess: Rect, square: Option<f64>) -> Result<Rect, String> {
    let (w, h) = (f64::from(px.w), f64::from(px.h));
    if !(guess.x.is_finite() && guess.y.is_finite() && guess.w.is_finite() && guess.h.is_finite())
        || guess.w <= 0.0
        || guess.h <= 0.0
    {
        return Err("the board has no size".into());
    }
    let ratio = guess.w / guess.h;
    if !(0.8..=1.25).contains(&ratio) {
        return Err(format!(
            "the board is {:.0} by {:.0}, not a square",
            guess.w, guess.h
        ));
    }
    if guess.w.min(guess.h) < MIN_SIDE {
        return Err(format!(
            "the board is only {:.0} pixels wide, too small to drag on",
            guess.w.min(guess.h)
        ));
    }
    let r = refine_rect(px, guess);
    let inside = r.x >= -2.0 && r.y >= -2.0 && r.x + r.w <= w + 2.0 && r.y + r.h <= h + 2.0;
    if !inside {
        return Err("the board runs off the picture".into());
    }
    if let Some(sq) = square {
        let got = r.w / 8.0;
        if sq > 0.0 && (got - sq).abs() > 0.2 * sq {
            return Err(format!(
                "the squares are {got:.0} wide, not the {sq:.0} that was set"
            ));
        }
    }
    let score = grid_score(px, r);
    if score < 8.0 {
        return Err("there is no checkerboard there".into());
    }
    // a real grid is a sharp peak: half a square away the lines fall on square middles
    let off = Rect::new(r.x + r.w / 16.0, r.y, r.w, r.h);
    if grid_score(px, off) > 0.8 * score {
        return Err("the grid there is not sharp enough to be a chessboard".into());
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::Board;
    use crate::grid::{BoardGeometry, Orientation};
    use crate::synth;

    fn pic() -> (Pixels, Rect) {
        let r = Rect::new(60.0, 40.0, 480.0, 480.0);
        let g = BoardGeometry::new(r, Orientation::WhiteBottom);
        (synth::render(&Board::startpos(), &g, 800, 600, &[]), r)
    }

    #[test]
    fn rough_corners_snap_onto_the_board() {
        let (px, r) = pic();
        let guess = rect_from_corners((r.x + r.w + 7.0, r.y + r.h - 9.0), (r.x - 6.0, r.y + 8.0));
        let got = accept(&px, guess, Some(60.0)).unwrap();
        assert!(
            (got.x - r.x).abs() < 3.0 && (got.y - r.y).abs() < 3.0,
            "{got:?}"
        );
        assert!((got.w - r.w).abs() < 5.0, "{got:?}");
    }

    #[test]
    fn a_guess_that_is_not_a_board_is_refused_with_a_reason() {
        let (px, r) = pic();
        let flat = Pixels::solid(800, 600, [200, 200, 200]);
        assert!(accept(&flat, r, None)
            .unwrap_err()
            .contains("no checkerboard"));
        let wide = Rect::new(60.0, 40.0, 480.0, 240.0);
        assert!(accept(&px, wide, None)
            .unwrap_err()
            .contains("not a square"));
        let tiny = Rect::new(60.0, 40.0, 60.0, 60.0);
        assert!(accept(&px, tiny, None).unwrap_err().contains("too small"));
        let off = Rect::new(500.0, 400.0, 480.0, 480.0);
        assert!(accept(&px, off, None).is_err());
        let nan = Rect::new(0.0, 0.0, f64::NAN, 10.0);
        assert!(accept(&px, nan, None).is_err());
    }

    #[test]
    fn a_wrong_square_size_is_refused() {
        let (px, r) = pic();
        let e = accept(&px, r, Some(30.0)).unwrap_err();
        assert!(e.contains("not the 30"), "{e}");
        assert!(accept(&px, r, Some(60.0)).is_ok());
        assert!(accept(&px, r, Some(0.0)).is_ok());
    }
}

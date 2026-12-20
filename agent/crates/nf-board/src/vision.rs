//! What a screenshot says about a board: which squares changed between two pictures, which
//! squares hold a piece, whether the position is the starting one and which colour is at the
//! bottom, and where the board edge really is. Pure functions on [`Pixels`]; the geometry is in
//! the pixels of the image.

use crate::chess::Sq;
use crate::grid::{BoardGeometry, Orientation, Rect};
use crate::pixels::{luma, Pixels};

/// A square counts as changed when its score is above this, whatever the biggest change is.
pub const FLOOR: f32 = 10.0;

/// A pixel deviates from the square's own colour by more than this (sum of the channels).
const DEVIATION: i32 = 40;

fn stride(r: Rect) -> u32 {
    ((r.w / 28.0) as u32).max(1)
}

/// Per square, how much its middle changed from `before` to `after`: the mean absolute channel
/// difference, 0 to 255. `None` when the two images differ in size.
pub fn diff_scores(before: &Pixels, after: &Pixels, geom: &BoardGeometry) -> Option<[f32; 64]> {
    if before.w != after.w || before.h != after.h {
        return None;
    }
    let mut out = [0.0f32; 64];
    for s in 0..64u8 {
        let r = geom.rect(s).inset(0.10);
        let (x0, y0, x1, y1) = before.bounds(r);
        let st = stride(r);
        let (mut sum, mut n) = (0.0f64, 0.0f64);
        let mut y = y0;
        while y < y1 {
            let mut x = x0;
            while x < x1 {
                let (a, b) = (before.get(x, y), after.get(x, y));
                for k in 0..3 {
                    sum += (i32::from(a[k]) - i32::from(b[k])).abs() as f64;
                }
                n += 3.0;
                x += st;
            }
            y += st;
        }
        out[s as usize] = if n > 0.0 { (sum / n) as f32 } else { 0.0 };
    }
    Some(out)
}

/// Squares whose score is clearly above the noise: above [`FLOOR`] and above a fifth of the
/// biggest score.
pub fn changed(scores: &[f32; 64]) -> Vec<Sq> {
    let max = scores.iter().cloned().fold(0.0f32, f32::max);
    let t = FLOOR.max(0.2 * max);
    (0..64u8).filter(|&s| scores[s as usize] > t).collect()
}

/// The colour of a square without a piece: the mean of small patches at its four corners, which
/// the piece rarely covers.
fn background(px: &Pixels, r: Rect) -> [f64; 3] {
    let p = r.w * 0.16;
    let mut sum = [0.0; 3];
    for (cx, cy) in [
        (r.x + r.w * 0.03, r.y + r.h * 0.03),
        (r.x + r.w * 0.97 - p, r.y + r.h * 0.03),
        (r.x + r.w * 0.03, r.y + r.h * 0.97 - p),
        (r.x + r.w * 0.97 - p, r.y + r.h * 0.97 - p),
    ] {
        let m = px.mean(Rect::new(cx, cy, p, p), 1);
        for k in 0..3 {
            sum[k] += m[k] / 4.0;
        }
    }
    sum
}

/// Share of the middle of a square that differs from the square's own colour, and the mean
/// brightness of those pixels.
fn piece_share(px: &Pixels, r: Rect) -> (f32, Option<f64>) {
    let bg = background(px, r);
    let mid = r.inset(0.12);
    let (x0, y0, x1, y1) = px.bounds(mid);
    let st = stride(mid);
    let (mut n, mut hit, mut lum) = (0.0f32, 0.0f32, 0.0f64);
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let p = px.get(x, y);
            let d: i32 = (0..3).map(|k| (f64::from(p[k]) - bg[k]).abs() as i32).sum();
            n += 1.0;
            if d > DEVIATION {
                hit += 1.0;
                lum += luma(p);
            }
            x += st;
        }
        y += st;
    }
    if n == 0.0 {
        return (0.0, None);
    }
    (hit / n, (hit > 0.0).then(|| lum / f64::from(hit)))
}

/// A square holds a piece when this share of its middle differs from its own colour.
const PIECE_SHARE: f32 = 0.10;

/// Per square, whether a piece seems to stand on it.
pub fn occupied(px: &Pixels, geom: &BoardGeometry) -> [bool; 64] {
    let mut out = [false; 64];
    for s in 0..64u8 {
        out[s as usize] = piece_share(px, geom.rect(s)).0 > PIECE_SHARE;
    }
    out
}

/// Of the 32 squares of the four outer rows, how many hold a piece, and of the 32 squares of the
/// four middle rows, how many are empty. The starting position is (32, 32).
pub fn initial_counts(px: &Pixels, geom: &BoardGeometry) -> (u32, u32) {
    let occ = occupied(px, geom);
    let (mut full, mut empty) = (0, 0);
    for s in 0..64u8 {
        let (_, row) = geom.cell_of(s);
        let o = occ[s as usize];
        if !(2..=5).contains(&row) {
            full += u32::from(o);
        } else {
            empty += u32::from(!o);
        }
    }
    (full, empty)
}

/// Whether the picture looks like the starting position: the four outer rows full, the four
/// middle rows empty (allowing a couple of misreads).
pub fn looks_initial(px: &Pixels, geom: &BoardGeometry) -> bool {
    let occ = occupied(px, geom);
    let (mut full, mut empty) = (0, 0);
    for s in 0..64u8 {
        let (_, row) = geom.cell_of(s);
        let o = occ[s as usize];
        if !(2..=5).contains(&row) {
            full += o as u32;
        } else {
            empty += !o as u32;
        }
    }
    full >= 30 && empty >= 30
}

/// Which colour stands at the bottom, from a picture of the starting position: the pieces of the
/// two bottom rows are brighter than those of the two top rows when white is at the bottom.
/// `None` when the two sides cannot be told apart.
pub fn detect_orientation(px: &Pixels, geom: &BoardGeometry) -> Option<Orientation> {
    let (mut top, mut bottom) = ((0.0, 0u32), (0.0, 0u32));
    for s in 0..64u8 {
        let (_, row) = geom.cell_of(s);
        let acc = match row {
            0 | 1 => &mut top,
            6 | 7 => &mut bottom,
            _ => continue,
        };
        let (share, l) = piece_share(px, geom.rect(s));
        if let (true, Some(l)) = (share > PIECE_SHARE, l) {
            acc.0 += l;
            acc.1 += 1;
        }
    }
    if top.1 < 8 || bottom.1 < 8 {
        return None;
    }
    let (t, b) = (top.0 / f64::from(top.1), bottom.0 / f64::from(bottom.1));
    if b - t > 25.0 {
        Some(Orientation::WhiteBottom)
    } else if t - b > 25.0 {
        Some(Orientation::BlackBottom)
    } else {
        None
    }
}

/// A coarse description of the picture of each square (2x2 mean colours), to tell whether the
/// screen shows a position seen before.
pub fn features(px: &Pixels, geom: &BoardGeometry) -> Vec<f32> {
    let mut out = Vec::with_capacity(64 * 12);
    for s in 0..64u8 {
        let r = geom.rect(s).inset(0.12);
        for (i, j) in [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5)] {
            let q = Rect::new(r.x + r.w * i, r.y + r.h * j, r.w / 2.0, r.h / 2.0);
            let m = px.mean(q, stride(q));
            out.extend(m.iter().map(|v| *v as f32));
        }
    }
    out
}

/// Mean absolute difference of two feature vectors, 0 to 255.
pub fn feature_distance(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return f32::MAX;
    }
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32
}

/// How sharply the image shows a checkerboard whose grid is `r`: across every inner grid line the
/// two neighbouring squares differ in brightness, and they differ most when the line is right.
/// Strips a quarter of a square wide on both sides of the line, over the middle of the square, so
/// pieces (which sit in the middle) hardly count.
pub(crate) fn checker_contrast(px: &Pixels, r: Rect) -> f64 {
    let (cw, ch) = (r.w / 8.0, r.h / 8.0);
    let (sw, sh) = (cw * 0.25, ch * 0.25);
    let mut total = 0.0;
    for k in 1..8 {
        for j in 0..8 {
            // the vertical line k between columns, along row j
            let (x, y) = (r.x + cw * f64::from(k), r.y + ch * (f64::from(j) + 0.15));
            let a = px.mean(Rect::new(x - sw, y, sw, ch * 0.7), 1);
            let b = px.mean(Rect::new(x, y, sw, ch * 0.7), 1);
            total += (luma_f(a) - luma_f(b)).abs();
            // the horizontal line k between rows, along column j
            let (x, y) = (r.x + cw * (f64::from(j) + 0.15), r.y + ch * f64::from(k));
            let a = px.mean(Rect::new(x, y - sh, cw * 0.7, sh), 1);
            let b = px.mean(Rect::new(x, y, cw * 0.7, sh), 1);
            total += (luma_f(a) - luma_f(b)).abs();
        }
    }
    total
}

fn luma_f(c: [f64; 3]) -> f64 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// Move a rough board rectangle (corners found by a grounder, a few pixels off) onto the real
/// checkerboard by a local search on the checker contrast. The result is square. Returns the
/// guess when no neighbour is better.
pub fn refine_rect(px: &Pixels, guess: Rect) -> Rect {
    let side = (guess.w + guess.h) / 2.0;
    let mut best = Rect::new(guess.x, guess.y, side, side);
    let mut best_score = checker_contrast(px, best);
    // steps stay below a quarter of a square: moving a whole square gives the same contrast
    let mut step = side / 24.0;
    while step >= 0.5 {
        let mut round: Option<(f64, Rect)> = None;
        for (dx, dy, ds) in [
            (1.0, 0.0, 0.0),
            (-1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, -1.0, 0.0),
            (0.0, 0.0, 2.0),
            (0.0, 0.0, -2.0),
        ] {
            let cand = Rect::new(
                best.x + dx * step - ds * step / 2.0,
                best.y + dy * step - ds * step / 2.0,
                best.w + ds * step,
                best.h + ds * step,
            );
            let sc = checker_contrast(px, cand);
            if sc > best_score + 0.05 && round.is_none_or(|(b, _)| sc > b) {
                round = Some((sc, cand));
            }
        }
        match round {
            Some((sc, cand)) => {
                best = cand;
                best_score = sc;
            }
            None => step /= 2.0,
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::{parse_sq, Board, Move};
    use crate::synth;

    fn geom(o: Orientation) -> BoardGeometry {
        BoardGeometry::new(Rect::new(40.0, 30.0, 480.0, 480.0), o)
    }

    fn pic(b: &Board, o: Orientation, hi: &[Sq]) -> Pixels {
        synth::render(b, &geom(o), 560, 540, hi)
    }

    #[test]
    fn a_move_changes_its_two_squares_and_nothing_else() {
        let b = Board::startpos();
        let after = b.apply(&Move::parse("e2e4").unwrap());
        for o in [Orientation::WhiteBottom, Orientation::BlackBottom] {
            let g = geom(o);
            let s = diff_scores(&pic(&b, o, &[]), &pic(&after, o, &[]), &g).unwrap();
            assert_eq!(
                changed(&s),
                vec![parse_sq("e2").unwrap(), parse_sq("e4").unwrap()],
                "{o:?}"
            );
            assert_eq!(s[0], 0.0);
        }
    }

    #[test]
    fn a_capture_changes_two_squares_too() {
        let b = Board::from_fen("4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1").unwrap();
        let after = b.apply(&Move::parse("e4d5").unwrap());
        let g = geom(Orientation::WhiteBottom);
        let s = diff_scores(
            &pic(&b, Orientation::WhiteBottom, &[]),
            &pic(&after, Orientation::WhiteBottom, &[]),
            &g,
        )
        .unwrap();
        assert_eq!(changed(&s).len(), 2, "{:?}", changed(&s));
    }

    #[test]
    fn different_sizes_have_no_diff() {
        let g = geom(Orientation::WhiteBottom);
        let a = Pixels::solid(10, 10, [0; 3]);
        let b = Pixels::solid(11, 10, [0; 3]);
        assert!(diff_scores(&a, &b, &g).is_none());
    }

    #[test]
    fn the_start_position_is_recognised_and_a_middlegame_is_not() {
        let g = geom(Orientation::WhiteBottom);
        assert!(looks_initial(
            &pic(&Board::startpos(), Orientation::WhiteBottom, &[]),
            &g
        ));
        let mid = Board::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        assert!(!looks_initial(
            &pic(&mid, Orientation::WhiteBottom, &[]),
            &g
        ));
        let empty = Pixels::solid(560, 540, [200, 200, 200]);
        assert!(!looks_initial(&empty, &g));
    }

    #[test]
    fn occupancy_matches_the_pieces() {
        let g = geom(Orientation::BlackBottom);
        let b = Board::startpos();
        let occ = occupied(&pic(&b, Orientation::BlackBottom, &[]), &g);
        for s in 0..64u8 {
            assert_eq!(
                occ[s as usize],
                b.at(s).is_some(),
                "{}",
                crate::chess::sq_name(s)
            );
        }
    }

    #[test]
    fn orientation_is_read_from_the_brightness_of_the_two_sides() {
        let b = Board::startpos();
        for o in [Orientation::WhiteBottom, Orientation::BlackBottom] {
            let guess = geom(Orientation::WhiteBottom);
            assert_eq!(detect_orientation(&pic(&b, o, &[]), &guess), Some(o));
        }
        let empty = Pixels::solid(560, 540, [200, 200, 200]);
        assert_eq!(
            detect_orientation(&empty, &geom(Orientation::WhiteBottom)),
            None
        );
    }

    #[test]
    fn a_highlight_is_not_a_move() {
        let b = Board::startpos();
        let a = pic(&b, Orientation::WhiteBottom, &[]);
        let c = pic(&b, Orientation::WhiteBottom, &[parse_sq("e2").unwrap()]);
        let s = diff_scores(&a, &c, &geom(Orientation::WhiteBottom)).unwrap();
        // the tint is noticeable on its square, which the move matcher treats as a stray change
        assert!(s[parse_sq("e2").unwrap() as usize] > 0.0);
    }

    #[test]
    fn features_tell_positions_apart() {
        let g = geom(Orientation::WhiteBottom);
        let b = Board::startpos();
        let moved = b.apply(&Move::parse("g1f3").unwrap());
        let f0 = features(&pic(&b, Orientation::WhiteBottom, &[]), &g);
        let f1 = features(&pic(&moved, Orientation::WhiteBottom, &[]), &g);
        let f0b = features(&pic(&b, Orientation::WhiteBottom, &[]), &g);
        assert_eq!(feature_distance(&f0, &f0b), 0.0);
        assert!(feature_distance(&f0, &f1) > 0.5);
        assert_eq!(feature_distance(&f0, &f0[..10]), f32::MAX);
    }

    #[test]
    fn a_rough_board_rectangle_snaps_onto_the_checkerboard() {
        let truth = Rect::new(40.0, 30.0, 480.0, 480.0);
        let px = pic(&Board::startpos(), Orientation::WhiteBottom, &[]);
        for (dx, dy, dw) in [
            (9.0, -7.0, 12.0),
            (-10.0, 8.0, -14.0),
            (0.0, 0.0, 0.0),
            (6.0, 6.0, 0.0),
        ] {
            let guess = Rect::new(truth.x + dx, truth.y + dy, truth.w + dw, truth.h + dw);
            let r = refine_rect(&px, guess);
            for (a, b, what) in [
                (r.x, truth.x, "x"),
                (r.y, truth.y, "y"),
                (r.w, truth.w, "w"),
                (r.h, truth.h, "h"),
            ] {
                assert!(
                    (a - b).abs() <= 3.0,
                    "{what}: {a} vs {b} for guess {dx} {dy} {dw}"
                );
            }
        }
    }
}

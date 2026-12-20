//! A synthetic board picture: squares, round pieces of kind-dependent size with an outline, an
//! optional highlight. For tests and mock screens only, nothing here reads the real screen.

use crate::chess::{Board, Color, Kind, Sq};
use crate::grid::BoardGeometry;
use crate::pixels::Pixels;

/// Light square colour.
pub const LIGHT: [u8; 3] = [240, 217, 181];
/// Dark square colour.
pub const DARK: [u8; 3] = [181, 136, 99];
/// Window background around the board.
pub const BACKGROUND: [u8; 3] = [214, 214, 218];

fn radius(kind: Kind) -> f64 {
    match kind {
        Kind::Pawn => 0.20,
        Kind::Knight => 0.26,
        Kind::Bishop => 0.29,
        Kind::Rook => 0.32,
        Kind::Queen => 0.36,
        Kind::King => 0.40,
    }
}

/// Draw `board` on a `w x h` canvas inside `geom` (in pixels). `highlight` squares get a yellow
/// tint, like a last-move marker.
pub fn render(board: &Board, geom: &BoardGeometry, w: u32, h: u32, highlight: &[Sq]) -> Pixels {
    let mut px = Pixels::solid(w, h, BACKGROUND);
    for s in 0..64u8 {
        let r = geom.rect(s);
        // a1 is dark: file + rank even is dark
        let dark = (s % 8 + s / 8) % 2 == 0;
        let mut c = if dark { DARK } else { LIGHT };
        if highlight.contains(&s) {
            c = [c[0].saturating_sub(10), c[1], 90];
        }
        px.fill(r, c);
        if let Some(p) = board.at(s) {
            let (cx, cy) = r.centre();
            let rad = radius(p.kind) * r.w;
            let (fill, ring) = match p.color {
                Color::White => ([250, 250, 250], [60, 60, 60]),
                Color::Black => ([25, 25, 25], [200, 200, 200]),
            };
            let ring_w = (0.06 * r.w).max(1.5);
            let y0 = (cy - rad - ring_w).floor() as i64;
            let y1 = (cy + rad + ring_w).ceil() as i64;
            let x0 = (cx - rad - ring_w).floor() as i64;
            let x1 = (cx + rad + ring_w).ceil() as i64;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
                    if d <= rad {
                        px.put(x, y, fill);
                    } else if d <= rad + ring_w {
                        px.put(x, y, ring);
                    }
                }
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::parse_sq;
    use crate::grid::{Orientation, Rect};

    #[test]
    fn the_picture_has_pieces_where_the_board_has_them() {
        let g = BoardGeometry::new(
            Rect::new(20.0, 10.0, 400.0, 400.0),
            Orientation::WhiteBottom,
        );
        let px = render(&Board::startpos(), &g, 440, 420, &[]);
        let e2 = g.centre(parse_sq("e2").unwrap());
        let e4 = g.centre(parse_sq("e4").unwrap());
        assert_eq!(px.get(e2.0 as u32, e2.1 as u32), [250, 250, 250]);
        assert_ne!(px.get(e4.0 as u32, e4.1 as u32), [250, 250, 250]);
        let e7 = g.centre(parse_sq("e7").unwrap());
        assert_eq!(px.get(e7.0 as u32, e7.1 as u32), [25, 25, 25]);
        assert_eq!(px.get(2, 2), BACKGROUND);
    }
}

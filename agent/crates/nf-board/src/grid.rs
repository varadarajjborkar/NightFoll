//! A rectangular grid on the screen (or in a screenshot) and the chess board laid on it.
//!
//! The grid knows nothing about chess: it maps cell (column, row) to a rectangle and a centre,
//! row 0 at the top. [`BoardGeometry`] adds the orientation, which side of the board is at the
//! bottom of the screen, and maps squares to cells. Checkers or go would use the same grid with
//! other cell contents.

use crate::chess::{file_of, rank_of, sq, Sq};

/// A rectangle `x, y, width, height` in screen points or screenshot pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

impl Rect {
    /// A rectangle.
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    /// The rectangle through two opposite corners, in any order.
    pub fn from_corners(a: (f64, f64), b: (f64, f64)) -> Rect {
        Rect {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs(),
            h: (a.1 - b.1).abs(),
        }
    }

    /// Centre point.
    pub fn centre(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Whether the point is inside.
    pub fn contains(&self, p: (f64, f64)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }

    /// Shrunk by `f` of each side on every edge (`0.15` keeps the middle 70 percent).
    pub fn inset(&self, f: f64) -> Rect {
        Rect {
            x: self.x + self.w * f,
            y: self.y + self.h * f,
            w: self.w * (1.0 - 2.0 * f),
            h: self.h * (1.0 - 2.0 * f),
        }
    }

    /// Scaled about the origin and moved: `screen = origin + pixel * per_pixel`.
    pub fn map(&self, origin: (f64, f64), per_pixel: f64) -> Rect {
        Rect {
            x: origin.0 + self.x * per_pixel,
            y: origin.1 + self.y * per_pixel,
            w: self.w * per_pixel,
            h: self.h * per_pixel,
        }
    }

    /// The inverse of [`Rect::map`]: from screen points to screenshot pixels.
    pub fn unmap(&self, origin: (f64, f64), per_pixel: f64) -> Rect {
        Rect {
            x: (self.x - origin.0) / per_pixel,
            y: (self.y - origin.1) / per_pixel,
            w: self.w / per_pixel,
            h: self.h / per_pixel,
        }
    }
}

/// `cols x rows` equal cells filling a rectangle; row 0 is the top row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// The whole grid.
    pub rect: Rect,
    /// Columns.
    pub cols: u8,
    /// Rows.
    pub rows: u8,
}

impl Grid {
    /// A grid.
    pub fn new(rect: Rect, cols: u8, rows: u8) -> Grid {
        Grid { rect, cols, rows }
    }

    /// Cell width and height.
    pub fn cell_size(&self) -> (f64, f64) {
        (
            self.rect.w / f64::from(self.cols),
            self.rect.h / f64::from(self.rows),
        )
    }

    /// The rectangle of a cell.
    pub fn cell(&self, col: u8, row: u8) -> Rect {
        let (cw, ch) = self.cell_size();
        Rect::new(
            self.rect.x + f64::from(col) * cw,
            self.rect.y + f64::from(row) * ch,
            cw,
            ch,
        )
    }

    /// The centre of a cell.
    pub fn centre(&self, col: u8, row: u8) -> (f64, f64) {
        self.cell(col, row).centre()
    }

    /// The cell under a point.
    pub fn cell_at(&self, p: (f64, f64)) -> Option<(u8, u8)> {
        if !self.rect.contains(p) {
            return None;
        }
        let (cw, ch) = self.cell_size();
        let col = ((p.0 - self.rect.x) / cw) as u8;
        let row = ((p.1 - self.rect.y) / ch) as u8;
        (col < self.cols && row < self.rows).then_some((col, row))
    }
}

/// Which side of the board is at the bottom of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// White at the bottom (the usual view): a1 is the bottom left cell.
    WhiteBottom,
    /// Black at the bottom: h8 is the bottom left cell.
    BlackBottom,
}

impl Orientation {
    /// The colour at the bottom.
    pub fn bottom(self) -> crate::chess::Color {
        match self {
            Orientation::WhiteBottom => crate::chess::Color::White,
            Orientation::BlackBottom => crate::chess::Color::Black,
        }
    }
}

/// An 8x8 board on the screen with its orientation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardGeometry {
    /// The cells.
    pub grid: Grid,
    /// Which colour is at the bottom.
    pub orientation: Orientation,
}

impl BoardGeometry {
    /// A board filling `rect`.
    pub fn new(rect: Rect, orientation: Orientation) -> BoardGeometry {
        BoardGeometry {
            grid: Grid::new(rect, 8, 8),
            orientation,
        }
    }

    /// The cell (column, row from the top) of a square.
    pub fn cell_of(&self, s: Sq) -> (u8, u8) {
        let (f, r) = (file_of(s), rank_of(s));
        match self.orientation {
            Orientation::WhiteBottom => (f, 7 - r),
            Orientation::BlackBottom => (7 - f, r),
        }
    }

    /// The square of a cell.
    pub fn square_of(&self, col: u8, row: u8) -> Sq {
        match self.orientation {
            Orientation::WhiteBottom => sq(col, 7 - row),
            Orientation::BlackBottom => sq(7 - col, row),
        }
    }

    /// The centre of a square.
    pub fn centre(&self, s: Sq) -> (f64, f64) {
        let (c, r) = self.cell_of(s);
        self.grid.centre(c, r)
    }

    /// The rectangle of a square.
    pub fn rect(&self, s: Sq) -> Rect {
        let (c, r) = self.cell_of(s);
        self.grid.cell(c, r)
    }

    /// The square under a point.
    pub fn square_at(&self, p: (f64, f64)) -> Option<Sq> {
        self.grid.cell_at(p).map(|(c, r)| self.square_of(c, r))
    }

    /// The same board in other units (see [`Rect::map`]).
    pub fn map(&self, origin: (f64, f64), per_pixel: f64) -> BoardGeometry {
        BoardGeometry {
            grid: Grid {
                rect: self.grid.rect.map(origin, per_pixel),
                ..self.grid
            },
            orientation: self.orientation,
        }
    }

    /// The same board with the other orientation.
    pub fn with_orientation(&self, o: Orientation) -> BoardGeometry {
        BoardGeometry {
            orientation: o,
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::parse_sq;

    fn board(o: Orientation) -> BoardGeometry {
        BoardGeometry::new(Rect::new(100.0, 50.0, 800.0, 800.0), o)
    }

    #[test]
    fn white_at_the_bottom_puts_a1_bottom_left_and_e2_in_the_right_place() {
        let g = board(Orientation::WhiteBottom);
        assert_eq!(g.centre(parse_sq("a1").unwrap()), (150.0, 800.0));
        assert_eq!(g.centre(parse_sq("h8").unwrap()), (850.0, 100.0));
        assert_eq!(g.centre(parse_sq("e2").unwrap()), (550.0, 700.0));
        assert_eq!(g.cell_of(parse_sq("e4").unwrap()), (4, 4));
    }

    #[test]
    fn black_at_the_bottom_turns_the_board_half_a_turn() {
        let g = board(Orientation::BlackBottom);
        assert_eq!(g.centre(parse_sq("h8").unwrap()), (150.0, 800.0));
        assert_eq!(g.centre(parse_sq("a1").unwrap()), (850.0, 100.0));
        assert_eq!(g.centre(parse_sq("e7").unwrap()), (450.0, 700.0));
    }

    #[test]
    fn every_square_round_trips_through_its_centre_in_both_orientations() {
        for o in [Orientation::WhiteBottom, Orientation::BlackBottom] {
            let g = board(o);
            for s in 0..64u8 {
                assert_eq!(g.square_at(g.centre(s)), Some(s), "{o:?} {s}");
                let (c, r) = g.cell_of(s);
                assert_eq!(g.square_of(c, r), s);
            }
        }
    }

    #[test]
    fn points_outside_the_board_have_no_square() {
        let g = board(Orientation::WhiteBottom);
        assert_eq!(g.square_at((99.0, 100.0)), None);
        assert_eq!(g.square_at((900.0, 100.0)), None);
        assert_eq!(g.square_at((150.0, 850.0)), None);
        assert_eq!(g.square_at((899.9, 849.9)), Some(parse_sq("h1").unwrap()));
    }

    #[test]
    fn rects_map_between_pixels_and_points() {
        let r = Rect::new(10.0, 20.0, 80.0, 40.0);
        let m = r.map((100.0, 50.0), 0.5);
        assert_eq!(m, Rect::new(105.0, 60.0, 40.0, 20.0));
        assert_eq!(m.unmap((100.0, 50.0), 0.5), r);
        assert_eq!(
            Rect::from_corners((5.0, 9.0), (1.0, 3.0)),
            Rect::new(1.0, 3.0, 4.0, 6.0)
        );
        assert_eq!(r.inset(0.25), Rect::new(30.0, 30.0, 40.0, 20.0));
    }

    #[test]
    fn a_generic_grid_is_not_tied_to_eight() {
        let g = Grid::new(Rect::new(0.0, 0.0, 90.0, 60.0), 9, 6);
        assert_eq!(g.centre(8, 5), (85.0, 55.0));
        assert_eq!(g.cell_at((85.0, 55.0)), Some((8, 5)));
        assert_eq!(g.cell_at((90.0, 10.0)), None);
    }
}

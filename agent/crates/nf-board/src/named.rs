//! A board whose squares have names in the accessibility tree: "white pawn, e2", "e4". Such a board
//! needs no picture, so it may be drawn in any way, in three dimensions too, and turned any way.

use crate::chess::{parse_sq, sq, Board, Color, Move, Sq};

/// A board that was read by its names.
#[derive(Debug, Clone)]
pub struct Named {
    /// The pieces, and whose turn it is.
    pub board: Board,
    refs: Vec<(Sq, String)>,
}

impl Named {
    /// The ref of a square.
    pub fn at(&self, s: Sq) -> Option<&str> {
        self.refs
            .iter()
            .find(|(q, _)| *q == s)
            .map(|(_, r)| r.as_str())
    }

    /// Whether the same pieces stand on the same squares.
    pub fn same_pieces(&self, other: &Board) -> bool {
        (0..8).all(|f| (0..8).all(|r| self.board.at(sq(f, r)) == other.at(sq(f, r))))
    }

    /// The move that leads from `before` to this board, when one does.
    pub fn played(&self, before: &Board) -> Option<Move> {
        before
            .legal_moves()
            .into_iter()
            .find(|m| self.same_pieces(&before.apply(m)))
    }
}

fn letter(kind: &str) -> Option<char> {
    Some(match kind {
        "pawn" => 'p',
        "knight" => 'n',
        "bishop" => 'b',
        "rook" => 'r',
        "queen" => 'q',
        "king" => 'k',
        _ => return None,
    })
}

/// Read a board from the refs and labels of a window and its title. `None` when it does not show
/// every square by name.
pub fn read<'a>(items: impl Iterator<Item = (&'a str, &'a str)>, title: &str) -> Option<Named> {
    let mut men = [[None::<char>; 8]; 8];
    let mut refs: Vec<(Sq, String)> = Vec::new();
    for (r, label) in items {
        let low = label.to_lowercase();
        let w: Vec<&str> = low
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let (s, man) = match w.as_slice() {
            [s] => (parse_sq(s), None),
            [colour @ ("white" | "black"), kind, s] => {
                let Some(l) = letter(kind) else { continue };
                let l = if *colour == "white" {
                    l.to_ascii_uppercase()
                } else {
                    l
                };
                (parse_sq(s), Some(l))
            }
            _ => continue,
        };
        let Some(s) = s.filter(|s| !refs.iter().any(|(q, _)| q == s)) else {
            continue;
        };
        let (f, rank) = (crate::chess::file_of(s), crate::chess::rank_of(s));
        men[usize::from(rank)][usize::from(f)] = man;
        refs.push((s, r.to_string()));
    }
    if refs.len() != 64 {
        return None;
    }
    let t = title.to_lowercase();
    let turn = if t.contains("black to move") {
        Color::Black
    } else {
        Color::White
    };
    let mut fen = String::new();
    for rank in (0..8).rev() {
        let mut gap = 0;
        for man in men[rank] {
            match man {
                Some(c) => {
                    if gap > 0 {
                        fen.push_str(&gap.to_string());
                    }
                    gap = 0;
                    fen.push(c);
                }
                None => gap += 1,
            }
        }
        if gap > 0 {
            fen.push_str(&gap.to_string());
        }
        if rank > 0 {
            fen.push('/');
        }
    }
    // A king and a rook at home may castle: what moved before is not told.
    let mut castle = String::new();
    for (row, k, side) in [(0, 'K', ['K', 'Q']), (7, 'k', ['k', 'q'])] {
        let rook = if row == 0 { 'R' } else { 'r' };
        if men[row][4] == Some(k) {
            if men[row][7] == Some(rook) {
                castle.push(side[0]);
            }
            if men[row][0] == Some(rook) {
                castle.push(side[1]);
            }
        }
    }
    if castle.is_empty() {
        castle.push('-');
    }
    let side = if turn == Color::White { 'w' } else { 'b' };
    let board = Board::from_fen(&format!("{fen} {side} {castle} - 0 1"))?;
    Some(Named { board, refs })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(fen: &str) -> Vec<(String, String)> {
        let b = Board::from_fen(fen).unwrap();
        (0..8)
            .flat_map(|r| (0..8).map(move |f| sq(f, r)))
            .enumerate()
            .map(|(i, s)| {
                let n = crate::chess::sq_name(s);
                let l = b.at(s).map_or(n.clone(), |p| {
                    format!("{} {}, {n}", p.color.name(), p.kind.name())
                });
                (format!("e{}", i + 2), l)
            })
            .collect()
    }

    fn board(fen: &str, title: &str) -> Option<Named> {
        let l = labels(fen);
        read(l.iter().map(|(r, l)| (r.as_str(), l.as_str())), title)
    }

    // The chess program of macOS (demo of 26 December): a board in three dimensions.
    #[test]
    fn a_board_is_read_by_the_names_of_its_squares() {
        let n = board(
            &Board::startpos().to_fen(),
            "Game 1 | me - Computer   (White to Move)",
        )
        .unwrap();
        assert_eq!(n.board, Board::startpos());
        assert_eq!(n.at(parse_sq("e2").unwrap()), Some("e14"));
        assert_eq!(n.at(parse_sq("e4").unwrap()), Some("e30"));
    }

    #[test]
    fn the_move_between_two_boards_is_found() {
        let m = Move::parse("e2e4").unwrap();
        let after = Board::startpos().apply(&m);
        let n = board(&after.to_fen(), "(Black to Move)").unwrap();
        assert_eq!(n.board.side, Color::Black);
        assert_eq!(
            n.played(&Board::startpos()).map(|m| m.uci()),
            Some("e2e4".into())
        );
        assert_eq!(n.played(&after), None);
    }

    #[test]
    fn a_window_with_a_few_such_names_is_no_board() {
        let l = labels(&Board::startpos().to_fen());
        assert!(read(
            l.iter().take(40).map(|(r, l)| (r.as_str(), l.as_str())),
            "x"
        )
        .is_none());
    }
}

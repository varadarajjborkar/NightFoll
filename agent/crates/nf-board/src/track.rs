//! Following a game by looking at the screen: which legal move explains the squares that
//! changed between two screenshots, and the history needed to undo.

use crate::chess::{Board, Color, Kind, Move, Sq};
use crate::vision::{feature_distance, FLOOR};

/// A move found from the squares that changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Identified {
    /// The moves, in order (one, or two when the screen jumped over a reply).
    pub moves: Vec<Move>,
    /// How much better this explanation is than the next one, 0 to 2 or more.
    pub margin: f32,
}

/// Whether nothing changed on the board.
pub fn quiet(scores: &[f32; 64]) -> bool {
    scores.iter().all(|s| *s <= FLOOR)
}

fn norm(scores: &[f32; 64]) -> [f32; 64] {
    let max = scores.iter().cloned().fold(0.0f32, f32::max).max(FLOOR);
    let mut n = [0.0; 64];
    for s in 0..64 {
        n[s] = (scores[s] / max).min(1.0);
    }
    n
}

/// How well a set of touched squares explains the normalised scores: `Some((gain, stray))` when
/// every touched square changed, with the total change left unexplained.
fn explain(n: &[f32; 64], raw: &[f32; 64], touched: &[Sq]) -> Option<(f32, f32)> {
    let mut gain = 0.0;
    for &s in touched {
        if raw[s as usize] <= FLOOR * 0.6 {
            return None;
        }
        gain += n[s as usize];
    }
    let stray: f32 = (0..64u8)
        .filter(|s| !touched.contains(s) && n[*s as usize] > 0.2)
        .map(|s| n[s as usize])
        .sum();
    Some((gain - 0.7 * stray, stray))
}

/// A promotion is read as the queen: the screen cannot tell the pieces apart reliably.
fn canonical(m: &Move) -> bool {
    m.promo.is_none() || m.promo == Some(Kind::Queen)
}

/// The legal move (or the two moves, when one ply was missed) of the side to move that explain
/// the change scores of the board squares. `None` when nothing changed or nothing fits.
pub fn identify(board: &Board, scores: &[f32; 64]) -> Option<Identified> {
    if quiet(scores) {
        return None;
    }
    let n = norm(scores);
    let mut best: Vec<(f32, f32, Vec<Move>)> = Vec::new();
    for m in board.legal_moves().into_iter().filter(canonical) {
        if let Some((g, stray)) = explain(&n, scores, &board.touched(&m)) {
            best.push((g, stray, vec![m]));
        }
    }
    let single_ok = best.iter().any(|(_, stray, _)| *stray < 0.5);
    if !single_ok {
        for m1 in board.legal_moves().into_iter().filter(canonical) {
            let b1 = board.apply(&m1);
            let t1 = board.touched(&m1);
            for m2 in b1.legal_moves().into_iter().filter(canonical) {
                let mut t = t1.clone();
                for s in b1.touched(&m2) {
                    if !t.contains(&s) {
                        t.push(s);
                    }
                }
                // a piece that moves twice leaves no mark on the square in between: both plies
                // must show on distinct squares, which `explain` demands of every square
                if let Some((g, stray)) = explain(&n, scores, &t) {
                    best.push((g - 0.3, stray, vec![m1, m2]));
                }
            }
        }
    }
    best.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let (g, stray, moves) = best.first().cloned()?;
    if stray >= 1.0 {
        return None;
    }
    let margin = best.get(1).map_or(g.max(1.0), |second| g - second.0);
    Some(Identified { moves, margin })
}

/// Whether the screen shows `m` made on `board`: both squares changed, nothing else did much.
pub fn shows_move(board: &Board, m: &Move, scores: &[f32; 64]) -> bool {
    if quiet(scores) {
        return false;
    }
    let n = norm(scores);
    explain(&n, scores, &board.touched(m)).is_some_and(|(_, stray)| stray < 1.0)
}

/// One position of the game and how the board looked on screen with it.
#[derive(Debug, Clone)]
struct Entry {
    board: Board,
    features: Vec<f32>,
}

/// A game being followed.
#[derive(Debug, Clone)]
pub struct Game {
    /// The position now.
    pub board: Board,
    /// The colour the user plays (the bottom of the screen).
    pub ours: Color,
    history: Vec<Entry>,
}

impl Game {
    /// A new game from the starting position, with how the screen looks now.
    pub fn new(ours: Color, features: Vec<f32>) -> Game {
        let board = Board::startpos();
        Game {
            ours,
            history: vec![Entry {
                board: board.clone(),
                features,
            }],
            board,
        }
    }

    /// Whether it is the user's turn.
    pub fn our_turn(&self) -> bool {
        self.board.side == self.ours
    }

    /// How many plies have been played.
    pub fn plies(&self) -> usize {
        self.history.len() - 1
    }

    /// Make a move on the board and remember how the screen looked afterwards.
    pub fn push(&mut self, m: &Move, features: Vec<f32>) {
        self.board = self.board.apply(m);
        self.history.push(Entry {
            board: self.board.clone(),
            features,
        });
    }

    /// Replace the screen features of the latest position (after the screen has settled).
    pub fn refresh(&mut self, features: Vec<f32>) {
        if let Some(e) = self.history.last_mut() {
            e.features = features;
        }
    }

    /// Which earlier position the screen shows now, as the number of plies to take back
    /// (0 when it still shows the latest one). `None` when it matches none of them closely.
    pub fn match_screen(&self, features: &[f32]) -> Option<usize> {
        let mut d: Vec<(usize, f32)> = self
            .history
            .iter()
            .enumerate()
            .map(|(i, e)| (i, feature_distance(&e.features, features)))
            .collect();
        d.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let (i, best) = *d.first()?;
        // a position seen before looks almost the same (noise, a highlight); a position never
        // seen is about as far from the nearest one as the positions are from each other
        let others = d.get(1).map_or(f32::MAX, |x| x.1);
        let sure = best < 1.0 && (best < 0.4 * others || others == f32::MAX && best < 0.3);
        sure.then(|| self.history.len() - 1 - i)
    }

    /// Take back `plies` plies.
    pub fn rewind(&mut self, plies: usize) {
        let keep = self.history.len().saturating_sub(plies).max(1);
        self.history.truncate(keep);
        if let Some(e) = self.history.last() {
            self.board = e.board.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::{parse_sq, sq_name};
    use crate::grid::{BoardGeometry, Orientation, Rect};
    use crate::{synth, vision};

    fn geom(o: Orientation) -> BoardGeometry {
        BoardGeometry::new(Rect::new(40.0, 30.0, 480.0, 480.0), o)
    }

    fn scores(a: &Board, b: &Board, o: Orientation, hi: &[Sq]) -> [f32; 64] {
        let g = geom(o);
        let pa = synth::render(a, &g, 560, 540, &[]);
        let pb = synth::render(b, &g, 560, 540, hi);
        vision::diff_scores(&pa, &pb, &g).unwrap()
    }

    fn play(b: &Board, ms: &[&str]) -> Board {
        ms.iter().fold(b.clone(), |b, m| {
            let m = Move::parse(m).unwrap();
            assert!(b.is_legal(&m), "{m} in {}", b.to_fen());
            b.apply(&m)
        })
    }

    #[test]
    fn the_reply_is_found_in_both_orientations() {
        for o in [Orientation::WhiteBottom, Orientation::BlackBottom] {
            let before = play(&Board::startpos(), &["e2e4"]);
            let after = play(&before, &["e7e5"]);
            let s = scores(&before, &after, o, &[]);
            let id = identify(&before, &s).unwrap();
            assert_eq!(id.moves, vec![Move::parse("e7e5").unwrap()], "{o:?}");
            assert!(id.margin > 0.5, "{}", id.margin);
        }
    }

    #[test]
    fn replies_of_every_kind_are_found_by_looking_alone() {
        // a capture, a castle, an en passant, a promotion and a knight move
        let cases = [
            (
                "rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 2",
                "d5e4",
            ),
            ("r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1", "e8g8"),
            ("r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1", "e8c8"),
            ("4k3/8/8/8/3pP3/8/8/4K3 b - e3 0 1", "d4e3"),
            ("8/8/8/8/8/8/p6k/4K3 b - - 0 1", "a2a1q"),
            (
                "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b KQkq - 1 1",
                "g8f6",
            ),
        ];
        for (fen, mv) in cases {
            let before = Board::from_fen(fen).unwrap();
            let m = Move::parse(mv).unwrap();
            assert!(before.is_legal(&m), "{mv}");
            let after = before.apply(&m);
            let s = scores(&before, &after, Orientation::WhiteBottom, &[]);
            let id = identify(&before, &s).unwrap_or_else(|| panic!("{mv} not found"));
            assert_eq!(id.moves, vec![m], "{mv}");
        }
    }

    #[test]
    fn a_stray_highlight_does_not_hide_the_move() {
        let before = play(&Board::startpos(), &["g1f3"]);
        let after = play(&before, &["d7d5"]);
        let s = scores(
            &before,
            &after,
            Orientation::WhiteBottom,
            &[parse_sq("c7").unwrap()],
        );
        let id = identify(&before, &s).unwrap();
        assert_eq!(id.moves, vec![Move::parse("d7d5").unwrap()]);
    }

    #[test]
    fn two_missed_plies_are_found_as_a_pair() {
        let before = Board::startpos();
        let after = play(&before, &["e2e4", "c7c5"]);
        let s = scores(&before, &after, Orientation::WhiteBottom, &[]);
        let id = identify(&before, &s).unwrap();
        assert_eq!(
            id.moves,
            vec![Move::parse("e2e4").unwrap(), Move::parse("c7c5").unwrap()]
        );
    }

    #[test]
    fn nothing_changed_means_no_move_and_a_change_of_the_wrong_side_is_no_move() {
        let b = Board::startpos();
        let s = scores(&b, &b, Orientation::WhiteBottom, &[]);
        assert!(quiet(&s));
        assert!(identify(&b, &s).is_none());
        // e7e5 on screen while white is to move: not a legal move of the side to move
        let black = play(&b, &["e2e4"]);
        let wrong = play(&black, &["e7e5"]);
        let s = scores(&black, &wrong, Orientation::WhiteBottom, &[]);
        assert!(identify(&b, &s).is_none());
    }

    #[test]
    fn our_own_move_is_confirmed_only_when_both_squares_changed() {
        let b = Board::startpos();
        let m = Move::parse("e2e4").unwrap();
        let s = scores(&b, &b.apply(&m), Orientation::WhiteBottom, &[]);
        assert!(shows_move(&b, &m, &s));
        assert!(!shows_move(&b, &Move::parse("d2d4").unwrap(), &s));
        let none = scores(&b, &b, Orientation::WhiteBottom, &[]);
        assert!(!shows_move(&b, &m, &none));
    }

    #[test]
    fn game_history_matches_the_screen_after_an_undo() {
        let g = geom(Orientation::WhiteBottom);
        let feats = |b: &Board| vision::features(&synth::render(b, &g, 560, 540, &[]), &g);
        let b0 = Board::startpos();
        let b1 = play(&b0, &["e2e4"]);
        let b2 = play(&b1, &["e7e5"]);
        let mut game = Game::new(Color::White, feats(&b0));
        game.push(&Move::parse("e2e4").unwrap(), feats(&b1));
        game.push(&Move::parse("e7e5").unwrap(), feats(&b2));
        assert_eq!(game.plies(), 2);
        assert!(game.our_turn());
        assert_eq!(game.match_screen(&feats(&b2)), Some(0));
        assert_eq!(game.match_screen(&feats(&b1)), Some(1));
        assert_eq!(game.match_screen(&feats(&b0)), Some(2));
        let other = play(&b0, &["d2d4"]);
        assert_eq!(game.match_screen(&feats(&other)), None);
        game.rewind(2);
        assert_eq!(game.board, b0);
        assert_eq!(game.plies(), 0);
        game.rewind(5);
        assert_eq!(game.plies(), 0, "the start position stays");
        assert_eq!(sq_name(parse_sq("e4").unwrap()), "e4");
    }
}

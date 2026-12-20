//! A chess game followed by pictures of the screen. The session remembers the position and the
//! last picture; each new picture is explained by the moves that fit the squares that changed,
//! so the opponent's reply is read from the screen and a move that was made can be confirmed.

use crate::chess::{Board, Color, Move};
use crate::choose::describe;
use crate::grid::BoardGeometry;
use crate::pixels::Pixels;
use crate::track::{identify, quiet, shows_move, Game};
use crate::vision::{diff_scores, features, initial_counts};

/// What a new picture showed compared with the game as followed.
#[derive(Debug, Clone, PartialEq)]
pub enum Synced {
    /// The same position.
    Same,
    /// The opponent (or the user by hand) played these moves.
    Played(Vec<Move>),
    /// This many plies were taken back.
    TookBack(usize),
}

/// A game being followed and the picture it was last seen in.
#[derive(Debug, Clone)]
pub struct Session {
    /// The game.
    pub game: Game,
    last: Pixels,
}

impl Session {
    /// Begin following a game from a picture of the starting position. `ours` is the colour the
    /// user plays.
    pub fn start(px: &Pixels, geom: &BoardGeometry, ours: Color) -> Result<Session, String> {
        let (full, empty) = initial_counts(px, geom);
        // one misread square is allowed; a game one move old is not the starting position
        if full + empty < 63 {
            return Err("the pieces are not in the starting position".into());
        }
        Ok(Session {
            game: Game::new(ours, features(px, geom)),
            last: px.clone(),
        })
    }

    /// Whether it is the user's turn.
    pub fn our_turn(&self) -> bool {
        self.game.our_turn()
    }

    /// Bring the game up to date with a new picture.
    pub fn sync(&mut self, px: &Pixels, geom: &BoardGeometry) -> Result<Synced, String> {
        let f = features(px, geom);
        let Some(scores) = diff_scores(&self.last, px, geom) else {
            return Err("the picture changed size, so I lost track of the game".into());
        };
        if quiet(&scores) {
            self.game.refresh(f);
            self.last = px.clone();
            return Ok(Synced::Same);
        }
        // a move forward is tried first: a take back is a change that no legal move explains
        if let Some(id) = identify(&self.game.board, &scores) {
            let n = id.moves.len();
            for (i, m) in id.moves.iter().enumerate() {
                self.game
                    .push(m, if i + 1 == n { f.clone() } else { Vec::new() });
            }
            self.last = px.clone();
            return Ok(Synced::Played(id.moves));
        }
        match self.game.match_screen(&f) {
            Some(0) => {
                self.game.refresh(f);
                self.last = px.clone();
                Ok(Synced::Same)
            }
            Some(n) => {
                self.game.rewind(n);
                self.game.refresh(f);
                self.last = px.clone();
                Ok(Synced::TookBack(n))
            }
            None => Err("I lost track of the game".into()),
        }
    }

    /// The picture after the user's move `m` was made by dragging. `Some(replies)` when the
    /// picture shows `m` (and any moves the opponent already made after it); the game is
    /// advanced. `None` when it does not, and nothing changes.
    pub fn confirm(&mut self, m: &Move, after: &Pixels, geom: &BoardGeometry) -> Option<Vec<Move>> {
        let scores = diff_scores(&self.last, after, geom)?;
        let f = features(after, geom);
        if shows_move(&self.game.board, m, &scores) {
            self.game.push(m, f);
            self.last = after.clone();
            return Some(Vec::new());
        }
        let id = identify(&self.game.board, &scores)?;
        if id.moves.first() != Some(m) {
            return None;
        }
        let n = id.moves.len();
        for (i, mv) in id.moves.iter().enumerate() {
            self.game
                .push(mv, if i + 1 == n { f.clone() } else { Vec::new() });
        }
        self.last = after.clone();
        Some(id.moves[1..].to_vec())
    }

    /// Take `m` as made without looking (verification is off): the game advances and `after` is
    /// the picture to compare the next one with.
    pub fn assume(&mut self, m: &Move, after: &Pixels, geom: &BoardGeometry) {
        self.game.push(m, features(after, geom));
        self.last = after.clone();
    }

    /// The picture while waiting for the opponent: the move they made, with a sentence that
    /// says it, when the squares that changed fit one legal move. The game is advanced.
    pub fn reply(&mut self, px: &Pixels, geom: &BoardGeometry) -> Option<(Move, String)> {
        let scores = diff_scores(&self.last, px, geom)?;
        let id = identify(&self.game.board, &scores)?;
        if id.moves.len() != 1 {
            return None;
        }
        let m = id.moves[0];
        let said = describe(&self.game.board, &m);
        self.game.push(&m, features(px, geom));
        self.last = px.clone();
        Some((m, said))
    }

    /// Say a move that was found by [`Session::sync`] or [`Session::confirm`] as `board` had it
    /// before the move. For messages.
    pub fn say(board: &Board, m: &Move) -> String {
        describe(board, m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::{parse_sq, Board};
    use crate::grid::{BoardGeometry, Orientation, Rect};
    use crate::synth;

    fn geom() -> BoardGeometry {
        BoardGeometry::new(
            Rect::new(40.0, 30.0, 480.0, 480.0),
            Orientation::WhiteBottom,
        )
    }

    fn pic(b: &Board, hi: &[u8]) -> Pixels {
        synth::render(b, &geom(), 640, 560, hi)
    }

    fn mv(s: &str) -> Move {
        Move::parse(s).unwrap()
    }

    fn after(b: &Board, ms: &[&str]) -> Board {
        ms.iter().fold(b.clone(), |b, m| b.apply(&mv(m)))
    }

    #[test]
    fn a_game_starts_only_from_the_starting_position() {
        let start = Board::startpos();
        assert!(Session::start(&pic(&start, &[]), &geom(), Color::White).is_ok());
        let mid = after(&start, &["e2e4", "e7e5"]);
        assert!(Session::start(&pic(&mid, &[]), &geom(), Color::White).is_err());
    }

    #[test]
    fn our_move_is_confirmed_when_the_picture_shows_it_and_refused_when_not() {
        let start = Board::startpos();
        let mut s = Session::start(&pic(&start, &[]), &geom(), Color::White).unwrap();
        let m = mv("e2e4");
        // nothing moved: not confirmed, game unchanged
        assert_eq!(s.confirm(&m, &pic(&start, &[]), &geom()), None);
        assert_eq!(s.game.plies(), 0);
        // only the piece selected (highlight on e2): not confirmed
        let sel = pic(&start, &[parse_sq("e2").unwrap()]);
        assert_eq!(s.confirm(&m, &sel, &geom()), None);
        let b1 = after(&start, &["e2e4"]);
        let hi = [parse_sq("e2").unwrap(), parse_sq("e4").unwrap()];
        assert_eq!(s.confirm(&m, &pic(&b1, &hi), &geom()), Some(vec![]));
        assert_eq!(s.game.plies(), 1);
        assert!(!s.our_turn());
    }

    #[test]
    fn a_reply_is_read_from_the_picture() {
        let start = Board::startpos();
        let mut s = Session::start(&pic(&start, &[]), &geom(), Color::White).unwrap();
        let b1 = after(&start, &["e2e4"]);
        s.confirm(&mv("e2e4"), &pic(&b1, &[]), &geom()).unwrap();
        assert_eq!(s.reply(&pic(&b1, &[]), &geom()), None);
        let b2 = after(&start, &["e2e4", "g8f6"]);
        let (m, said) = s.reply(&pic(&b2, &[]), &geom()).unwrap();
        assert_eq!(m, mv("g8f6"));
        assert!(said.contains("knight"), "{said}");
        assert!(s.our_turn());
    }

    #[test]
    fn a_picture_that_jumped_over_the_reply_is_confirmed_with_it() {
        let start = Board::startpos();
        let mut s = Session::start(&pic(&start, &[]), &geom(), Color::White).unwrap();
        let b2 = after(&start, &["e2e4", "e7e5"]);
        let got = s.confirm(&mv("e2e4"), &pic(&b2, &[]), &geom());
        assert_eq!(got, Some(vec![mv("e7e5")]));
        assert_eq!(s.game.plies(), 2);
    }

    #[test]
    fn sync_follows_the_opponent_and_a_take_back() {
        let start = Board::startpos();
        let mut s = Session::start(&pic(&start, &[]), &geom(), Color::Black).unwrap();
        assert!(!s.our_turn());
        let b1 = after(&start, &["d2d4"]);
        assert_eq!(
            s.sync(&pic(&b1, &[]), &geom()),
            Ok(Synced::Played(vec![mv("d2d4")]))
        );
        assert!(s.our_turn());
        assert_eq!(s.sync(&pic(&b1, &[]), &geom()), Ok(Synced::Same));
        // the user takes the move back on the site
        assert_eq!(s.sync(&pic(&start, &[]), &geom()), Ok(Synced::TookBack(1)));
        assert_eq!(s.game.plies(), 0);
    }

    #[test]
    fn an_unrelated_picture_loses_the_game() {
        let start = Board::startpos();
        let mut s = Session::start(&pic(&start, &[]), &geom(), Color::White).unwrap();
        let weird = Board::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        assert!(s.sync(&pic(&weird, &[]), &geom()).is_err());
    }

    #[test]
    fn the_share_of_changed_pixels_tells_a_slider_move_from_nothing() {
        let a = Pixels::solid(640, 480, [10, 10, 10]);
        let mut b = a.clone();
        assert_eq!(a.changed_share(&b, 20), 0.0);
        b.fill(Rect::new(100.0, 100.0, 60.0, 30.0), [250, 250, 250]);
        let share = a.changed_share(&b, 20);
        assert!(share > 0.003 && share < 0.1, "{share}");
        assert_eq!(a.changed_share(&Pixels::solid(10, 10, [0; 3]), 20), 1.0);
    }
}

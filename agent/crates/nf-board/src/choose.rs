//! Picking the move for a spoken command. The user says "move the pawn forward" or "play a
//! random move": the legal moves that fit the words are ranked by a small, explainable score
//! (material won, pieces left hanging, the centre, development, castling, a few opening
//! preferences) and the best is played, with a sentence that says which move it was.

use crate::chess::{file_of, rank_of, sq, sq_name, Board, Color, Kind, Move, Sq};
use crate::command::{Command, Side, Spec};

/// A move and how to say it.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The move to make.
    pub mv: Move,
    /// "pawn e2 to e4", for the report and for speech.
    pub said: String,
    /// How many moves fitted the words before the best was taken.
    pub options: usize,
}

/// A tiny deterministic random source (xorshift), so tests and replays are repeatable.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// A source from a seed (0 is changed to a fixed value).
    pub fn new(seed: u64) -> Rng {
        Rng(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    /// The next number.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A number below `n` (`n` above zero).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
}

fn kind_at(board: &Board, s: Sq) -> Kind {
    board.at(s).map_or(Kind::Pawn, |p| p.kind)
}

fn is_capture(board: &Board, m: &Move) -> bool {
    board.at(m.to).is_some()
        || (kind_at(board, m.from) == Kind::Pawn && board.ep_square() == Some(m.to))
}

fn is_castle(board: &Board, m: &Move) -> bool {
    kind_at(board, m.from) == Kind::King && file_of(m.from).abs_diff(file_of(m.to)) == 2
}

/// Steps ahead for a move that keeps the file and goes towards the other side, else `None`.
fn steps_ahead(board: &Board, m: &Move) -> Option<u8> {
    if file_of(m.from) != file_of(m.to) {
        return None;
    }
    let (a, b) = (rank_of(m.from), rank_of(m.to));
    match board.side {
        Color::White if b > a => Some(b - a),
        Color::Black if a > b => Some(a - b),
        _ => None,
    }
}

/// How good a move looks, in hundredths of a pawn. Not a chess engine: one move of lookahead for
/// safety, plus habits that make an opening look sensible.
pub fn score(board: &Board, m: &Move) -> i32 {
    let me = board.side;
    let foe = me.other();
    let Some(p) = board.at(m.from) else {
        return -10_000;
    };
    let after = board.apply(m);
    let mut s = 0;
    // material
    let taken =
        if board.ep_square() == Some(m.to) && p.kind == Kind::Pawn && board.at(m.to).is_none() {
            Some(Kind::Pawn)
        } else {
            board.at(m.to).map(|c| c.kind)
        };
    if let Some(k) = taken {
        s += k.value();
    }
    if m.promo.is_some() {
        s += 800;
    }
    // safety of the square it lands on
    let landing = after.at(m.to).map_or(p.kind, |x| x.kind);
    let attackers = after.attacker_kinds(m.to, foe);
    if !attackers.is_empty() {
        let cheapest = attackers.iter().map(|k| k.value()).min().unwrap_or(0);
        let defended = after.attackers(m.to, me) > 0;
        if !defended {
            s -= landing.value();
        } else if cheapest < landing.value() {
            s -= landing.value() - cheapest;
        }
    }
    // leaving a square under attack is worth something
    if board.attacked(m.from, foe) && attackers.is_empty() {
        s += p.kind.value() / 2;
    }
    // the centre
    let (f, r) = (file_of(m.to), rank_of(m.to));
    if (3..=4).contains(&f) && (3..=4).contains(&r) {
        s += 30;
    } else if (2..=5).contains(&f) && (2..=5).contains(&r) {
        s += 12;
    }
    // development and habits
    let home = if me == Color::White { 0 } else { 7 };
    let early = board.fullmove <= 8;
    match p.kind {
        Kind::Knight | Kind::Bishop if rank_of(m.from) == home => s += 25,
        Kind::Queen if early => s -= 20,
        Kind::Rook if early => s -= 10,
        Kind::King if early && !is_castle(board, m) => s -= 30,
        Kind::Pawn if (2..=5).contains(&file_of(m.from)) && early => s += 8,
        _ => {}
    }
    if is_castle(board, m) {
        s += 40;
    }
    // the first moves of a game
    if board.fullmove == 1 {
        let book: &[&str] = if me == Color::White {
            &["e2e4", "d2d4", "g1f3", "c2c4"]
        } else {
            &["e7e5", "d7d5", "g8f6", "c7c5", "e7e6", "c7c6"]
        };
        if let Some(i) = book.iter().position(|b| *b == m.uci()) {
            s += 60 - 6 * i as i32;
        }
    }
    if after.in_check() {
        s += 20;
        if after.legal_moves().is_empty() {
            s += 10_000;
        }
    } else if after.legal_moves().is_empty() {
        s -= 5_000; // stalemate
    }
    s
}

/// A move that does not leave a piece hanging for nothing.
fn is_safe(board: &Board, m: &Move) -> bool {
    let Some(p) = board.at(m.from) else {
        return false;
    };
    let after = board.apply(m);
    let foe = board.side.other();
    let landing = after.at(m.to).map_or(p.kind, |x| x.kind);
    let attackers = after.attacker_kinds(m.to, foe);
    if attackers.is_empty() {
        return true;
    }
    let cheapest = attackers.iter().map(|k| k.value()).min().unwrap_or(0);
    let gain = board.at(m.to).map_or(0, |c| c.kind.value());
    after.attackers(m.to, board.side) > 0 && cheapest >= landing.value() || gain >= landing.value()
}

/// "pawn e2 to e4", with what it takes or does.
pub fn describe(board: &Board, m: &Move) -> String {
    let p = kind_at(board, m.from);
    if is_castle(board, m) {
        let side = if file_of(m.to) == 6 {
            "kingside"
        } else {
            "queenside"
        };
        return format!("castle {side} ({} to {})", sq_name(m.from), sq_name(m.to));
    }
    let mut out = format!("{} {} to {}", p.name(), sq_name(m.from), sq_name(m.to));
    if let Some(c) = board.at(m.to) {
        out.push_str(&format!(", taking the {}", c.kind.name()));
    } else if p == Kind::Pawn && board.ep_square() == Some(m.to) {
        out.push_str(", taking en passant");
    }
    if let Some(k) = m.promo {
        out.push_str(&format!(", promoting to a {}", k.name()));
    }
    out
}

fn best(board: &Board, moves: &[Move], rng: &mut Rng) -> Move {
    let mut ranked: Vec<(i32, Move)> = moves.iter().map(|m| (score(board, m), *m)).collect();
    // ties and near ties are broken by the random source, so repeating a command varies a little
    for r in ranked.iter_mut() {
        r.0 = r.0 * 4 + rng.below(8) as i32;
    }
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    ranked[0].1
}

fn done(board: &Board, mv: Move, options: usize, lead: &str) -> Choice {
    Choice {
        said: format!("{lead}{}", describe(board, &mv)),
        mv,
        options,
    }
}

fn pieces_word(k: Option<Kind>) -> String {
    k.map_or("piece".to_string(), |k| k.name().to_string())
}

/// Choose the move for a command. `Err` is the sentence that tells why there is none.
pub fn choose(board: &Board, cmd: &Command, rng: &mut Rng) -> Result<Choice, String> {
    let legal = board.legal_moves();
    if legal.is_empty() {
        return Err("There are no legal moves: the game is over.".into());
    }
    match cmd {
        Command::Start | Command::Undo => Err("That is not a move.".into()),
        Command::FirstMove | Command::AnyMove => {
            let m = best(board, &legal, rng);
            Ok(done(board, m, legal.len(), "I will play "))
        }
        Command::Random => {
            let safe: Vec<Move> = legal
                .iter()
                .copied()
                .filter(|m| is_safe(board, m))
                .collect();
            let pool = if safe.is_empty() { &legal } else { &safe };
            let m = pool[rng.below(pool.len())];
            Ok(done(board, m, pool.len(), "A random move: "))
        }
        Command::Castle(side) => {
            let rank = if board.side == Color::White { 0 } else { 7 };
            let try_side = |s: Side| {
                let to = sq(if s == Side::King { 6 } else { 2 }, rank);
                legal
                    .iter()
                    .copied()
                    .find(|m| m.from == sq(4, rank) && m.to == to && is_castle(board, m))
            };
            let m = match side {
                Some(s) => try_side(*s),
                None => try_side(Side::King).or_else(|| try_side(Side::Queen)),
            };
            m.map(|m| done(board, m, 1, "I will "))
                .ok_or_else(|| match side {
                    Some(Side::King) => "I cannot castle kingside now.".to_string(),
                    Some(Side::Queen) => "I cannot castle queenside now.".to_string(),
                    None => "I cannot castle now: the king has moved, a piece is in the way or the squares are attacked.".to_string(),
                })
        }
        Command::Move(spec) => choose_move(board, spec, &legal, rng),
    }
}

fn choose_move(
    board: &Board,
    spec: &Spec,
    legal: &[Move],
    rng: &mut Rng,
) -> Result<Choice, String> {
    let mut piece = spec.piece;
    // "move it forward" and "go forward" name no piece: a pawn
    if piece.is_none() && spec.forward.is_some() && spec.from.is_none() && spec.at.is_none() {
        piece = Some(Kind::Pawn);
    }
    let mut pool: Vec<Move> = legal.to_vec();
    // a start square said, or one square said that holds one of our pieces
    let from = spec.from.or_else(|| {
        spec.at
            .filter(|s| board.at(*s).is_some_and(|p| p.color == board.side))
    });
    let to = spec.to.or_else(|| spec.at.filter(|_| from != spec.at));
    if let Some(f) = from {
        match board.at(f) {
            None => return Err(format!("There is no piece on {}.", sq_name(f))),
            Some(p) if p.color != board.side => {
                return Err(format!(
                    "The {} on {} is not yours to move.",
                    p.kind.name(),
                    sq_name(f)
                ))
            }
            Some(p) => {
                if piece.is_some_and(|k| k != p.kind) {
                    return Err(format!(
                        "The piece on {} is a {}, not a {}.",
                        sq_name(f),
                        p.kind.name(),
                        pieces_word(piece)
                    ));
                }
                piece = Some(p.kind);
            }
        }
        pool.retain(|m| m.from == f);
    }
    if let Some(k) = piece {
        pool.retain(|m| kind_at(board, m.from) == k);
    }
    if let Some(file) = spec.file {
        pool.retain(|m| file_of(m.from) == file);
    }
    // Black sees the a file at the right.
    if let Some(right) = spec.right {
        let files = pool.iter().map(|m| file_of(m.from));
        let end = if right == (board.side == Color::White) {
            files.max()
        } else {
            files.min()
        };
        pool.retain(|m| Some(file_of(m.from)) == end);
    }
    if let Some(t) = to {
        pool.retain(|m| m.to == t);
    }
    if let Some(n) = spec.forward {
        pool.retain(|m| {
            !is_capture(board, m) && steps_ahead(board, m).is_some_and(|k| n == 0 || k == n)
        });
    }
    if spec.capture {
        pool.retain(|m| is_capture(board, m));
    }
    if pool.is_empty() {
        let what = pieces_word(piece);
        let msg = match (from, to, spec.forward) {
            (Some(f), Some(t), _) => {
                format!("The {what} on {} cannot go to {}.", sq_name(f), sq_name(t))
            }
            (_, Some(t), _) => format!("No {what} of yours can go to {}.", sq_name(t)),
            (Some(f), None, Some(_)) => format!("The {what} on {} cannot go forward.", sq_name(f)),
            (Some(f), None, None) => format!("The {what} on {} has no legal move.", sq_name(f)),
            (None, None, Some(_)) => format!("None of your {what}s can go forward."),
            _ if spec.capture => format!("Your {what} cannot capture anything now."),
            _ => format!("Your {what} has no legal move right now."),
        };
        return Err(msg);
    }
    // promotions: the same squares four times, the queen is the one
    pool.retain(|m| m.promo.is_none() || m.promo == Some(Kind::Queen));
    let options = pool.len();
    let m = best(board, &pool, rng);
    let lead = if options > 1 {
        format!("Of {options} {} moves I picked ", pieces_word(piece))
    } else {
        String::new()
    };
    Ok(done(board, m, options, &lead))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::parse_sq;
    use crate::command::parse_command;

    fn pick(fen: &str, text: &str) -> Result<Choice, String> {
        let b = Board::from_fen(fen).unwrap();
        let cmd = parse_command(text).unwrap_or_else(|| panic!("{text:?} is not a command"));
        choose(&b, &cmd, &mut Rng::new(7))
    }

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn the_first_move_is_a_centre_pawn_or_a_developing_knight() {
        for seed in 1..20 {
            let c = choose(&Board::startpos(), &Command::FirstMove, &mut Rng::new(seed)).unwrap();
            assert!(
                ["e2e4", "d2d4", "g1f3", "c2c4"].contains(&c.mv.uci().as_str()),
                "{}",
                c.mv
            );
        }
    }

    #[test]
    fn a_pawn_forward_prefers_the_centre_and_says_which() {
        let c = pick(START, "move the pawn forward").unwrap();
        assert!(["e2e4", "d2d4"].contains(&c.mv.uci().as_str()), "{}", c.mv);
        assert_eq!(c.options, 16);
        assert!(
            c.said.starts_with("Of 16 pawn moves I picked pawn"),
            "{}",
            c.said
        );
        let c = pick(START, "move the king's pawn two steps").unwrap();
        assert_eq!(c.mv.uci(), "e2e4");
        let c = pick(START, "move the d pawn forward").unwrap();
        assert!(c.mv.uci().starts_with("d2"));
    }

    #[test]
    fn a_piece_on_a_side_is_the_outermost() {
        let t = "select the pawn on the right and move it one step forward";
        assert_eq!(pick(START, t).unwrap().mv.uci(), "h2h3");
        assert_eq!(
            pick(&START.replace(" w ", " b "), t).unwrap().mv.uci(),
            "a7a6"
        );
        assert_eq!(
            pick(START, "move the knight on the left").unwrap().mv.from,
            parse_sq("b1").unwrap()
        );
    }

    #[test]
    fn named_moves_are_made_as_said() {
        assert_eq!(pick(START, "move pawn e2 to e4").unwrap().mv.uci(), "e2e4");
        assert_eq!(pick(START, "knight to f3").unwrap().mv.uci(), "g1f3");
        assert_eq!(pick(START, "horse to c3").unwrap().mv.uci(), "b1c3");
        assert_eq!(
            pick(START, "move pawn e2").unwrap().mv.from,
            parse_sq("e2").unwrap()
        );
        assert_eq!(pick(START, "play e4").unwrap().mv.uci(), "e2e4");
        let c = pick(START, "move the horse").unwrap();
        assert!(["g1f3", "b1c3", "g1h3", "b1a3"].contains(&c.mv.uci().as_str()));
        assert!(c.said.contains("knight"), "{}", c.said);
    }

    #[test]
    fn impossible_requests_say_why() {
        let e = pick(START, "move the rook").unwrap_err();
        assert_eq!(e, "Your rook has no legal move right now.");
        let e = pick(START, "move pawn e2 to e5").unwrap_err();
        assert_eq!(e, "The pawn on e2 cannot go to e5.");
        let e = pick(START, "move pawn e5 to e6").unwrap_err();
        assert_eq!(e, "There is no piece on e5.");
        let e = pick(START, "move pawn e7 to e5").unwrap_err();
        assert_eq!(e, "The pawn on e7 is not yours to move.");
        let e = pick(START, "move the knight e2 to e4").unwrap_err();
        assert_eq!(e, "The piece on e2 is a pawn, not a knight.");
        let e = pick(START, "castle").unwrap_err();
        assert!(e.starts_with("I cannot castle now"), "{e}");
        let e = pick(START, "capture with the pawn").unwrap_err();
        assert_eq!(e, "Your pawn cannot capture anything now.");
    }

    #[test]
    fn a_rook_move_is_found_when_the_rook_can_move() {
        let fen = "rnbqkbnr/pppppppp/8/8/7P/8/PPPPPPP1/RNBQKBNR w KQkq - 0 1";
        let c = pick(fen, "move the rook").unwrap();
        assert!(["h1h2", "h1h3"].contains(&c.mv.uci().as_str()), "{}", c.mv);
        assert!(c.said.contains("rook h1"), "{}", c.said);
    }

    #[test]
    fn castling_picks_the_side_that_is_possible() {
        let fen = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w KQkq - 0 1";
        assert_eq!(pick(fen, "castle").unwrap().mv.uci(), "e1g1");
        assert_eq!(pick(fen, "castle queenside").unwrap().mv.uci(), "e1c1");
        let only_long = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3KB1R w KQkq - 0 1";
        assert_eq!(pick(only_long, "castle").unwrap().mv.uci(), "e1c1");
        assert_eq!(
            pick(only_long, "castle kingside").unwrap_err(),
            "I cannot castle kingside now."
        );
        let c = pick(fen, "castle").unwrap();
        assert!(c.said.contains("castle kingside"), "{}", c.said);
    }

    #[test]
    fn a_free_piece_is_taken_and_a_hanging_one_is_not_offered() {
        // the black queen on d5 hangs to the pawn on e4
        let fen = "4k3/8/8/3q4/4P3/8/8/4K3 w - - 0 1";
        let c = choose(
            &Board::from_fen(fen).unwrap(),
            &Command::AnyMove,
            &mut Rng::new(3),
        )
        .unwrap();
        assert_eq!(c.mv.uci(), "e4d5");
        // a random move never walks the queen into the pawn when other moves exist
        let fen = "4k3/8/8/3p4/8/8/8/3QK3 w - - 0 1";
        let b = Board::from_fen(fen).unwrap();
        for seed in 1..40 {
            let c = choose(&b, &Command::Random, &mut Rng::new(seed)).unwrap();
            let after = b.apply(&c.mv);
            let k = after.at(c.mv.to).unwrap().kind;
            assert!(
                !(k == Kind::Queen
                    && after.attacked(c.mv.to, Color::Black)
                    && !after.attacked(c.mv.to, Color::White)),
                "{}",
                c.said
            );
        }
    }

    #[test]
    fn a_random_move_is_legal_and_varies_with_the_seed() {
        let b = Board::startpos();
        let mut seen = std::collections::HashSet::new();
        for seed in 1..60 {
            let c = choose(&b, &Command::Random, &mut Rng::new(seed)).unwrap();
            assert!(b.is_legal(&c.mv));
            assert!(c.said.starts_with("A random move: "), "{}", c.said);
            seen.insert(c.mv.uci());
        }
        assert!(seen.len() >= 6, "{seen:?}");
    }

    #[test]
    fn mate_in_one_is_found_and_a_finished_game_has_no_move() {
        let fen = "6k1/5ppp/8/8/8/8/8/R3K3 w - - 0 1";
        let c = choose(
            &Board::from_fen(fen).unwrap(),
            &Command::AnyMove,
            &mut Rng::new(5),
        )
        .unwrap();
        assert_eq!(c.mv.uci(), "a1a8");
        let mate = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3";
        let e = choose(
            &Board::from_fen(mate).unwrap(),
            &Command::AnyMove,
            &mut Rng::new(5),
        )
        .unwrap_err();
        assert!(e.contains("game is over"), "{e}");
    }

    #[test]
    fn promotion_is_a_queen() {
        let fen = "8/P7/8/8/8/8/8/k6K w - - 0 1";
        let c = pick(fen, "move the pawn forward").unwrap();
        assert_eq!(c.mv.uci(), "a7a8q");
        assert!(c.said.contains("promoting to a queen"), "{}", c.said);
    }

    #[test]
    fn black_can_be_the_user() {
        let fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        let c = pick(fen, "move the pawn forward").unwrap();
        assert!(
            ["e7e5", "d7d5", "c7c5"].contains(&c.mv.uci().as_str()),
            "{}",
            c.mv
        );
    }
}

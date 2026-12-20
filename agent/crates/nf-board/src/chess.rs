//! Chess rules: a mailbox board, legal move generation, FEN and move application.
//!
//! Written for this crate instead of using `shakmaty` (GPL-3.0, which does not fit the Apache-2.0
//! workspace licence) or `chess` (MIT but unmaintained since 2021 and built on the deprecated
//! `failure` crate). The generator is checked by perft counts of the standard test positions.

use std::fmt;

/// A side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    /// White moves first.
    White,
    /// Black.
    Black,
}

impl Color {
    /// The other side.
    pub fn other(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }

    /// `white` or `black`.
    pub fn name(self) -> &'static str {
        match self {
            Color::White => "white",
            Color::Black => "black",
        }
    }
}

/// A kind of piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Pawn.
    Pawn,
    /// Knight (the "horse").
    Knight,
    /// Bishop.
    Bishop,
    /// Rook.
    Rook,
    /// Queen.
    Queen,
    /// King.
    King,
}

impl Kind {
    /// Lower case English name.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Pawn => "pawn",
            Kind::Knight => "knight",
            Kind::Bishop => "bishop",
            Kind::Rook => "rook",
            Kind::Queen => "queen",
            Kind::King => "king",
        }
    }

    /// Material value in pawns.
    pub fn value(self) -> i32 {
        match self {
            Kind::Pawn => 100,
            Kind::Knight => 320,
            Kind::Bishop => 330,
            Kind::Rook => 500,
            Kind::Queen => 900,
            Kind::King => 20_000,
        }
    }
}

/// A piece on a square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Piece {
    /// Owner.
    pub color: Color,
    /// Kind.
    pub kind: Kind,
}

/// A square, `rank * 8 + file`: a1 is 0, h1 is 7, a8 is 56, h8 is 63.
pub type Sq = u8;

/// Square of a file (0 for a) and rank (0 for 1).
pub fn sq(file: u8, rank: u8) -> Sq {
    rank * 8 + file
}

/// File of a square, 0 for a.
pub fn file_of(s: Sq) -> u8 {
    s % 8
}

/// Rank of a square, 0 for 1.
pub fn rank_of(s: Sq) -> u8 {
    s / 8
}

/// `e4` for a square.
pub fn sq_name(s: Sq) -> String {
    format!("{}{}", (b'a' + file_of(s)) as char, rank_of(s) + 1)
}

/// The square called `e4`, case insensitive.
pub fn parse_sq(t: &str) -> Option<Sq> {
    let b = t.trim().as_bytes();
    if b.len() != 2 {
        return None;
    }
    let f = b[0].to_ascii_lowercase();
    let r = b[1];
    ((b'a'..=b'h').contains(&f) && (b'1'..=b'8').contains(&r)).then(|| sq(f - b'a', r - b'1'))
}

/// A move. Promotion is a kind (queen when the mover does not say).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Move {
    /// Start square.
    pub from: Sq,
    /// End square (the king's end square for castling).
    pub to: Sq,
    /// Promotion piece.
    pub promo: Option<Kind>,
}

impl Move {
    /// A move without promotion.
    pub fn new(from: Sq, to: Sq) -> Move {
        Move {
            from,
            to,
            promo: None,
        }
    }

    /// `e2e4`, `e7e8q`.
    pub fn uci(&self) -> String {
        let p = match self.promo {
            Some(Kind::Queen) => "q",
            Some(Kind::Rook) => "r",
            Some(Kind::Bishop) => "b",
            Some(Kind::Knight) => "n",
            _ => "",
        };
        format!("{}{}{p}", sq_name(self.from), sq_name(self.to))
    }

    /// Parse `e2e4` or `e7e8q`.
    pub fn parse(s: &str) -> Option<Move> {
        let s = s.trim();
        if !(4..=5).contains(&s.len()) || !s.is_char_boundary(2) || !s.is_char_boundary(4) {
            return None;
        }
        let from = parse_sq(&s[..2])?;
        let to = parse_sq(&s[2..4])?;
        let promo = match s.get(4..) {
            None | Some("") => None,
            Some("q") => Some(Kind::Queen),
            Some("r") => Some(Kind::Rook),
            Some("b") => Some(Kind::Bishop),
            Some("n") => Some(Kind::Knight),
            _ => return None,
        };
        Some(Move { from, to, promo })
    }
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.uci())
    }
}

/// How a position stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The side to move has legal moves.
    Ongoing,
    /// The side to move is mated.
    Checkmate,
    /// The side to move has no move and is not in check.
    Stalemate,
}

/// A position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    squares: [Option<Piece>; 64],
    /// Side to move.
    pub side: Color,
    /// Castling rights: white king side, white queen side, black king side, black queen side.
    castling: [bool; 4],
    /// The square a pawn may be taken on en passant.
    ep: Option<Sq>,
    /// Plies since a capture or pawn move.
    pub halfmove: u32,
    /// Move number, starting at 1 and counting after black's move.
    pub fullmove: u32,
}

const KNIGHT: [(i8, i8); 8] = [
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
];
const KING: [(i8, i8); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
const DIAG: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
const LINE: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn step(s: Sq, df: i8, dr: i8) -> Option<Sq> {
    let f = file_of(s) as i8 + df;
    let r = rank_of(s) as i8 + dr;
    ((0..8).contains(&f) && (0..8).contains(&r)).then(|| sq(f as u8, r as u8))
}

impl Board {
    /// The standard starting position.
    pub fn startpos() -> Board {
        Board::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")
            .expect("the start position parses")
    }

    /// An empty board with white to move and no rights (for tests and set-ups).
    pub fn empty() -> Board {
        Board {
            squares: [None; 64],
            side: Color::White,
            castling: [false; 4],
            ep: None,
            halfmove: 0,
            fullmove: 1,
        }
    }

    /// The piece on a square.
    pub fn at(&self, s: Sq) -> Option<Piece> {
        self.squares[s as usize]
    }

    /// Put a piece on a square (set-ups only).
    pub fn set(&mut self, s: Sq, p: Option<Piece>) {
        self.squares[s as usize] = p;
    }

    /// The en passant square, when a pawn just moved two squares.
    pub fn ep_square(&self) -> Option<Sq> {
        self.ep
    }

    /// Parse a FEN string.
    pub fn from_fen(fen: &str) -> Option<Board> {
        let mut parts = fen.split_whitespace();
        let rows = parts.next()?;
        let mut b = Board::empty();
        let ranks: Vec<&str> = rows.split('/').collect();
        if ranks.len() != 8 {
            return None;
        }
        for (i, row) in ranks.iter().enumerate() {
            let rank = 7 - i as u8;
            let mut file = 0u8;
            for c in row.chars() {
                if let Some(n) = c.to_digit(10) {
                    file += n as u8;
                    continue;
                }
                let color = if c.is_ascii_uppercase() {
                    Color::White
                } else {
                    Color::Black
                };
                let kind = match c.to_ascii_lowercase() {
                    'p' => Kind::Pawn,
                    'n' => Kind::Knight,
                    'b' => Kind::Bishop,
                    'r' => Kind::Rook,
                    'q' => Kind::Queen,
                    'k' => Kind::King,
                    _ => return None,
                };
                if file > 7 {
                    return None;
                }
                b.squares[sq(file, rank) as usize] = Some(Piece { color, kind });
                file += 1;
            }
            if file != 8 {
                return None;
            }
        }
        b.side = match parts.next().unwrap_or("w") {
            "w" => Color::White,
            "b" => Color::Black,
            _ => return None,
        };
        let c = parts.next().unwrap_or("-");
        b.castling = [
            c.contains('K'),
            c.contains('Q'),
            c.contains('k'),
            c.contains('q'),
        ];
        b.ep = match parts.next().unwrap_or("-") {
            "-" => None,
            s => Some(parse_sq(s)?),
        };
        b.halfmove = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        b.fullmove = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
        Some(b)
    }

    /// The FEN string of the position.
    pub fn to_fen(&self) -> String {
        let mut out = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match self.at(sq(file, rank)) {
                    None => empty += 1,
                    Some(p) => {
                        if empty > 0 {
                            out.push_str(&empty.to_string());
                            empty = 0;
                        }
                        let c = match p.kind {
                            Kind::Pawn => 'p',
                            Kind::Knight => 'n',
                            Kind::Bishop => 'b',
                            Kind::Rook => 'r',
                            Kind::Queen => 'q',
                            Kind::King => 'k',
                        };
                        out.push(if p.color == Color::White {
                            c.to_ascii_uppercase()
                        } else {
                            c
                        });
                    }
                }
            }
            if empty > 0 {
                out.push_str(&empty.to_string());
            }
            if rank > 0 {
                out.push('/');
            }
        }
        let c: String = [('K', 0), ('Q', 1), ('k', 2), ('q', 3)]
            .iter()
            .filter(|(_, i)| self.castling[*i])
            .map(|(ch, _)| *ch)
            .collect();
        format!(
            "{out} {} {} {} {} {}",
            if self.side == Color::White { "w" } else { "b" },
            if c.is_empty() { "-" } else { &c },
            self.ep.map(sq_name).unwrap_or_else(|| "-".into()),
            self.halfmove,
            self.fullmove
        )
    }

    fn king_square(&self, color: Color) -> Option<Sq> {
        (0..64u8).find(|&s| {
            self.at(s)
                == Some(Piece {
                    color,
                    kind: Kind::King,
                })
        })
    }

    /// Whether `by` attacks the square.
    pub fn attacked(&self, target: Sq, by: Color) -> bool {
        self.attackers(target, by) > 0
    }

    /// How many pieces of `by` attack the square.
    pub fn attackers(&self, target: Sq, by: Color) -> usize {
        self.attacker_kinds(target, by).len()
    }

    /// The kinds of the pieces of `by` that attack the square.
    pub fn attacker_kinds(&self, target: Sq, by: Color) -> Vec<Kind> {
        let mut out = Vec::new();
        let is = |s: Option<Sq>, kind: Kind| {
            s.and_then(|s| self.at(s))
                .is_some_and(|p| p.color == by && p.kind == kind)
        };
        // pawns attack towards higher ranks for white
        let dr = if by == Color::White { -1 } else { 1 };
        for df in [-1, 1] {
            if is(step(target, df, dr), Kind::Pawn) {
                out.push(Kind::Pawn);
            }
        }
        for (df, dr) in KNIGHT {
            if is(step(target, df, dr), Kind::Knight) {
                out.push(Kind::Knight);
            }
        }
        for (df, dr) in KING {
            if is(step(target, df, dr), Kind::King) {
                out.push(Kind::King);
            }
        }
        for (dirs, kinds) in [
            (&DIAG, [Kind::Bishop, Kind::Queen]),
            (&LINE, [Kind::Rook, Kind::Queen]),
        ] {
            for &(df, dr) in dirs {
                let mut cur = target;
                while let Some(nx) = step(cur, df, dr) {
                    cur = nx;
                    if let Some(p) = self.at(cur) {
                        if p.color == by && kinds.contains(&p.kind) {
                            out.push(p.kind);
                        }
                        break;
                    }
                }
            }
        }
        out
    }

    /// Whether the side to move is in check.
    pub fn in_check(&self) -> bool {
        self.king_square(self.side)
            .is_some_and(|k| self.attacked(k, self.side.other()))
    }

    fn pseudo(&self, out: &mut Vec<Move>) {
        let me = self.side;
        for from in 0..64u8 {
            let Some(p) = self.at(from) else { continue };
            if p.color != me {
                continue;
            }
            match p.kind {
                Kind::Pawn => self.pawn_moves(from, out),
                Kind::Knight => self.leaper(from, &KNIGHT, out),
                Kind::King => {
                    self.leaper(from, &KING, out);
                    self.castles(from, out);
                }
                Kind::Bishop => self.slider(from, &DIAG, out),
                Kind::Rook => self.slider(from, &LINE, out),
                Kind::Queen => {
                    self.slider(from, &DIAG, out);
                    self.slider(from, &LINE, out);
                }
            }
        }
    }

    fn leaper(&self, from: Sq, dirs: &[(i8, i8)], out: &mut Vec<Move>) {
        for &(df, dr) in dirs {
            if let Some(to) = step(from, df, dr) {
                if self.at(to).is_none_or(|p| p.color != self.side) {
                    out.push(Move::new(from, to));
                }
            }
        }
    }

    fn slider(&self, from: Sq, dirs: &[(i8, i8)], out: &mut Vec<Move>) {
        for &(df, dr) in dirs {
            let mut cur = from;
            while let Some(to) = step(cur, df, dr) {
                cur = to;
                match self.at(to) {
                    None => out.push(Move::new(from, to)),
                    Some(p) => {
                        if p.color != self.side {
                            out.push(Move::new(from, to));
                        }
                        break;
                    }
                }
            }
        }
    }

    fn pawn_moves(&self, from: Sq, out: &mut Vec<Move>) {
        let dir: i8 = if self.side == Color::White { 1 } else { -1 };
        let start = if self.side == Color::White { 1 } else { 6 };
        let last = if self.side == Color::White { 7 } else { 0 };
        let push = |to: Sq, out: &mut Vec<Move>| {
            if rank_of(to) == last {
                for k in [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight] {
                    out.push(Move {
                        from,
                        to,
                        promo: Some(k),
                    });
                }
            } else {
                out.push(Move::new(from, to));
            }
        };
        if let Some(one) = step(from, 0, dir) {
            if self.at(one).is_none() {
                push(one, out);
                if rank_of(from) == start {
                    if let Some(two) = step(from, 0, 2 * dir) {
                        if self.at(two).is_none() {
                            out.push(Move::new(from, two));
                        }
                    }
                }
            }
        }
        for df in [-1, 1] {
            if let Some(to) = step(from, df, dir) {
                let enemy = self.at(to).is_some_and(|p| p.color != self.side);
                if enemy || self.ep == Some(to) {
                    push(to, out);
                }
            }
        }
    }

    fn castles(&self, from: Sq, out: &mut Vec<Move>) {
        let (rank, k, q) = match self.side {
            Color::White => (0, 0, 1),
            Color::Black => (7, 2, 3),
        };
        if from != sq(4, rank) || self.in_check() {
            return;
        }
        let foe = self.side.other();
        let free = |files: &[u8]| files.iter().all(|&f| self.at(sq(f, rank)).is_none());
        let safe = |files: &[u8]| files.iter().all(|&f| !self.attacked(sq(f, rank), foe));
        let rook = Some(Piece {
            color: self.side,
            kind: Kind::Rook,
        });
        if self.castling[k] && self.at(sq(7, rank)) == rook && free(&[5, 6]) && safe(&[5, 6]) {
            out.push(Move::new(from, sq(6, rank)));
        }
        if self.castling[q] && self.at(sq(0, rank)) == rook && free(&[1, 2, 3]) && safe(&[2, 3]) {
            out.push(Move::new(from, sq(2, rank)));
        }
    }

    /// Every legal move of the side to move.
    pub fn legal_moves(&self) -> Vec<Move> {
        let mut ps = Vec::with_capacity(48);
        self.pseudo(&mut ps);
        ps.into_iter()
            .filter(|m| {
                let after = self.apply_unchecked(m);
                after
                    .king_square(self.side)
                    .is_none_or(|k| !after.attacked(k, self.side.other()))
            })
            .collect()
    }

    /// Whether the move is legal here.
    pub fn is_legal(&self, m: &Move) -> bool {
        self.legal_moves().contains(m)
    }

    /// The legal move with these squares (a promotion is a queen when the kind is not given).
    pub fn find_move(&self, from: Sq, to: Sq, promo: Option<Kind>) -> Option<Move> {
        let legal = self.legal_moves();
        legal
            .iter()
            .find(|m| m.from == from && m.to == to && m.promo == promo)
            .or_else(|| {
                legal.iter().find(|m| {
                    m.from == from
                        && m.to == to
                        && (m.promo.is_none() || m.promo == Some(Kind::Queen))
                })
            })
            .copied()
    }

    /// The position after the move, which must be legal.
    pub fn apply(&self, m: &Move) -> Board {
        self.apply_unchecked(m)
    }

    fn apply_unchecked(&self, m: &Move) -> Board {
        let mut b = self.clone();
        let Some(p) = b.at(m.from) else { return b };
        let captured = b.at(m.to);
        b.squares[m.from as usize] = None;
        let mut placed = p;
        if let Some(k) = m.promo {
            placed.kind = k;
        }
        b.squares[m.to as usize] = Some(placed);
        // en passant capture
        if p.kind == Kind::Pawn && Some(m.to) == self.ep && captured.is_none() {
            let victim = sq(file_of(m.to), rank_of(m.from));
            b.squares[victim as usize] = None;
        }
        // castling moves the rook
        if p.kind == Kind::King && file_of(m.from).abs_diff(file_of(m.to)) == 2 {
            let rank = rank_of(m.from);
            let (rf, rt) = if file_of(m.to) == 6 { (7, 5) } else { (0, 3) };
            b.squares[sq(rt, rank) as usize] = b.squares[sq(rf, rank) as usize].take();
        }
        // rights
        let lose = |b: &mut Board, s: Sq| match s {
            0 => b.castling[1] = false,
            7 => b.castling[0] = false,
            56 => b.castling[3] = false,
            63 => b.castling[2] = false,
            _ => {}
        };
        lose(&mut b, m.from);
        lose(&mut b, m.to);
        if p.kind == Kind::King {
            let (a, c) = if p.color == Color::White {
                (0, 1)
            } else {
                (2, 3)
            };
            b.castling[a] = false;
            b.castling[c] = false;
        }
        b.ep = (p.kind == Kind::Pawn && rank_of(m.from).abs_diff(rank_of(m.to)) == 2)
            .then(|| sq(file_of(m.from), (rank_of(m.from) + rank_of(m.to)) / 2));
        b.halfmove = if p.kind == Kind::Pawn || captured.is_some() {
            0
        } else {
            self.halfmove + 1
        };
        if self.side == Color::Black {
            b.fullmove += 1;
        }
        b.side = self.side.other();
        b
    }

    /// Checkmate, stalemate or play goes on.
    pub fn status(&self) -> Status {
        if !self.legal_moves().is_empty() {
            Status::Ongoing
        } else if self.in_check() {
            Status::Checkmate
        } else {
            Status::Stalemate
        }
    }

    /// Number of leaf positions `depth` plies ahead.
    pub fn perft(&self, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        let moves = self.legal_moves();
        if depth == 1 {
            return moves.len() as u64;
        }
        moves.iter().map(|m| self.apply(m).perft(depth - 1)).sum()
    }

    /// Squares a move changes on the screen: start, end, the rook of a castle and the pawn taken
    /// en passant.
    pub fn touched(&self, m: &Move) -> Vec<Sq> {
        let mut v = vec![m.from, m.to];
        if let Some(p) = self.at(m.from) {
            if p.kind == Kind::King && file_of(m.from).abs_diff(file_of(m.to)) == 2 {
                let rank = rank_of(m.from);
                let (rf, rt) = if file_of(m.to) == 6 { (7, 5) } else { (0, 3) };
                v.push(sq(rf, rank));
                v.push(sq(rt, rank));
            }
            if p.kind == Kind::Pawn && Some(m.to) == self.ep && self.at(m.to).is_none() {
                v.push(sq(file_of(m.to), rank_of(m.from)));
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perft(fen: &str, counts: &[u64]) {
        let b = Board::from_fen(fen).unwrap();
        for (i, &n) in counts.iter().enumerate() {
            assert_eq!(b.perft(i as u32 + 1), n, "{fen} depth {}", i + 1);
        }
    }

    #[test]
    fn the_start_position_counts() {
        perft(
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            &[20, 400, 8902, 197_281],
        );
    }

    #[test]
    fn kiwipete_covers_castling_pins_and_en_passant() {
        perft(
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            &[48, 2039, 97_862],
        );
    }

    #[test]
    fn rook_endgame_covers_en_passant_and_discovered_checks() {
        perft(
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            &[14, 191, 2812, 43_238],
        );
    }

    #[test]
    fn promotions_and_checks_position() {
        perft(
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            &[6, 264, 9467],
        );
        perft(
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            &[44, 1486, 62_379],
        );
    }

    #[test]
    fn fen_round_trips() {
        for f in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1",
            "8/8/8/8/8/8/8/K6k w - - 12 40",
        ] {
            assert_eq!(Board::from_fen(f).unwrap().to_fen(), f);
        }
        assert!(Board::from_fen("nonsense").is_none());
        assert!(Board::from_fen("8/8/8/8/8/8/8 w - - 0 1").is_none());
        assert!(Board::from_fen("9/8/8/8/8/8/8/8 w - - 0 1").is_none());
    }

    #[test]
    fn moves_parse_and_print() {
        let m = Move::parse("e7e8q").unwrap();
        assert_eq!(
            (m.from, m.to, m.promo),
            (sq(4, 6), sq(4, 7), Some(Kind::Queen))
        );
        assert_eq!(m.uci(), "e7e8q");
        assert_eq!(Move::parse("e2e4").unwrap().to_string(), "e2e4");
        assert!(Move::parse("e2").is_none());
        assert!(Move::parse("e2e9").is_none());
        assert!(Move::parse("e7e8x").is_none());
        assert!(Move::parse("é2e4").is_none());
        assert_eq!(parse_sq("E4"), Some(sq(4, 3)));
        assert_eq!(sq_name(63), "h8");
    }

    #[test]
    fn castling_moves_the_rook_and_drops_the_rights() {
        let b = Board::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        let after = b.apply(&Move::parse("e1g1").unwrap());
        assert_eq!(after.at(sq(5, 0)).map(|p| p.kind), Some(Kind::Rook));
        assert_eq!(after.at(sq(7, 0)), None);
        assert!(after.to_fen().contains(" kq "), "{}", after.to_fen());
        let touched = b.touched(&Move::parse("e1c1").unwrap());
        for s in ["e1", "c1", "a1", "d1"] {
            assert!(touched.contains(&parse_sq(s).unwrap()), "{s}");
        }
    }

    #[test]
    fn castling_through_check_or_out_of_check_is_not_legal() {
        let through = Board::from_fen("4k3/8/8/8/8/8/5r2/R3K2R w KQ - 0 1").unwrap();
        assert!(!through.is_legal(&Move::parse("e1g1").unwrap()));
        assert!(through.is_legal(&Move::parse("e1c1").unwrap()));
        let out = Board::from_fen("4k3/8/8/8/8/8/4r3/R3K2R w KQ - 0 1").unwrap();
        assert!(out.in_check());
        assert!(!out.is_legal(&Move::parse("e1g1").unwrap()));
    }

    #[test]
    fn en_passant_removes_the_pawn_and_is_a_touched_square() {
        let b = Board::from_fen("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 2").unwrap();
        let m = Move::parse("e5d6").unwrap();
        assert!(b.is_legal(&m));
        assert!(b.touched(&m).contains(&parse_sq("d5").unwrap()));
        assert_eq!(b.apply(&m).at(parse_sq("d5").unwrap()), None);
    }

    #[test]
    fn promotion_defaults_to_a_queen() {
        let b = Board::from_fen("8/P7/8/8/8/8/8/k6K w - - 0 1").unwrap();
        let m = b.find_move(parse_sq("a7").unwrap(), parse_sq("a8").unwrap(), None);
        assert_eq!(m.unwrap().promo, Some(Kind::Queen));
        assert_eq!(b.legal_moves().len(), 4 + 3);
    }

    #[test]
    fn mate_and_stalemate() {
        let mate = Board::from_fen("rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3")
            .unwrap();
        assert_eq!(mate.status(), Status::Checkmate);
        let stale = Board::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        assert_eq!(stale.status(), Status::Stalemate);
        assert_eq!(Board::startpos().status(), Status::Ongoing);
    }
}

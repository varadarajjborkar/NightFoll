//! Spoken board commands: "move the pawn forward", "knight to f3", "castle", "play a random
//! move", "undo". Pure text in, a [`Command`] out. The speech engine writes what it hears, so the
//! parser accepts the common mishearings and the names used in Indian English ("horse",
//! "elephant", "camel", "soldier", "minister", "raja"). It never decides whether the request is
//! about a board; the caller does (the app in front is a chess game, or the words say so).

use crate::chess::{parse_sq, Kind, Sq};

/// The side of a castle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Short castling, the king goes to g.
    King,
    /// Long castling, the king goes to c.
    Queen,
}

/// A piece move as said. Every field is optional; the chooser fills the gaps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spec {
    /// The kind of piece named.
    pub piece: Option<Kind>,
    /// The start square said.
    pub from: Option<Sq>,
    /// The end square said.
    pub to: Option<Sq>,
    /// One square said without saying which end it is ("pawn e2", "knight f3").
    pub at: Option<Sq>,
    /// Straight ahead, with the number of squares when said (`Some(0)` is "forward").
    pub forward: Option<u8>,
    /// A file named ("the e pawn", "king's pawn").
    pub file: Option<u8>,
    /// "capture", "take the ...": the move must take a piece.
    pub capture: bool,
    /// "The pawn on the right": the outermost of its kind on that side, as its player sees it.
    pub right: Option<bool>,
}

/// What the user asked of the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Begin a new game.
    Start,
    /// "play the first move".
    FirstMove,
    /// "play a random move", "just start randomly".
    Random,
    /// "make a move", "your move": any sensible move.
    AnyMove,
    /// Take the last move back.
    Undo,
    /// Castle, on a side when said.
    Castle(Option<Side>),
    /// Move a piece.
    Move(Spec),
}

fn kind_word(w: &str) -> Option<Kind> {
    Some(match w {
        "pawn" | "pawns" | "pone" | "soldier" | "soldiers" => Kind::Pawn,
        "knight" | "knights" | "night" | "nights" | "horse" | "horses" | "horsey" => Kind::Knight,
        "bishop" | "bishops" | "camel" | "camels" => Kind::Bishop,
        "rook" | "rooks" | "elephant" | "elephants" | "rock" => Kind::Rook,
        "queen" | "queens" | "minister" | "vizier" | "wazir" | "vazir" => Kind::Queen,
        "king" | "kings" | "raja" => Kind::King,
        _ => return None,
    })
}

fn digit_word(w: &str) -> Option<u8> {
    Some(match w {
        "1" | "one" | "won" => 1,
        "2" | "two" | "to" | "too" => 2,
        "3" | "three" => 3,
        "4" | "four" | "for" => 4,
        "5" | "five" => 5,
        "6" | "six" => 6,
        "7" | "seven" => 7,
        "8" | "eight" | "ate" => 8,
        _ => return None,
    })
}

fn tokens(text: &str) -> Vec<String> {
    let cleaned: String = text
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    // "e2" stays one token, "e 2" and "e two" are joined later
    cleaned.split_whitespace().map(str::to_string).collect()
}

/// A square token at `i`: `e4`, or `e` followed by a digit or its word. Returns the square and
/// the tokens it used.
fn square_at(t: &[String], i: usize) -> Option<(Sq, usize)> {
    let w = t.get(i)?;
    if let Some(s) = parse_sq(w) {
        return Some((s, 1));
    }
    let letter = {
        let mut cs = w.chars();
        match (cs.next(), cs.next()) {
            (Some(c @ 'a'..='h'), None) => c,
            _ => return None,
        }
    };
    let n = t.get(i + 1).and_then(|n| {
        // "to" and "for" are digits only right after a lone file letter, which is rare enough
        // in a command to accept ("e to" is not said; "e two" is, and heard as "e to")
        digit_word(n)
    })?;
    // a lone article "a" followed by a number word is not a square ("a one square move")
    if letter == 'a'
        && !t
            .get(i + 1)
            .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    parse_sq(&format!("{letter}{n}")).map(|s| (s, 2))
}

const MOVE_VERBS: &[&str] = &[
    "move", "play", "push", "advance", "go", "put", "slide", "bring", "develop", "jump", "hop",
    "shift", "send", "run", "take", "capture", "attack", "step", "march", "drag", "carry",
];
const TO_WORDS: &[&str] = &[
    "to", "onto", "on", "at", "towards", "toward", "into", "2", "too",
];

/// Read a board command from what was said.
pub fn parse_command(text: &str) -> Option<Command> {
    let t = tokens(text);
    if t.is_empty() {
        return None;
    }
    let has = |w: &str| t.iter().any(|x| x == w);
    let has_any = |ws: &[&str]| ws.iter().any(|w| has(w));
    let joined = t.join(" ");
    let phrase = |p: &str| joined.contains(p);

    if has_any(&["undo", "unmove"])
        || phrase("take back")
        || phrase("take that back")
        || phrase("go back one move")
        || phrase("revert the move")
        || phrase("revert that move")
        || phrase("undo")
    {
        return Some(Command::Undo);
    }
    if phrase("first move") {
        return Some(Command::FirstMove);
    }
    if phrase("new game")
        || phrase("start the game")
        || phrase("start a game")
        || phrase("start game")
        || phrase("begin the game")
        || phrase("begin a game")
        || phrase("restart the game")
        || phrase("reset the board")
        || phrase("set up the board")
        || phrase("start over")
    {
        return Some(Command::Start);
    }
    if has_any(&["random", "randomly", "anything", "whatever"])
        && (has_any(MOVE_VERBS) || has_any(&["start", "pick", "choose", "any"]))
    {
        return Some(Command::Random);
    }
    if phrase("just start") || phrase("you start") || phrase("random move") {
        return Some(Command::Random);
    }
    // castling: the verb, not "the castle" meaning a rook
    let castle_verb = t.iter().enumerate().any(|(i, w)| {
        (w == "castle" || w == "castling" || w == "castles")
            && !(i > 0 && matches!(t[i - 1].as_str(), "the" | "a" | "my" | "that" | "this"))
    });
    if castle_verb {
        let side = if has_any(&["kingside", "short"]) || phrase("king side") {
            Some(Side::King)
        } else if has_any(&["queenside", "long"]) || phrase("queen side") {
            Some(Side::Queen)
        } else {
            None
        };
        return Some(Command::Castle(side));
    }

    // piece and squares
    let mut spec = Spec::default();
    let mut squares: Vec<(Sq, bool)> = Vec::new(); // square, preceded by a "to" word
    let mut i = 0;
    while i < t.len() {
        if let Some((s, used)) = square_at(&t, i) {
            let prev = i.checked_sub(1).map(|p| t[p].as_str());
            let to = prev.is_some_and(|p| TO_WORDS.contains(&p) && p != "2" && p != "too");
            squares.push((s, to));
            i += used;
            continue;
        }
        i += 1;
    }
    let is_piece_word = |w: &str| w == "castle" || w == "castles" || kind_word(w).is_some();
    for (i, w) in t.iter().enumerate() {
        // "king's pawn", "queen's knight": the possessive names a side of the board, the piece
        // is the next word ("king" and "queen" alone are the pieces)
        if matches!(w.as_str(), "king" | "kings" | "queen" | "queens")
            && t.get(i + 1).is_some_and(|n| {
                n != "side"
                    && is_piece_word(n)
                    && kind_word(n) != Some(Kind::King)
                    && kind_word(n) != Some(Kind::Queen)
            })
        {
            continue;
        }
        // "the castle" is a rook; "castle" alone was handled above
        let k = if w == "castle" || w == "castles" {
            Some(Kind::Rook)
        } else {
            kind_word(w)
        };
        let Some(k) = k else { continue };
        if spec.piece.is_none() {
            spec.piece = Some(k);
        }
        if k == Kind::Pawn && i > 0 {
            match t[i - 1].as_str() {
                "king" | "kings" => spec.file = Some(4),
                "queen" | "queens" => spec.file = Some(3),
                p if p.len() == 1 && ('b'..='h').contains(&p.chars().next().unwrap_or('a')) => {
                    spec.file = Some(p.as_bytes()[0] - b'a');
                }
                _ => {}
            }
        }
    }
    match squares.as_slice() {
        [] => {}
        [(s, true)] => spec.to = Some(*s),
        [(s, false)] => spec.at = Some(*s),
        [(a, _), (b, _), ..] => {
            spec.from = Some(*a);
            spec.to = Some(*b);
        }
    }
    let ahead = has_any(&["forward", "forwards", "ahead", "straight", "up", "front"])
        || phrase("one step")
        || phrase("one square")
        || phrase("two steps")
        || phrase("two squares")
        || phrase("1 step")
        || phrase("2 steps");
    if ahead {
        let steps =
            if phrase("two step") || phrase("2 step") || phrase("two square") || phrase("2 square")
            {
                2
            } else if phrase("one step")
                || phrase("1 step")
                || phrase("one square")
                || phrase("1 square")
            {
                1
            } else {
                0
            };
        spec.forward = Some(steps);
    }
    spec.capture =
        has("capture") || (phrase("take the") && spec.forward.is_none() && spec.piece.is_some());
    // "On the right", never "right now" or "all right".
    let side = |w: &str| {
        has(&format!("{w}most"))
            || t.windows(2)
                .any(|p| p[0] == "the" && p[1] == w || p[0] == w && p[1] == "side")
    };
    spec.right = match (side("left"), side("right")) {
        (true, false) => Some(false),
        (false, true) => Some(true),
        _ => None,
    };
    let verb = has_any(MOVE_VERBS);
    let something = spec.piece.is_some()
        || spec.from.is_some()
        || spec.to.is_some()
        || spec.at.is_some()
        || spec.forward.is_some();
    if (phrase("make a move")
        || phrase("play a move")
        || phrase("make any move")
        || phrase("play something")
        || phrase("move something")
        || phrase("play for me")
        || phrase("your move")
        || phrase("your turn")
        || phrase("next move")
        || phrase("make the move")
        || phrase("play the move"))
        && spec.piece.is_none()
        && spec.to.is_none()
        && spec.from.is_none()
    {
        return Some(Command::AnyMove);
    }
    let named =
        spec.piece.is_some() || spec.from.is_some() || spec.to.is_some() || spec.at.is_some();
    if something
        && (verb || named && (spec.to.is_some() || spec.from.is_some() || spec.forward.is_some()))
    {
        // "move it forward" and "go forward" name no piece: the chooser takes a pawn
        Some(Command::Move(spec))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::sq_name;

    fn mv(text: &str) -> Spec {
        match parse_command(text) {
            Some(Command::Move(s)) => s,
            other => panic!("{text:?} gave {other:?}"),
        }
    }

    // The demo of 26 December.
    #[test]
    fn a_piece_on_a_side() {
        let s = mv("could you please select the pawn uh on the right and move it one step forward");
        assert_eq!(
            (s.piece, s.right, s.forward),
            (Some(Kind::Pawn), Some(true), Some(1))
        );
        assert_eq!(mv("move the left side knight").right, Some(false));
        assert_eq!(mv("move the pawn forward right now").right, None);
    }

    #[test]
    fn the_demo_phrases() {
        assert_eq!(
            parse_command("play the first move"),
            Some(Command::FirstMove)
        );
        assert_eq!(
            parse_command("Play the first move in Chess."),
            Some(Command::FirstMove)
        );
        let s = mv("Take a pawn, move it forward.");
        assert_eq!((s.piece, s.forward), (Some(Kind::Pawn), Some(0)));
        let s = mv("Now could you take the selected pawn forward?");
        assert_eq!((s.piece, s.forward), (Some(Kind::Pawn), Some(0)));
        assert!(mv("move the horse").piece == Some(Kind::Knight));
        assert!(mv("move the rook").piece == Some(Kind::Rook));
    }

    #[test]
    fn named_squares_are_read_in_every_spelling() {
        let s = mv("move pawn e2 to e4");
        assert_eq!(s.from.map(sq_name).as_deref(), Some("e2"));
        assert_eq!(s.to.map(sq_name).as_deref(), Some("e4"));
        assert_eq!(s.piece, Some(Kind::Pawn));
        let s = mv("Move the pawn E 2 to E 4.");
        assert_eq!(
            (s.from.map(sq_name), s.to.map(sq_name)),
            (Some("e2".into()), Some("e4".into()))
        );
        let s = mv("knight to f3");
        assert_eq!(
            (s.piece, s.to.map(sq_name)),
            (Some(Kind::Knight), Some("f3".into()))
        );
        let s = mv("horse to f three");
        assert_eq!(
            (s.piece, s.to.map(sq_name)),
            (Some(Kind::Knight), Some("f3".into()))
        );
        let s = mv("move pawn e2");
        assert_eq!(
            (s.from, s.to, s.at.map(sq_name)),
            (None, None, Some("e2".into()))
        );
        let s = mv("e2 to e4");
        assert_eq!(s.from.map(sq_name).as_deref(), Some("e2"));
        let s = mv("play e4");
        assert_eq!(s.at.map(sq_name).as_deref(), Some("e4"));
        let s = mv("bishop f1 to c4");
        assert_eq!(
            (s.piece, s.from.map(sq_name), s.to.map(sq_name)),
            (Some(Kind::Bishop), Some("f1".into()), Some("c4".into()))
        );
    }

    #[test]
    fn indian_english_names_and_possessives() {
        assert_eq!(mv("move the elephant").piece, Some(Kind::Rook));
        assert_eq!(mv("move the camel").piece, Some(Kind::Bishop));
        assert_eq!(mv("move the soldier forward").piece, Some(Kind::Pawn));
        assert_eq!(mv("move the minister").piece, Some(Kind::Queen));
        let s = mv("move the king's pawn two steps");
        assert_eq!(
            (s.piece, s.file, s.forward),
            (Some(Kind::Pawn), Some(4), Some(2))
        );
        let s = mv("push the queen's pawn forward");
        assert_eq!((s.file, s.forward), (Some(3), Some(0)));
        let s = mv("move the e pawn forward");
        assert_eq!(s.file, Some(4));
        // "a pawn" is an article, not the a file
        assert_eq!(mv("move a pawn forward").file, None);
        assert_eq!(mv("move the castle").piece, Some(Kind::Rook));
    }

    #[test]
    fn castling_random_start_and_undo() {
        assert_eq!(parse_command("castle"), Some(Command::Castle(None)));
        assert_eq!(
            parse_command("castle kingside"),
            Some(Command::Castle(Some(Side::King)))
        );
        assert_eq!(
            parse_command("castle on the queen side"),
            Some(Command::Castle(Some(Side::Queen)))
        );
        assert_eq!(
            parse_command("castle long"),
            Some(Command::Castle(Some(Side::Queen)))
        );
        assert_eq!(parse_command("play a random move"), Some(Command::Random));
        assert_eq!(parse_command("just start randomly"), Some(Command::Random));
        assert_eq!(parse_command("make any move"), Some(Command::AnyMove));
        assert_eq!(parse_command("make a move"), Some(Command::AnyMove));
        assert_eq!(parse_command("your move"), Some(Command::AnyMove));
        assert_eq!(parse_command("start the game"), Some(Command::Start));
        assert_eq!(parse_command("start a new game"), Some(Command::Start));
        assert_eq!(parse_command("undo"), Some(Command::Undo));
        assert_eq!(parse_command("undo that move"), Some(Command::Undo));
        assert_eq!(parse_command("take that back"), Some(Command::Undo));
    }

    #[test]
    fn capture_is_flagged() {
        assert!(mv("capture with the knight").capture);
        assert!(!mv("move the knight").capture);
    }

    #[test]
    fn other_requests_are_not_board_commands() {
        for t in [
            "open Safari",
            "close the window",
            "what time is it",
            "scroll down",
            "turn the volume down",
            "go back",
            "play some music",
            "start the timer",
            "",
            "uh",
        ] {
            assert_eq!(parse_command(t), None, "{t:?}");
        }
    }
}

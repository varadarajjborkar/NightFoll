//! Board games for NightFoll, chess first.
//!
//! Pure logic with no I/O: a grid laid on the screen ([`grid`]), the rules of chess
//! ([`chess`]), spoken commands ([`command`]), the choice of a move ([`choose`]), what a
//! screenshot says about a board ([`vision`]) and following a game by diffing screenshots
//! ([`track`]). [`synth`] draws a board picture for tests and mock screens. The agent
//! (`nightfoll-agent`, `agent/board.rs`) does the capturing and the dragging. Design:
//! `docs/design/board-games.md`.

pub mod chess;
pub mod choose;
pub mod command;
pub mod grid;
pub mod locate;
pub mod named;
pub mod pixels;
pub mod session;
pub mod synth;
pub mod track;
pub mod vision;

pub use chess::{Board, Color, Kind, Move, Piece, Sq, Status};
pub use choose::{choose, describe, Choice, Rng};
pub use command::{parse_command, Command, Side, Spec};
pub use grid::{BoardGeometry, Grid, Orientation, Rect};
pub use pixels::Pixels;
pub use session::{Session, Synced};
pub use track::{identify, shows_move, Game, Identified};

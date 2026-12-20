//! Board games and "drag X to Y" through the agent against the mock executor. The mock screen is
//! a drawn chessboard that a small fake site updates when it gets a drag or clicks, so a move is
//! really confirmed (or not) by the screenshots. Nothing here touches the real machine.

use base64::Engine;
use nf_board::{Board, BoardGeometry, Move, Orientation, Pixels, Rect};
use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, MockConfig, MockExecutor, MockOpenAi, MockReply, MockScreen, MockState,
    MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// A 1000x1000 capture placed at (100, 50) on the screen, half a point per pixel, so a grounder
/// answer (gx, gy) is the pixel (gx, gy) and the screen point (100 + gx / 2, 50 + gy / 2).
const ORIGIN: (f64, f64) = (100.0, 50.0);
const SIDE: f64 = 480.0;
/// The board in pixels of the capture.
fn board_rect() -> Rect {
    Rect::new(150.0, 100.0, SIDE, SIDE)
}

fn geom() -> BoardGeometry {
    BoardGeometry::new(board_rect(), Orientation::WhiteBottom)
}

fn b64(p: &Pixels) -> String {
    base64::engine::general_purpose::STANDARD.encode(p.to_png())
}

fn screen_of(p: &Pixels) -> MockScreen {
    MockScreen {
        image_b64: b64(p),
        mime: "image/png".into(),
        width: p.w,
        height: p.h,
        origin_x: ORIGIN.0,
        origin_y: ORIGIN.1,
        screen_per_pixel: 0.5,
    }
}

fn draw(board: &Board) -> Pixels {
    nf_board::synth::render(board, &geom(), 1000, 1000, &[])
}

/// How the fake site takes input.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Moves on a drag only.
    Drag,
    /// Moves on click, click only (a drag is ignored).
    Clicks,
}

/// The fake game site: a position, a mode, a selected square and an opponent that answers a move
/// with the first legal move after two screenshots.
struct Site {
    board: Board,
    mode: Mode,
    selected: Option<u8>,
    reply_in: Option<u32>,
    reply: bool,
}

impl Site {
    fn square(x: f64, y: f64) -> Option<u8> {
        let p = ((x - ORIGIN.0) / 0.5, (y - ORIGIN.1) / 0.5);
        geom().square_at(p)
    }

    fn play(&mut self, from: u8, to: u8) -> Option<Pixels> {
        let m = self.board.legal_moves().into_iter().find(|m| {
            m.from == from && m.to == to && m.promo.is_none_or(|k| k == nf_board::Kind::Queen)
        })?;
        self.board = self.board.apply(&m);
        if self.reply {
            self.reply_in = Some(2);
        }
        Some(draw(&self.board))
    }
}

fn site_hook(site: &Arc<Mutex<Site>>) -> nf_testkit::ArgsHook {
    let site = site.clone();
    Arc::new(move |name: &str, args: &Value, st: &mut MockState| {
        let mut s = site.lock().unwrap();
        let num = |k: &str| args.get(k).and_then(Value::as_f64);
        let img = match name {
            "ui_drag" if s.mode == Mode::Drag => {
                let from = Site::square(num("from_x").unwrap(), num("from_y").unwrap());
                let to = Site::square(num("to_x").unwrap(), num("to_y").unwrap());
                match (from, to) {
                    (Some(f), Some(t)) => s.play(f, t),
                    _ => None,
                }
            }
            "ui_click" if s.mode == Mode::Clicks => {
                match Site::square(num("x").unwrap_or(-1.0), num("y").unwrap_or(-1.0)) {
                    Some(q) => match s.selected.take() {
                        Some(f) if f != q => s.play(f, q),
                        Some(_) => None,
                        None => {
                            s.selected = s.board.at(q).map(|_| q);
                            None
                        }
                    },
                    None => None,
                }
            }
            "screen_capture" => match s.reply_in {
                Some(0) => {
                    s.reply_in = None;
                    let m = s.board.legal_moves()[0];
                    s.board = s.board.apply(&m);
                    Some(draw(&s.board))
                }
                Some(n) => {
                    s.reply_in = Some(n - 1);
                    None
                }
                None => None,
            },
            _ => None,
        };
        if let Some(p) = img {
            st.screen_image = Some(b64(&p));
        }
    })
}

fn state(title: &str, tree: &str) -> MockState {
    MockState {
        running: vec!["Safari".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "Safari".into(),
            title: title.into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Safari".into(), "Finder".into()]),
        ui_tree: Some(tree.into()),
        ..MockState::default()
    }
}

/// The element line of the board: pixel rect to screen units.
fn board_line() -> String {
    let r = board_rect().map(ORIGIN, 0.5);
    format!(
        "e1 Group \"Chess board\" @{},{},{},{}",
        r.x as i64, r.y as i64, r.w as i64, r.h as i64
    )
}

struct Rig {
    mock: MockExecutor,
    site: Arc<Mutex<Site>>,
    planner: MockOpenAi,
    grounder: MockOpenAi,
    agent: Agent,
}

async fn rig(title: &str, tree: &str, mode: Mode, reply: bool, fast: bool) -> Rig {
    let site = Arc::new(Mutex::new(Site {
        board: Board::startpos(),
        mode,
        selected: None,
        reply_in: None,
        reply,
    }));
    let image = draw(&site.lock().unwrap().board);
    let mock = MockExecutor::with_config(MockConfig {
        screen: Some(screen_of(&image)),
        ..MockConfig::default()
    });
    mock.with_state(|s| *s = state(title, tree));
    mock.set_args_hook(site_hook(&site));
    let (planner, grounder) = (MockOpenAi::start().await, MockOpenAi::start().await);
    let agent = agent(mock.clone(), &planner, &grounder, fast).await;
    Rig {
        mock,
        site,
        planner,
        grounder,
        agent,
    }
}

async fn agent(
    mock: MockExecutor,
    planner: &MockOpenAi,
    grounder: &MockOpenAi,
    fast: bool,
) -> Agent {
    let mut cfg = Config::default();
    cfg.pointer.verify = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.planner.host.base_url = planner.base_url();
    cfg.grounder.host.timeout_ms = 3000;
    cfg.grounder.host.base_url = grounder.base_url();
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 20;
    cfg.perception.settle_ms = 20;
    cfg.perception.settle_cap_ms = 100;
    cfg.fastpath.enabled = fast;
    cfg.perception.direct_click = false;
    cfg.board.settle_ms = 20;
    cfg.board.reply_wait_ms = 600;
    cfg.board.reply_poll_ms = 20;
    let inst = mock.state().installed;
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn captures(m: &MockExecutor) -> usize {
    m.calls()
        .iter()
        .filter(|c| c.name == "screen_capture")
        .count()
}

fn drags(m: &MockExecutor) -> Vec<String> {
    m.state()
        .gestures
        .into_iter()
        .filter(|g| g.starts_with("drag"))
        .collect()
}

fn ask_text(g: &MockOpenAi, i: usize) -> String {
    let body = &g.requests()[i];
    body["messages"][0]["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

const CHESS: &str = "Play Chess Online for Free - Chess.com";

#[tokio::test]
async fn play_the_first_move_drags_a_piece_confirms_it_and_reads_the_reply() {
    // the fast path is on: its media rule for "play" must not take this
    let r = rig(CHESS, &board_line(), Mode::Drag, true, true).await;
    let rep = say(&r.agent, "play the first move").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    assert!(rep.message.contains("They replied"), "{}", rep.message);
    let moves = r.site.lock().unwrap().board.fullmove;
    assert_eq!(moves, 2, "white moved and black replied");
    assert_eq!(drags(&r.mock).len(), 1);
    // the board came from the accessibility tree, the grounder was not asked
    assert_eq!(r.grounder.requests().len(), 0);
    assert_eq!(r.planner.requests().len(), 0);
    // the drag is paced: the call carries the hold and the duration
    let call = r
        .mock
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_drag")
        .unwrap();
    assert_eq!(call.arguments["hold_ms"], 120);
    assert_eq!(call.arguments["duration_ms"], 500);
    // one more command continues the same game: the knight, from the square it stands on
    let rep = say(&r.agent, "move the horse").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    assert!(
        rep.message.to_lowercase().contains("knight"),
        "{}",
        rep.message
    );
    assert!(r.site.lock().unwrap().board.fullmove >= 3);
    assert_eq!(drags(&r.mock).len(), 2);
}

#[tokio::test]
async fn the_board_is_found_by_two_corners_from_the_grounder_when_the_tree_has_none() {
    let r = rig(
        CHESS,
        "e1 Button \"Reload\" @0,0,20,20",
        Mode::Drag,
        false,
        true,
    )
    .await;
    // a few pixels off on both corners; the grid refinement puts them right
    r.grounder.set_fallback(|body: &Value| {
        let t = body["messages"][0]["content"]
            .as_array()
            .map(|p| {
                p.iter()
                    .filter_map(|x| x["text"].as_str())
                    .collect::<String>()
            })
            .unwrap_or_default();
        if t.contains("top left corner") {
            MockReply::Text(r#"{"x":156,"y":95}"#.into())
        } else if t.contains("bottom right corner") {
            MockReply::Text(r#"{"x":624,"y":586}"#.into())
        } else {
            MockReply::Text("I cannot see that.".into())
        }
    });
    let rep = say(&r.agent, "move the rook").await;
    // the rook cannot move from the start: the answer is a question, no drag
    assert_eq!(r.grounder.requests().len(), 2);
    assert!(ask_text(&r.grounder, 0).contains("top left corner of the chess board"));
    assert!(drags(&r.mock).is_empty());
    assert!(
        rep.message.to_lowercase().contains("rook") || rep.message.to_lowercase().contains("move"),
        "{}",
        rep.message
    );
    // a pawn can; the board is remembered, so no further grounder call
    let rep = say(&r.agent, "move the pawn forward").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    assert_eq!(r.grounder.requests().len(), 2);
    let d = drags(&r.mock);
    assert_eq!(d.len(), 1, "{d:?}");
    // the drag starts on a pawn of white's second rank: screen y of rank 2 is 50 + (100 + 6.5 * 60) / 2
    assert!(d[0].contains(",") && r.site.lock().unwrap().board.side == nf_board::Color::Black);
}

#[tokio::test]
async fn a_site_that_ignores_drags_gets_click_click() {
    let r = rig(CHESS, &board_line(), Mode::Clicks, false, true).await;
    let rep = say(&r.agent, "play a random move").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    assert_eq!(drags(&r.mock).len(), 1);
    let clicks = r
        .mock
        .state()
        .gestures
        .iter()
        .filter(|g| g.starts_with("click"))
        .count();
    assert_eq!(clicks, 2, "{:?}", r.mock.state().gestures);
    assert_eq!(r.site.lock().unwrap().board.side, nf_board::Color::Black);
}

#[tokio::test]
async fn a_move_that_never_shows_is_reported_not_claimed() {
    // a site that takes neither: nothing changes
    let r = rig(CHESS, &board_line(), Mode::Clicks, false, true).await;
    r.mock
        .set_args_hook(Arc::new(|_: &str, _: &Value, _: &mut MockState| {}));
    let rep = say(&r.agent, "play the first move").await;
    assert_eq!(rep.route, Route::Error, "{}", rep.render());
    assert!(rep.message.contains("did not change"), "{}", rep.message);
}

#[tokio::test]
async fn no_board_on_the_screen_is_a_question_and_no_drag() {
    let r = rig(
        CHESS,
        "e1 Button \"Reload\" @0,0,20,20",
        Mode::Drag,
        false,
        true,
    )
    .await;
    r.grounder
        .set_fallback(|_: &Value| MockReply::Text(r#"{"x":500,"y":500}"#.into()));
    let rep = say(&r.agent, "play the first move").await;
    assert_eq!(rep.route, Route::Reply, "{}", rep.render());
    assert!(
        rep.message.contains("could not find the chess board"),
        "{}",
        rep.message
    );
    assert!(drags(&r.mock).is_empty());
    assert!(r.site.lock().unwrap().board == Board::startpos());
}

#[tokio::test]
async fn chess_words_without_a_chess_game_in_front_go_on_to_the_rest() {
    let r = rig(
        "Finder",
        "e1 Button \"Reload\" @0,0,20,20",
        Mode::Drag,
        false,
        false,
    )
    .await;
    let rep = say(&r.agent, "move the horse").await;
    assert_eq!(captures(&r.mock), 0, "{}", rep.render());
    assert!(drags(&r.mock).is_empty());
    assert_eq!(r.planner.requests().len(), 1, "the planner got it");
}

#[tokio::test]
async fn a_game_that_is_already_under_way_asks_for_a_new_game() {
    let r = rig(CHESS, &board_line(), Mode::Drag, false, true).await;
    {
        let mut s = r.site.lock().unwrap();
        s.board = s
            .board
            .apply(&Move::parse("e2e4").unwrap())
            .apply(&Move::parse("e7e5").unwrap());
        let img = draw(&s.board);
        r.mock.with_state(|st| st.screen_image = Some(b64(&img)));
    }
    let rep = say(&r.agent, "play the first move").await;
    assert_eq!(rep.route, Route::Reply, "{}", rep.render());
    assert!(rep.message.contains("first move"), "{}", rep.message);
    assert!(drags(&r.mock).is_empty());
}

// ----------------------------------------------------------------------------- drag X to Y

fn role_grounder(g: &MockOpenAi) {
    g.set_fallback(|body: &Value| {
        let t = body["messages"][0]["content"]
            .as_array()
            .map(|p| {
                p.iter()
                    .filter_map(|x| x["text"].as_str())
                    .collect::<String>()
            })
            .unwrap_or_default();
        let at = |x: u32, y: u32| MockReply::Text(format!(r#"{{"x":{x},"y":{y}}}"#));
        if t.contains("Start point of the drag:") {
            at(300, 500)
        } else if t.contains("End point of the drag:") {
            at(700, 500)
        } else {
            MockReply::Text("I cannot see that.".into())
        }
    });
}

/// A site where a drag changes the picture (the card lands in the other column).
fn card_site(r: &Rig) {
    let blank = Pixels::solid(1000, 1000, [30, 30, 30]);
    r.mock.with_state(|s| s.screen_image = Some(b64(&blank)));
    let n = Arc::new(std::sync::atomic::AtomicU32::new(0));
    r.mock.set_args_hook(Arc::new(
        move |name: &str, _: &Value, st: &mut MockState| {
            if name == "ui_drag" {
                let k = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut p = Pixels::solid(1000, 1000, [30, 30, 30]);
                p.fill(
                    Rect::new(650.0 + 40.0 * f64::from(k), 450.0, 100.0, 100.0),
                    [250, 200, 40],
                );
                st.screen_image = Some(b64(&p));
            }
        },
    ));
}

#[tokio::test]
async fn drag_x_to_y_grounds_both_ends_and_drags_once_when_the_screen_changed() {
    let r = rig(
        "Trello",
        "e1 Button \"Reload\" @0,0,20,20",
        Mode::Drag,
        false,
        true,
    )
    .await;
    role_grounder(&r.grounder);
    card_site(&r);
    let rep = say(&r.agent, "drag the red card to the done list").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    assert_eq!(rep.message, "Dragged the red card to the done list.");
    // (300, 500) -> screen (250, 300); (700, 500) -> screen (450, 300)
    assert_eq!(drags(&r.mock), ["drag left 250,300 -> 450,300 via=0 mods="]);
    assert!(ask_text(&r.grounder, 0).ends_with("Start point of the drag: the red card"));
    assert!(ask_text(&r.grounder, 1).ends_with("End point of the drag: the done list"));
    assert_eq!(r.planner.requests().len(), 0);
    // "drop it on the trash" picks up where the last drag ended
    let rep = say(&r.agent, "drop it on the trash").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    let d = drags(&r.mock);
    assert_eq!(d.len(), 2);
    assert!(d[1].starts_with("drag left 450,300 -> "), "{}", d[1]);
}

#[tokio::test]
async fn a_drag_that_changes_nothing_is_retried_slower_once_and_then_reported() {
    let r = rig(
        "Trello",
        "e1 Button \"Reload\" @0,0,20,20",
        Mode::Drag,
        false,
        true,
    )
    .await;
    role_grounder(&r.grounder);
    r.mock
        .set_args_hook(Arc::new(|_: &str, _: &Value, _: &mut MockState| {}));
    let blank = Pixels::solid(1000, 1000, [30, 30, 30]);
    r.mock.with_state(|s| s.screen_image = Some(b64(&blank)));
    let rep = say(&r.agent, "drag the file report.pdf onto the trash").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    assert!(
        rep.message.contains("screen did not change"),
        "{}",
        rep.message
    );
    assert_eq!(drags(&r.mock).len(), 2);
    let calls: Vec<_> = r
        .mock
        .calls()
        .into_iter()
        .filter(|c| c.name == "ui_drag")
        .collect();
    assert_eq!(calls[0].arguments["hold_ms"], 120);
    assert_eq!(calls[1].arguments["hold_ms"], 400);
    assert_eq!(calls[1].arguments["duration_ms"], 1200);
    // the two grounder calls were made once, not again for the retry
    assert_eq!(r.grounder.requests().len(), 2);
}

#[tokio::test]
async fn a_slider_amount_sends_the_whole_phrase_for_both_ends() {
    let r = rig(
        "Settings",
        "e1 Button \"Reload\" @0,0,20,20",
        Mode::Drag,
        false,
        true,
    )
    .await;
    role_grounder(&r.grounder);
    card_site(&r);
    let rep = say(&r.agent, "drag the volume slider to 75").await;
    assert_eq!(rep.route, Route::Skill, "{}", rep.render());
    assert!(ask_text(&r.grounder, 0).ends_with("Start point of the drag: the volume slider to 75"));
    assert!(ask_text(&r.grounder, 1).ends_with("End point of the drag: the volume slider to 75"));
    assert_eq!(rep.message, "Dragged the volume slider to 75.");
}

#[tokio::test]
async fn drop_it_with_nothing_picked_up_is_a_question() {
    let r = rig(
        "Finder",
        "e1 Button \"Reload\" @0,0,20,20",
        Mode::Drag,
        false,
        true,
    )
    .await;
    let rep = say(&r.agent, "drop it on the trash").await;
    assert_eq!(rep.route, Route::Reply, "{}", rep.render());
    assert!(drags(&r.mock).is_empty());
}

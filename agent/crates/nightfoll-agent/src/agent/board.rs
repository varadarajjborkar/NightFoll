//! Dragging and board games in the request pipeline. Two things live here:
//!
//! * "drag X to Y", "move X onto Y", "drop it on Y": a `ui_drag` between two described points
//!   (the `screen:` refs of `pointer.rs`), checked with a picture before and after, retried once
//!   slower when the screen did not change.
//! * Chess commands ("move the pawn forward", "play the first move", "castle") when a chess game
//!   is in front: the board is found (accessibility frame, else two corners from the grounder),
//!   checked to be an 8x8 checkerboard, the game is followed by pictures, the move is chosen by
//!   `nf-board` and made as a drag (button down, rest, small steps, rest, button up: chess.com and
//!   lichess ignore a drag that teleports), confirmed by the picture, retried as click, click, and
//!   the opponent's reply is read from the screen.
//!
//! Design: `docs/design/board-games.md`. Nothing here acts without the safety gate: every move
//! goes through `skill_call`.

use super::skills::Moved;
use super::*;
use nf_board::vision::detect_orientation;
use nf_board::{
    choose, locate, parse_command, BoardGeometry, Color, Command, Move, Orientation, Pixels, Rect,
    Rng, Session, Synced,
};
use nf_config::{BoardColor, BoardLocate};
use nf_screen::{parse_drag, DragIntent, Element, End};
use serde_json::{Map, Value};

/// What the agent keeps between requests about the board and the last drag.
pub(super) struct BoardState {
    inner: Mutex<Inner>,
}

struct Inner {
    session: Option<Session>,
    orientation: Orientation,
    /// The board in screen units, from the last time it was found.
    rect: Option<Rect>,
    /// Where the last drag ended ("drop it on the trash").
    last_end: Option<(f64, f64)>,
    rng: Rng,
    /// The side the user plays on a board that names its squares.
    ours: Option<Color>,
}

impl Default for BoardState {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Self {
            inner: Mutex::new(Inner {
                session: None,
                orientation: Orientation::WhiteBottom,
                rect: None,
                last_end: None,
                rng: Rng::new(seed),
                ours: None,
            }),
        }
    }
}

impl BoardState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn ask(rep: &mut RequestReport, q: String) {
    rep.route = Route::Reply;
    rep.message = q.clone();
    rep.reply = Some(q);
}

fn say(rep: &mut RequestReport, m: String) {
    rep.route = Route::Skill;
    rep.message = m;
}

fn fail(rep: &mut RequestReport, m: String) {
    rep.route = Route::Error;
    rep.message = m;
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

fn colour_name(c: Color) -> &'static str {
    match c {
        Color::White => "white",
        Color::Black => "black",
    }
}

/// Frames of the elements that may be the board: squarish, big enough, and named for a board.
/// Biggest first. Screen units.
fn board_frames(els: &[Element]) -> Vec<Rect> {
    let mut out: Vec<Rect> = els
        .iter()
        .filter_map(|e| {
            let (x, y, w, h) = e.frame?;
            let name = format!("{} {} {}", e.role, e.label, e.value).to_lowercase();
            let named = (name.contains("chess") || name.contains("board"))
                && !name.contains("keyboard")
                && !name.contains("dashboard");
            let ratio = w as f64 / h.max(1) as f64;
            (named && w >= 64 && h >= 64 && (0.8..=1.25).contains(&ratio))
                .then(|| Rect::new(x as f64, y as f64, w as f64, h as f64))
        })
        .collect();
    out.sort_by(|a, b| {
        (b.w * b.h)
            .partial_cmp(&(a.w * a.h))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

impl Agent {
    /// Whether the words are a drag or a chess command (cheap, no executor call).
    pub(super) fn board_wanted(&self, text: &str) -> bool {
        let c = &self.cfg.board;
        (c.chess && parse_command(text).is_some()) || (c.drag && parse_drag(text).is_some())
    }

    /// Run the request as a board command or a drag. `false`: it is neither (nothing was done).
    pub(super) async fn run_board(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        if self.cfg.board.chess {
            if let Some(cmd) = parse_command(&tr.text) {
                if self.chess_in_front(&tr.text, cancel).await {
                    self.run_chess(cmd, tr, trace, cancel, rep, started).await;
                    return true;
                }
            }
        }
        if self.cfg.board.drag {
            if let Some(intent) = parse_drag(&tr.text) {
                self.run_drag(intent, tr, trace, cancel, rep, started).await;
                return true;
            }
        }
        false
    }

    /// The front app and window title, lower case.
    async fn front_text(&self, cancel: &CancelToken) -> String {
        let (app, mut title) = self.px.front();
        let mut app = app;
        if title.is_empty() {
            if let Ok(o) = self
                .mcp
                .call_tool("window_list", json!({}), Self::call_opts(cancel, 800))
                .await
            {
                if o.ok {
                    title = context::front_window_title(&o).unwrap_or_default();
                }
            }
        }
        if app.is_empty() {
            app = self.refresh_front(cancel).await.unwrap_or_default();
        }
        format!("{app} {title}").to_lowercase()
    }

    /// A chess game is in front: the words say chess, or the app or the window title does.
    async fn chess_in_front(&self, text: &str, cancel: &CancelToken) -> bool {
        if text.to_lowercase().contains("chess") {
            return true;
        }
        let front = self.front_text(cancel).await;
        front.contains("chess")
    }

    /// One capture, decoded.
    async fn look(&self, trace: &Trace, cancel: &CancelToken) -> Result<(Shot, Pixels), String> {
        let shot = self.capture_shot(trace, cancel).await?;
        let px = Pixels::decode(&shot.bytes)?;
        Ok((shot, px))
    }

    /// Where the board is, in pixels of `px`, checked to be a checkerboard. The last place is
    /// tried first, then the accessibility tree, then the grounder.
    async fn locate_board(
        &self,
        shot: &Shot,
        px: &Pixels,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Result<Rect, String> {
        let cfg = &self.cfg.board;
        let origin = (shot.origin_x, shot.origin_y);
        let square = (cfg.square_px > 0).then(|| f64::from(cfg.square_px) / shot.per_pixel);
        let mut why = Vec::new();
        let cached = self.board.lock().rect;
        if let Some(r) = cached {
            if let Ok(r) = locate::accept(px, r.unmap(origin, shot.per_pixel), square) {
                return Ok(r);
            }
        }
        if cfg.locate != BoardLocate::Grounder && self.cfg.perception.enabled {
            let els = self
                .px_elements(cancel, rep, Some(Duration::from_secs(10)))
                .await
                .unwrap_or_default();
            for f in board_frames(&els) {
                match locate::accept(px, f.unmap(origin, shot.per_pixel), square) {
                    Ok(r) => {
                        tracing::info!(target: "nf_board", "board found in the accessibility tree");
                        return Ok(r);
                    }
                    Err(e) => why.push(e),
                }
            }
        }
        if cfg.locate != BoardLocate::Ax {
            let corner = |what: &str| {
                let instruction = format!("the {what} corner of the chess board");
                async move {
                    self.ground_in(shot, trace, &instruction)
                        .await
                        .map(|(g, _, _)| (g.point.x, g.point.y))
                }
            };
            match (corner("top left").await, corner("bottom right").await) {
                (Ok(a), Ok(b)) => match locate::accept(px, locate::rect_from_corners(a, b), square)
                {
                    Ok(r) => {
                        tracing::info!(target: "nf_board", "board found by the grounder");
                        return Ok(r);
                    }
                    Err(e) => why.push(e),
                },
                (Err(e), _) | (_, Err(e)) => why.push(e),
            }
        }
        Err(why
            .last()
            .cloned()
            .unwrap_or_else(|| "nothing on the screen looks like a board".into()))
    }

    // ----------------------------------------------------------------------------------- chess

    async fn run_chess(
        &self,
        cmd: Command,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        rep.route = Route::Skill;
        rep.rules.push("chess".into());
        rep.skill = Some(crate::report::SkillInfo {
            intent: "chess".into(),
            verb: format!("{cmd:?}")
                .split(['(', ' '])
                .next()
                .unwrap_or("")
                .to_lowercase(),
            why: "board_command".into(),
            steps: vec!["board".into()],
            ..Default::default()
        });
        if self
            .chess_by_names(&cmd, tr, trace, cancel, rep, started)
            .await
        {
            return;
        }
        let mut session = self.board.lock().session.take();
        self.chess_turn(&cmd, &mut session, tr, trace, cancel, rep, started)
            .await;
        self.board.lock().session = session;
    }

    /// The board in front, when its squares have names in the accessibility tree.
    async fn named_board(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<nf_board::named::Named> {
        self.px.bump();
        let els = self.fresh_screen(cancel, rep).await;
        let title = els
            .iter()
            .find(|e| e.role == "Window")
            .map(|e| e.label.clone())
            .unwrap_or_default();
        nf_board::named::read(
            els.iter().map(|e| (e.r#ref.as_str(), e.label.as_str())),
            &title,
        )
    }

    /// A move on a board that names its squares: no picture is needed, so it may be drawn in three
    /// dimensions. The two squares are pressed by name. `false` when the board has no names.
    async fn chess_by_names(
        &self,
        cmd: &Command,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let mut first = self.named_board(cancel, rep).await;
        // A game that was opened a moment ago has not all its squares yet.
        for _ in 0..8 {
            // While a piece moves the squares have no names for a moment either.
            let played = self.board.lock().ours.is_some();
            if first.is_some() || !(played || self.just_opened()) || cancel.is_cancelled() {
                break;
            }
            Self::nap(Duration::from_millis(400), cancel).await;
            first = self.named_board(cancel, rep).await;
        }
        let Some(mut now) = first else {
            return false;
        };
        rep.rules.push("chess.names".into());
        // The side that was played before is the user's; at first it is the one to move.
        let ours = *self.board.lock().ours.get_or_insert(now.board.side);
        let until = Instant::now() + Duration::from_secs(8);
        while now.board.side != ours && Instant::now() < until && !cancel.is_cancelled() {
            Self::nap(Duration::from_millis(500), cancel).await;
            match self.named_board(cancel, rep).await {
                Some(b) => now = b,
                None => break,
            }
        }
        if now.board.side != ours {
            // Another game, played from the other side, or the opponent still thinks.
            self.board.lock().ours = None;
            say(rep, "It is not your turn yet.".into());
            return true;
        }
        if matches!(cmd, Command::Start) {
            say(
                rep,
                format!("You play {}. It is your move.", colour_name(ours)),
            );
            return true;
        }
        if matches!(cmd, Command::Undo) {
            say(rep, "I do not take a move back for you.".into());
            return true;
        }
        let choice = {
            let mut inner = self.board.lock();
            choose(&now.board, cmd, &mut inner.rng)
        };
        let m = match choice {
            Ok(c) => c.mv,
            Err(q) => {
                ask(rep, q);
                return true;
            }
        };
        for (i, s) in [m.from, m.to].into_iter().enumerate() {
            let Some(r) = now.at(s) else { return true };
            let press = ToolCall::new("ui_click", json!({ "ref": r, "continues": i == 1 }));
            match self
                .skill_call(press, tr, trace, cancel, rep, started)
                .await
            {
                Moved::Stop => return true,
                Moved::Result(r) if !r.ok => {
                    fail(rep, format!("I could not press the square: {}.", r.summary));
                    return true;
                }
                Moved::Result(_) => {}
            }
            Self::nap(Duration::from_millis(350), cancel).await;
        }
        let said = nf_board::describe(&now.board, &m);
        let after = now.board.apply(&m);
        let mut stands = false;
        for _ in 0..12 {
            if cancel.is_cancelled() {
                break;
            }
            Self::nap(Duration::from_millis(500), cancel).await;
            let Some(b) = self.named_board(cancel, rep).await else {
                break;
            };
            if let Some(r) = b.played(&after) {
                let reply = nf_board::describe(&after, &r);
                say(rep, format!("{}. They replied {reply}.", capitalise(&said)));
                return true;
            }
            stands |= b.same_pieces(&after);
        }
        if stands {
            say(rep, format!("{}.", capitalise(&said)));
        } else {
            fail(
                rep,
                format!("I tried {said}, but the board did not change."),
            );
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    async fn chess_turn(
        &self,
        cmd: &Command,
        session: &mut Option<Session>,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        let cfg = self.cfg.board.clone();
        let g = trace.stage("board_locate");
        let (shot, px) = match self.look(trace, cancel).await {
            Ok(v) => v,
            Err(m) => {
                fail(rep, m);
                return;
            }
        };
        let rect = match self.locate_board(&shot, &px, trace, cancel, rep).await {
            Ok(r) => r,
            Err(why) => {
                g.finish();
                ask(
                    rep,
                    format!(
                        "I could not find the chess board on the screen ({why}). \
                         Can you bring the game to the front?"
                    ),
                );
                return;
            }
        };
        g.finish();
        let origin = (shot.origin_x, shot.origin_y);
        self.board.lock().rect = Some(rect.map(origin, shot.per_pixel));

        // which colour is at the bottom, and which colour the user plays
        if matches!(cmd, Command::Start) {
            *session = None;
        }
        let orientation = match cfg.orientation {
            BoardColor::White => Orientation::WhiteBottom,
            BoardColor::Black => Orientation::BlackBottom,
            BoardColor::Auto if session.is_some() => self.board.lock().orientation,
            BoardColor::Auto => {
                detect_orientation(&px, &BoardGeometry::new(rect, Orientation::WhiteBottom))
                    .unwrap_or(Orientation::WhiteBottom)
            }
        };
        let geom = BoardGeometry::new(rect, orientation);
        let geom_screen = geom.map(origin, shot.per_pixel);
        let mut told: Vec<String> = Vec::new();

        // follow the game up to this picture
        if let Some(s) = session.as_mut() {
            match s.sync(&px, &geom) {
                Ok(Synced::Played(ms)) => {
                    // said as the board stood before each move is not kept; name the squares
                    let names: Vec<String> = ms.iter().map(Move::uci).collect();
                    told.push(format!("They played {}.", names.join(" then ")));
                }
                Ok(_) => {}
                Err(_) => *session = None,
            }
        }
        if session.is_none() {
            let ours = match cfg.side {
                BoardColor::White => Color::White,
                BoardColor::Black => Color::Black,
                BoardColor::Auto => orientation.bottom(),
            };
            match Session::start(&px, &geom, ours) {
                Ok(s) => {
                    self.board.lock().orientation = orientation;
                    let turn = if s.our_turn() {
                        "It is your move."
                    } else {
                        "White moves first."
                    };
                    *session = Some(s);
                    if matches!(cmd, Command::Start) {
                        say(
                            rep,
                            format!(
                                "Following a new game. You play {}. {turn}",
                                colour_name(ours)
                            ),
                        );
                        return;
                    }
                }
                Err(why) => {
                    ask(
                        rep,
                        format!(
                            "I can only follow a game from the first move and {why}. \
                             Start a new game, or tell me the move to make."
                        ),
                    );
                    return;
                }
            }
        }
        let Some(s) = session.as_mut() else { return };
        match cmd {
            Command::Start => return,
            Command::Undo => {
                say(
                    rep,
                    "I do not press take back for you. Take the move back yourself and I will follow."
                        .into(),
                );
                return;
            }
            _ => {}
        }

        // the opponent has to move first
        if !s.our_turn() {
            let deadline = Instant::now() + Duration::from_millis(cfg.reply_wait_ms.max(1500) * 2);
            while !s.our_turn() && Instant::now() < deadline {
                if !Self::nap(Duration::from_millis(cfg.reply_poll_ms.max(50)), cancel).await {
                    rep.route = Route::Cancelled;
                    return;
                }
                if let Ok((_, p)) = self.look(trace, cancel).await {
                    if let Some((_, said)) = s.reply(&p, &geom) {
                        told.push(format!("They played {said}."));
                    }
                }
            }
            if !s.our_turn() {
                say(
                    rep,
                    "It is not your turn yet. I am waiting for the opponent's move.".into(),
                );
                return;
            }
        }

        // the move
        let choice = {
            let mut inner = self.board.lock();
            choose(&s.game.board, cmd, &mut inner.rng)
        };
        let choice = match choice {
            Ok(c) => c,
            Err(m) => {
                ask(rep, m);
                return;
            }
        };
        let m = choice.mv;
        let (from, to) = (geom_screen.centre(m.from), geom_screen.centre(m.to));
        let board_before = s.game.board.clone();
        let g = trace.stage("board_move");
        let drag = ToolCall::new(
            "ui_drag",
            json!({
                "from_x": from.0.round(), "from_y": from.1.round(),
                "to_x": to.0.round(), "to_y": to.1.round(),
                "hold_ms": cfg.hold_ms, "duration_ms": cfg.drag_ms,
            }),
        );
        match self.skill_call(drag, tr, trace, cancel, rep, started).await {
            Moved::Stop => return,
            Moved::Result(r) if !r.ok => {
                fail(rep, format!("I could not drag the piece: {}.", r.summary));
                return;
            }
            Moved::Result(_) => {}
        }
        let mut replies = self
            .after_move(s, &m, to, &geom, &cfg, trace, cancel, rep, tr, started)
            .await;
        if replies.is_none() && cfg.click_fallback && cfg.verify && !cancel.is_cancelled() {
            // a game that ignores drags may take click, click; two rounds because a half-made
            // drag can leave the piece selected, and the first click would then deselect it
            for _ in 0..2 {
                for (i, p) in [from, to].into_iter().enumerate() {
                    // the second click of the pair continues the first on the same look
                    let click = ToolCall::new(
                        "ui_click",
                        json!({"x": p.0.round(), "y": p.1.round(), "continues": i == 1}),
                    );
                    if !matches!(
                        self.skill_call(click, tr, trace, cancel, rep, started).await,
                        Moved::Result(r) if r.ok
                    ) {
                        break;
                    }
                }
                replies = self
                    .after_move(s, &m, to, &geom, &cfg, trace, cancel, rep, tr, started)
                    .await;
                if replies.is_some() || cancel.is_cancelled() {
                    break;
                }
            }
        }
        g.finish();
        if rep.route == Route::Cancelled || rep.route == Route::Refused {
            return;
        }
        let said = nf_board::describe(&board_before, &m);
        let Some(replies) = replies else {
            fail(
                rep,
                format!(
                    "I tried {said}, but the board did not change. Is it your move, and is the \
                     game in front?"
                ),
            );
            return;
        };
        let mut msg = format!("{}.", capitalise(&said));
        for t in &told {
            msg = format!("{t} {msg}");
        }
        if !replies.is_empty() {
            let names: Vec<String> = replies.iter().map(Move::uci).collect();
            msg.push_str(&format!(" They replied {}.", names.join(" then ")));
        } else if cfg.verify && cfg.reply_wait_ms > 0 {
            let deadline = Instant::now() + Duration::from_millis(cfg.reply_wait_ms);
            while Instant::now() < deadline && !cancel.is_cancelled() {
                if !Self::nap(Duration::from_millis(cfg.reply_poll_ms.max(50)), cancel).await {
                    break;
                }
                if let Ok((_, p)) = self.look(trace, cancel).await {
                    if let Some((_, r)) = s.reply(&p, &geom) {
                        msg.push_str(&format!(" They replied {r}."));
                        break;
                    }
                }
            }
        }
        say(rep, msg);
    }

    /// After a drag or two clicks: wait, look, and say whether the picture shows `m`. The
    /// moves the opponent made already, when it does. A promotion is finished by clicking the
    /// queen, which both sites put on the square the pawn went to.
    #[allow(clippy::too_many_arguments)]
    async fn after_move(
        &self,
        s: &mut Session,
        m: &Move,
        to: (f64, f64),
        geom: &BoardGeometry,
        cfg: &nf_config::BoardConfig,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        tr: &Transcript,
        started: Instant,
    ) -> Option<Vec<Move>> {
        if !Self::nap(Duration::from_millis(cfg.settle_ms), cancel).await {
            rep.route = Route::Cancelled;
            return None;
        }
        if m.promo.is_some() {
            let click = ToolCall::new(
                "ui_click",
                json!({"x": to.0.round(), "y": to.1.round(), "continues": true}),
            );
            self.skill_call(click, tr, trace, cancel, rep, started)
                .await;
        }
        let (_, after) = self.look(trace, cancel).await.ok()?;
        if !cfg.verify {
            s.assume(m, &after, geom);
            return Some(Vec::new());
        }
        s.confirm(m, &after, geom)
    }

    // ------------------------------------------------------------------------------ drag X to Y

    async fn run_drag(
        &self,
        intent: DragIntent,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        let cfg = self.cfg.board.clone();
        rep.route = Route::Skill;
        rep.rules.push("drag_to".into());
        rep.skill = Some(crate::report::SkillInfo {
            intent: "drag".into(),
            verb: "drag".into(),
            why: if intent.relative {
                "relative"
            } else {
                "two_ends"
            }
            .into(),
            steps: vec!["drag".into()],
            ..Default::default()
        });
        let mut args = Map::new();
        match &intent.from {
            End::Desc(d) => {
                args.insert("from_ref".into(), json!(format!("screen:{d}")));
            }
            End::Last => {
                let Some((x, y)) = self.board.lock().last_end else {
                    ask(rep, "What should I drag?".into());
                    return;
                };
                args.insert("from_x".into(), json!(x));
                args.insert("from_y".into(), json!(y));
            }
        }
        if let End::Desc(d) = &intent.to {
            args.insert("to_ref".into(), json!(format!("screen:{d}")));
        }
        args.insert("hold_ms".into(), json!(cfg.hold_ms));
        args.insert("duration_ms".into(), json!(cfg.drag_ms));
        let mut calls = vec![ToolCall::new("ui_drag", Value::Object(args))];
        let notes = match self
            .resolve_screen_refs(&mut calls, &tr.text, trace, cancel, rep)
            .await
        {
            Ok(n) => n,
            Err(q) if q.is_empty() => {
                rep.route = Route::Cancelled;
                return;
            }
            Err(q) => {
                ask(rep, q);
                return;
            }
        };
        let mut call = calls.remove(0);
        let said = super::pointer::said(&notes, &call)
            .map(|d| d.replacen("Drag ", "Dragged ", 1))
            .unwrap_or_else(|| "Dragged it".into());
        let end = |c: &ToolCall| {
            let n = |k: &str| c.arguments.get(k).and_then(Value::as_f64);
            Some((n("to_x")?, n("to_y")?))
        };
        let before = if cfg.verify {
            self.look(trace, cancel).await.ok().map(|(_, p)| p)
        } else {
            None
        };
        let mut slower = false;
        loop {
            match self
                .skill_call(call.clone(), tr, trace, cancel, rep, started)
                .await
            {
                Moved::Stop => return,
                Moved::Result(r) if !r.ok => {
                    fail(rep, format!("I could not drag: {}.", r.summary));
                    return;
                }
                Moved::Result(_) => {}
            }
            self.board.lock().last_end = end(&call);
            let Some(before) = before.as_ref() else {
                say(rep, format!("{said}."));
                return;
            };
            if !Self::nap(Duration::from_millis(cfg.settle_ms), cancel).await {
                rep.route = Route::Cancelled;
                return;
            }
            let moved = match self.look(trace, cancel).await {
                Ok((_, after)) => before.changed_share(&after, 24) > 0.0005,
                Err(_) => true,
            };
            if moved {
                say(rep, format!("{said}."));
                return;
            }
            if slower || !cfg.click_fallback {
                say(
                    rep,
                    format!("{said}, but the screen did not change, so it may not have worked."),
                );
                return;
            }
            // some UIs need the button held longer and a slower move before they start a drag
            slower = true;
            if let Some(a) = call.arguments.as_object_mut() {
                a.insert("hold_ms".into(), json!(cfg.hold_ms.max(400)));
                a.insert("duration_ms".into(), json!(cfg.drag_ms.max(1200)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(role: &str, label: &str, f: (i64, i64, i64, i64)) -> Element {
        Element {
            r#ref: "e1".into(),
            role: role.into(),
            label: label.into(),
            value: String::new(),
            frame: Some(f),
            enabled: true,
            focused: false,
            selected: false,
            checked: false,
            depth: 0,
            index: 0,
        }
    }

    #[test]
    fn board_frames_are_squarish_named_and_big_first() {
        let els = vec![
            el("Group", "Chess board", (10, 10, 300, 300)),
            el("Group", "board", (10, 10, 200, 200)),
            el("Group", "Dashboard", (0, 0, 400, 400)),
            el("Group", "Keyboard", (0, 0, 400, 400)),
            el("Group", "Chess board", (0, 0, 400, 100)),
            el("Button", "New game", (0, 0, 80, 80)),
        ];
        let f = board_frames(&els);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].w, 300.0);
        assert_eq!(f[1].w, 200.0);
    }

    #[test]
    fn ordinary_requests_are_not_board_commands() {
        for t in [
            "play some music",
            "play the next song",
            "go to google.com",
            "open Safari",
            "move the window to the left",
            "turn the volume down",
            "take a screenshot",
            "close this tab",
        ] {
            assert!(parse_command(t).is_none(), "{t}");
            assert!(parse_drag(t).is_none(), "{t}");
        }
    }
}

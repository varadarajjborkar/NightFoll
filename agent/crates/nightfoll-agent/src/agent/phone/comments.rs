//! Comments on the phone: open the sheet of a Short, Reel or video, read the top ones aloud (as
//! the reply text), close it. Never types and never posts: the only taps are on the button that
//! opens the sheet, and the way out is the back key.
//!
//! The button is found in the accessibility tree first; a playing Short keeps it out of the tree
//! (and the read takes seconds), so there the screenshot and the grounder go first, with the
//! pixel checks of the like skill. Whether the sheet opened is read from the tree afterwards.

use super::like::plausible_spot;
use super::*;
use nf_screen::{
    find_comment_button, read_comments, sheet_open, spoken_comments, unsafe_spot, Comment,
    CommentsAction,
};

/// The question the grounder is asked for the comments button.
const COMMENTS_TARGET: &str =
    "the comments button (a speech bubble icon) of the Short, Reel or video in view";

/// How many times the screen is read for the sheet after the tap, and the time after which no
/// further read is started.
const SHEET_LOOKS: usize = 3;
const SHEET_LOOK_BUDGET: Duration = Duration::from_secs(5);

/// What the floor is told the request is: opening a sheet to read it is not a send, whatever
/// words the user chose ("comments" is on the send list for chat apps).
const READ_ONLY: &str = "open the sheet and read what people wrote";

impl Agent {
    pub(super) async fn phone_comments(
        &self,
        action: CommentsAction,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        let verb = match action {
            CommentsAction::Open => "open",
            CommentsAction::Read { .. } => "read",
            CommentsAction::Close => "close",
        };
        rep.route = Route::Skill;
        rep.skill = Some(crate::report::SkillInfo {
            intent: "comments".into(),
            verb: verb.into(),
            why: "tree".into(),
            steps: vec![verb.into()],
            ..Default::default()
        });
        let said = match action {
            CommentsAction::Open => {
                // the read is skipped on a playing Short: the screenshot path needs no tree
                let front = self.phone_front(cancel).await;
                let quick =
                    self.cfg.devices.phone.vision_like && is_short_video_app(front.as_deref());
                let open = if quick {
                    false
                } else {
                    match self.phone_seen(trace, cancel).await {
                        Some(s) => sheet_open(&s.els),
                        None => false,
                    }
                };
                if open {
                    "The comments are already open.".to_string()
                } else {
                    match self.open_comments(quick, trace, cancel, rep, started).await {
                        Ok(_) => "Opened the comments.".to_string(),
                        Err(m) => m,
                    }
                }
            }
            CommentsAction::Read { n } => {
                self.read_comments_aloud(n, trace, cancel, rep, started)
                    .await
            }
            CommentsAction::Close => self.close_comments(trace, cancel, rep, started).await,
        };
        if rep.route == Route::Skill {
            rep.route = Route::Fast;
        }
        rep.message = said.clone();
        if matches!(action, CommentsAction::Read { .. }) {
            // the user asked for this content: it is the reply
            rep.reply = Some(said);
        }
    }

    /// Open the sheet. `screenshot_first`: a playing Short, go straight to the screenshot.
    /// Returns what the tree shows once the sheet is open, or the sentence that says why not.
    async fn open_comments(
        &self,
        screenshot_first: bool,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Result<super::Seen, String> {
        let vision = self.cfg.devices.phone.vision_like;
        let mut why = String::from("I do not see a comments button on the screen.");
        let mut tapped = false;
        if !screenshot_first {
            if let Some(seen) = self.phone_seen(trace, cancel).await {
                if let Some(r) = find_comment_button(&seen.els, seen.screen) {
                    let click = ToolCall::new("ui_click", json!({ "ref": r }));
                    match self
                        .phone_press(click, READ_ONLY, trace, cancel, rep, started)
                        .await
                    {
                        super::tap::Press::Done => tapped = true,
                        super::tap::Press::Not(m) => return Err(m),
                    }
                }
            }
        }
        if !tapped && vision && !cancel.is_cancelled() {
            if let Some(i) = rep.skill.as_mut() {
                i.why = "vision".into();
                i.steps.push("ground".into());
            }
            match self
                .phone_vision_spot(COMMENTS_TARGET, plausible_spot, trace, cancel)
                .await
            {
                Ok((x, y)) => {
                    // The tree says what is under that point: a tap on a reply, like or menu
                    // control (or on a sheet that is already open) is never the comments button.
                    match self.phone_seen(trace, cancel).await {
                        Some(seen) if sheet_open(&seen.els) => return Ok(seen),
                        Some(seen) => {
                            if let Some(what) = unsafe_spot(&seen.els, x, y) {
                                return Err(format!(
                                    "I could not tell where the comments button is (the spot I found is \"{what}\"), so I did not tap."
                                ));
                            }
                        }
                        None => {
                            return Err(
                                "I could not read the screen to check where I would tap, so I did not tap."
                                    .into(),
                            )
                        }
                    }
                    let click = ToolCall::new("ui_click", json!({ "x": x, "y": y }));
                    match self
                        .phone_press(click, READ_ONLY, trace, cancel, rep, started)
                        .await
                    {
                        super::tap::Press::Done => tapped = true,
                        super::tap::Press::Not(m) => return Err(m),
                    }
                }
                Err(m) => why = m,
            }
        }
        if !tapped && screenshot_first && !cancel.is_cancelled() {
            // the screenshot found nothing: the tree may still have a button
            if let Some(seen) = self.phone_seen(trace, cancel).await {
                if let Some(r) = find_comment_button(&seen.els, seen.screen) {
                    let click = ToolCall::new("ui_click", json!({ "ref": r }));
                    match self
                        .phone_press(click, READ_ONLY, trace, cancel, rep, started)
                        .await
                    {
                        super::tap::Press::Done => tapped = true,
                        super::tap::Press::Not(m) => return Err(m),
                    }
                }
            }
        }
        if !tapped {
            return Err(why);
        }
        // The sheet slides up: look a few times, bounded, before saying it did not open (a read
        // takes about 3 s on a real phone, so a slow animation is over by the second one).
        let tapped_at = Instant::now();
        let mut read_any = false;
        for attempt in 0..SHEET_LOOKS {
            let wait = if attempt == 0 { 500 } else { 400 };
            if !Self::nap(Duration::from_millis(wait), cancel).await {
                return Err("Stopped.".into());
            }
            self.phone.forget_tree();
            match self.phone_seen(trace, cancel).await {
                Some(s) if sheet_open(&s.els) => return Ok(s),
                Some(_) => read_any = true,
                None => {}
            }
            if tapped_at.elapsed() > SHEET_LOOK_BUDGET {
                break;
            }
        }
        if read_any {
            Err(
                "Tapped the comments button but I cannot see a comments sheet, so I cannot say it opened."
                    .into(),
            )
        } else {
            Err(
                "Tapped the comments button. I could not read the screen to confirm it opened."
                    .into(),
            )
        }
    }

    async fn read_comments_aloud(
        &self,
        n: usize,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> String {
        let mut seen = match self.phone_seen(trace, cancel).await {
            Some(s) => s,
            None => return "I could not read the screen.".into(),
        };
        if !sheet_open(&seen.els) {
            let quick = self.cfg.devices.phone.vision_like
                && seen.els.len() < 12
                && self
                    .phone_front(cancel)
                    .await
                    .as_deref()
                    .is_some_and(|f| is_short_video_app(Some(f)));
            seen = match self.open_comments(quick, trace, cancel, rep, started).await {
                Ok(s) => s,
                Err(m) => return m,
            };
        }
        let mut list: Vec<Comment> = read_comments(&seen.els, &seen.full);
        // one scroll for more, only when asked for more than the sheet shows
        if list.len() < n && !cancel.is_cancelled() {
            let scroll = ToolCall::new("ui_scroll", json!({ "dy": 800 }));
            let moved = self
                .authorize_and_run(vec![scroll], READ_ONLY, false, trace, cancel, rep, started)
                .await;
            self.phone.forget_tree();
            if moved.iter().all(|s| s.outcome.ok)
                && !moved.is_empty()
                && Self::nap(Duration::from_millis(500), cancel).await
            {
                if let Some(more) = self.phone_seen(trace, cancel).await {
                    for c in read_comments(&more.els, &more.full) {
                        if !list.contains(&c) {
                            list.push(c);
                        }
                    }
                }
            }
        }
        if list.is_empty() {
            return "The comments are open, but the app does not give me their text, so I cannot read them.".into();
        }
        spoken_comments(&list, n)
    }

    async fn close_comments(
        &self,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> String {
        // back leaves the app when no sheet is open: look first
        match self.phone_seen(trace, cancel).await {
            Some(s) if sheet_open(&s.els) => {}
            Some(_) => return "The comments are not open.".into(),
            None => return "I could not read the screen, so I did not press back.".into(),
        }
        let back = ToolCall::new("device_nav", json!({ "target": "back" }));
        let steps = self
            .authorize_and_run(vec![back], READ_ONLY, false, trace, cancel, rep, started)
            .await;
        self.phone.forget_tree();
        if !steps.is_empty() && steps.iter().all(|s| s.outcome.ok) {
            "Closed the comments.".into()
        } else {
            Self::stale_note(&steps).unwrap_or_else(|| "I could not press back.".into())
        }
    }
}

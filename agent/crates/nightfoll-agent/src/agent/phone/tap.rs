//! Tapping something by its name on the phone: "tap Settings", "open the chat with Rahul",
//! "click the search bar", "tap Subscribe".
//!
//! Order: the accessibility tree first (an exact, labelled control is tapped by its ref, with no
//! model), then, when the tree has no such name or a playing video hides its buttons, a
//! screenshot and the grounder, with the same pixel checks as the like skill (never the status
//! bar or the navigation bar, never a spot with nothing drawn on it). Several controls with the
//! name are a question, kept for "the second one". Only a request this path cannot serve goes
//! to the planner.

use super::like::{before, probe_side, Before, Frame};
use super::*;
use nf_screen::{Choice, PhoneTap, Pick};

/// The words of the request asked for in a screenshot ("the Subscribe button").
fn phrase(t: &PhoneTap) -> String {
    let name = t.target.name.join(" ");
    match t.target.noun.as_deref() {
        Some(n) if !name.is_empty() => format!("the {name} {n}"),
        _ if !name.is_empty() => format!("the {name} button"),
        Some(n) => format!("the {n}"),
        None => "the control".to_string(),
    }
}

/// Anywhere but the status bar and the navigation bar.
fn open_spot(x: f64, y: f64, w: u32, h: u32) -> bool {
    let (fx, fy) = (x / f64::from(w), y / f64::from(h));
    (0.0..=1.0).contains(&fx) && (0.04..=0.955).contains(&fy)
}

/// How a press went.
pub(super) enum Press {
    Done,
    /// Not done; the sentence says why (a question that was answered no, a failed tap).
    Not(String),
}

impl Agent {
    /// One tap through the safety floor.
    pub(super) async fn phone_press(
        &self,
        call: ToolCall,
        request: &str,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Press {
        let steps = self
            .authorize_and_run(vec![call], request, false, trace, cancel, rep, started)
            .await;
        self.phone.forget_tree();
        if !steps.is_empty() && steps.iter().all(|s| s.outcome.ok) {
            return Press::Done;
        }
        match rep.floor.last() {
            Some(e) if steps.is_empty() => Press::Not(format!(
                "I did not tap anything: {} ({}).",
                e.detail, e.code
            )),
            _ => {
                Press::Not(Self::stale_note(&steps).unwrap_or_else(|| "I could not tap it.".into()))
            }
        }
    }

    /// Ground `target` on a fresh screenshot and return the screen point to tap, or the sentence
    /// that says why nothing was tapped. `spot` says where on the screen such a thing may be.
    pub(super) async fn phone_vision_spot(
        &self,
        target: &str,
        spot: fn(f64, f64, u32, u32) -> bool,
        trace: &Trace,
        cancel: &CancelToken,
    ) -> Result<(f64, f64), String> {
        let shot = match self.capture_shot(trace, cancel).await {
            Ok(s) => s,
            Err(m) => return Err(format!("{m} I did not tap anything.")),
        };
        let frame = match Frame::decode(&shot.bytes) {
            Ok(f) => f,
            Err(m) => return Err(format!("{m}. I did not tap anything.")),
        };
        let (w, h) = frame.size();
        let grounded = match self.ground_in(&shot, trace, target).await {
            Ok((g, _, _)) => g,
            Err(m) => return Err(format!("{m} I did not tap anything.")),
        };
        let p = grounded.point;
        if !spot(p.x, p.y, w, h) {
            return Err(format!(
                "I could not find {target} on this screen, so I left it."
            ));
        }
        if before(frame.ink(p.x, p.y, probe_side(w))) == Before::NoIcon {
            return Err("What I found does not look like a button, so I did not tap.".into());
        }
        Ok(shot.to_screen(p))
    }

    /// Serve "tap/click/open <name>". `false`: not served here (the planner takes it).
    pub(super) async fn phone_tap_name(
        &self,
        t: &PhoneTap,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let old_route = rep.route;
        rep.route = Route::Skill;
        rep.skill = Some(crate::report::SkillInfo {
            intent: "tap".into(),
            verb: if t.open { "open" } else { "tap" }.into(),
            why: "name".into(),
            steps: vec!["tree".into()],
            ..Default::default()
        });
        let vision = self.cfg.devices.phone.vision_like && !t.target.name.is_empty() && t.pointing;
        let front = self.phone_front(cancel).await;
        // A playing Short keeps its buttons out of the tree and the read takes seconds: the
        // screenshot goes first there, the tree after it.
        let screenshot_first = vision && is_short_video_app(front.as_deref());
        let mut said: Option<String> = None;
        let mut abstained: Option<String> = None;
        if screenshot_first {
            match self.tap_by_vision(t, tr, trace, cancel, rep, started).await {
                Ok(m) => said = Some(m),
                Err(m) => abstained = Some(m),
            }
        }
        if said.is_none() && !cancel.is_cancelled() {
            said = self.tap_by_tree(t, tr, trace, cancel, rep, started).await;
        }
        if said.is_none() && vision && !screenshot_first && !cancel.is_cancelled() {
            said = Some(
                match self.tap_by_vision(t, tr, trace, cancel, rep, started).await {
                    Ok(m) | Err(m) => m,
                },
            );
        }
        match said.or(abstained) {
            Some(m) => {
                // a question stays a question, a refusal stays a refusal; the rest is one
                // plain sentence on the fast route
                if rep.route == Route::Skill {
                    rep.route = Route::Fast;
                }
                rep.message = m;
                true
            }
            None => {
                rep.route = old_route;
                rep.skill = None;
                false
            }
        }
    }

    /// The tree path. `None`: the tree has nothing by that name (or cannot be read).
    async fn tap_by_tree(
        &self,
        t: &PhoneTap,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Option<String> {
        let seen = self.phone_seen(trace, cancel).await?;
        match nf_screen::match_phone(t, &seen.els, &seen.ids, seen.screen) {
            Pick::None => None,
            Pick::Ref { r#ref, label } => {
                let click = ToolCall::new("ui_click", json!({ "ref": r#ref }));
                match self
                    .phone_press(click, &tr.text, trace, cancel, rep, started)
                    .await
                {
                    Press::Done => {
                        self.note_chosen(&seen.els, &r#ref, t.target.noun.as_deref());
                        let name = label.split(" | ").next().unwrap_or("").trim();
                        let name = if name.is_empty() { "it" } else { name };
                        Some(if t.open {
                            format!("Opened {name}.")
                        } else {
                            format!("Tapped {name}.")
                        })
                    }
                    Press::Not(m) => Some(m),
                }
            }
            Pick::Ambiguous(found) => {
                let refs: Vec<String> = found.into_iter().map(|(r, _)| r).collect();
                let tappable = nf_screen::tappable(&seen.els, &seen.ids, seen.screen, true);
                let choices = nf_screen::choices_of(&tappable, &refs);
                if choices.len() < 2 {
                    return None;
                }
                self.ask_which_on_phone(rep, &choices);
                Some(rep.message.clone())
            }
        }
    }

    /// Several controls fit the name: say them, and keep them (by label, never by ref: the phone
    /// can change under the user's hand between the question and the answer) for "the second one".
    fn ask_which_on_phone(&self, rep: &mut RequestReport, choices: &[Choice]) {
        let lead = |c: &Choice| c.label.split(" | ").next().unwrap_or("").trim().to_string();
        let items = choices
            .iter()
            .map(|c| {
                let same = choices.iter().filter(|o| lead(o) == lead(c)).count() > 1;
                nf_context::entities::Item {
                    label: if same { c.label.clone() } else { lead(c) },
                    r#ref: None,
                }
            })
            .collect();
        self.ents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_list(unix_now(), self.px.epoch(), items);
        let q = nf_screen::ambiguity_question(choices);
        rep.route = Route::Reply;
        rep.message = q.clone();
        rep.reply = Some(q);
    }

    /// The screenshot path. `Ok`: the sentence to say (a tap, or a tap that was declined);
    /// `Err`: nothing was tapped and this is why.
    async fn tap_by_vision(
        &self,
        t: &PhoneTap,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Result<String, String> {
        if let Some(i) = rep.skill.as_mut() {
            i.why = "vision".into();
            i.steps.push("ground".into());
        }
        let what = phrase(t);
        let (x, y) = match self
            .phone_vision_spot(&what, open_spot, trace, cancel)
            .await
        {
            Ok(p) => p,
            Err(m) => return Err(m),
        };
        let click = ToolCall::new("ui_click", json!({ "x": x, "y": y }));
        match self
            .phone_press(click, &tr.text, trace, cancel, rep, started)
            .await
        {
            Press::Done => Ok(format!(
                "Tapped where I found {what}. I cannot confirm from the screen that it worked."
            )),
            Press::Not(m) => Ok(m),
        }
    }
}

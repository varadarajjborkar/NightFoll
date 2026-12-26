//! One-letter questions put to the planner model: is anything left to do, and which control is
//! meant (`nf_planner::letters`). Both stand behind the rules
//! and never before them, and both can run in the shadow: asked and written down while the agent
//! does what it always did. That is how they are measured.

use super::finish::{asking_part, is_field, unasked_commit, words};
use super::*;
use nf_screen::Element;

/// What a one-letter question may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LetterMode {
    /// It is not asked.
    #[default]
    Off,
    /// What it would be asked with is written into the report, for measurements outside the agent.
    Log,
    /// It is asked and written into the report; nothing follows from it.
    Shadow,
    /// A sure answer counts.
    On,
}

impl LetterMode {
    /// `log`, `shadow`, `on` or `1`; anything else is off.
    pub fn named(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "log" => Self::Log,
            "shadow" => Self::Shadow,
            "on" | "1" => Self::On,
            _ => Self::Off,
        }
    }
}

/// The settings of both questions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letters {
    /// Before the look after a step: the rules of `agent/enough.rs`, which ask no model.
    pub enough: LetterMode,
    /// Before the long look after a step.
    pub done: LetterMode,
    /// Before the planner writes a press.
    pub pick: LetterMode,
    /// Probability from which "done" is sure.
    pub sure_done: f64,
    /// Probability from which a pick is sure. Not calibrated yet.
    pub sure: f64,
}

impl Default for Letters {
    fn default() -> Self {
        Self {
            enough: LetterMode::Off,
            done: LetterMode::Off,
            pick: LetterMode::Off,
            sure_done: 0.95,
            sure: 0.95,
        }
    }
}

/// Least part of all probability that has to fall on the letters asked for.
const MASS: f64 = 0.5;

/// The verbs that ask for a press and nothing else.
const PRESS: &[&str] = &[
    "click", "press", "tap", "hit", "select", "choose", "pick", "push",
];

/// Words that say where a thing is or which one of several. A list of names holds neither.
const PLACED: &[&str] = &[
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
    "last", "next", "previous", "other", "another", "left", "right", "top", "bottom", "middle",
    "center", "centre", "below", "above", "under", "beside", "between", "near", "corner", "here",
    "there", "it", "that", "this", "these", "those",
];

/// Whether a letter may choose for this request: one press of a thing that is named, not placed.
fn names_one_press(said: &str) -> bool {
    let w = words(asking_part(said));
    let skip = w
        .iter()
        .take_while(|x| {
            matches!(
                x.as_str(),
                "uh" | "um" | "please" | "can" | "could" | "you" | "just" | "okay" | "ok" | "now"
            )
        })
        .count();
    let w = &w[skip..];
    w.first().is_some_and(|v| PRESS.contains(&v.as_str()))
        && (2..=12).contains(&w.len())
        && !w
            .iter()
            .any(|x| PLACED.contains(&x.as_str()) || matches!(x.as_str(), "and" | "then" | "or"))
        && !nf_screen::is_risky(said)
}

/// The controls to choose from, in the order of the screen: at most as many as there are letters,
/// those that share words with the request first when there are more. No boxes to type into: the
/// small model sends every remark there.
fn choices<'a>(els: &'a [Element], said: &str) -> Vec<&'a Element> {
    let all: Vec<&Element> = els
        .iter()
        .filter(|e| {
            e.is_actionable()
                && !is_field(e)
                && !e.label.trim().is_empty()
                && e.frame.is_none_or(|(_, _, w, h)| w > 0 && h > 0)
        })
        .collect();
    if all.len() <= nf_planner::MOST {
        return all;
    }
    let asked = words(said);
    let shared = |e: &Element| words(&e.label).iter().filter(|w| asked.contains(w)).count();
    let mut by: Vec<usize> = (0..all.len()).collect();
    by.sort_by_key(|i| std::cmp::Reverse(shared(all[*i])));
    by.truncate(nf_planner::MOST);
    by.sort_unstable();
    by.into_iter().map(|i| all[i]).collect()
}

impl Agent {
    /// Let one look after a step name up to `n` further steps (`agent/finish.rs`). 0 until it is
    /// measured.
    pub fn set_steps_ahead(&mut self, n: usize) {
        self.planner.set_ahead(n);
    }

    /// The settings of the one-letter questions. Both are off until they are measured.
    pub fn set_letters(&mut self, l: Letters) {
        self.letters = l;
    }

    /// Whether the rules know that all of it is done. In the shadow they only write it down.
    pub(super) fn nothing_left(
        &self,
        goal: &str,
        rep: &mut RequestReport,
        els: &[Element],
    ) -> bool {
        if self.letters.enough == LetterMode::Off {
            return false;
        }
        let on = rep
            .calls
            .last()
            .and_then(|c| Self::guard_target(&ToolCall::new(&c.tool, c.args.clone()), els));
        let (app, _) = self.px.front();
        let Some(why) = super::enough::enough(goal, rep, on, els, &app) else {
            return false;
        };
        rep.looks.push(format!("enough: {why}"));
        if self.letters.enough == LetterMode::On {
            rep.rules.push("finish.enough".into());
        }
        self.letters.enough == LetterMode::On
    }

    /// The wait and the read a look begins with, without the look: a page that was opened is
    /// read whole once before the request ends.
    pub(super) async fn wait_for_the_screen(&self, cancel: &CancelToken, rep: &mut RequestReport) {
        if self.px.stream {
            self.px_settle(cancel, rep, self.cfg.perception.start_wait_ms)
                .await;
        } else {
            Self::nap(Duration::from_millis(self.cfg.perception.settle_ms), cancel).await;
        }
        let _ = self.px_elements(cancel, rep, None).await;
    }

    /// Whether the step that just ran was the one thing the look before it found missing. When it
    /// changed nothing on the screen (`still`) it may have failed, and the look stays.
    pub(super) fn that_was_all(
        &self,
        goal: &str,
        last: Option<super::enough::Last>,
        now: &[&Element],
        still: bool,
        rep: &mut RequestReport,
    ) -> bool {
        if self.letters.enough == LetterMode::Off {
            return false;
        }
        let acts = rep.calls.iter().filter(|c| c.ok == Some(true)).count();
        let Some(why) = last.and_then(|l| l.was_all(goal, acts, now)) else {
            return false;
        };
        let still_said = if still { ", nothing changed" } else { "" };
        rep.looks
            .push(format!("enough after a step: {why}{still_said}"));
        let on = self.letters.enough == LetterMode::On && !still;
        if on {
            rep.rules.push("finish.that_was_all".into());
        }
        on
    }

    /// Whether the last press may only have selected a thing or opened a list: no question to the
    /// model then, which takes "clicked" for "opened" there.
    pub(super) fn only_a_start(&self, rep: &RequestReport, els: &[Element]) -> bool {
        let (app, _) = self.px.front();
        rep.calls
            .last()
            .filter(|c| c.tool == "ui_click")
            .and_then(|c| Self::guard_target(&ToolCall::new(&c.tool, c.args.clone()), els))
            .is_some_and(|e| super::enough::waits(e, els, &app))
    }

    /// Whether the letter says that nothing is left to do and is sure of it. `shown` is what the
    /// long look is about to be asked with, `plain` that nothing is known to be open; the answer goes into the report in every mode.
    pub(super) async fn letter_says_done(
        &self,
        earlier: &[(String, String)],
        shown: &str,
        plain: bool,
        trace: &Trace,
        rep: &mut RequestReport,
    ) -> bool {
        if self.letters.done == LetterMode::Log {
            let seen = json!({"earlier": earlier, "shown": shown, "plain": plain, "calls": rep.calls.len()});
            rep.looks.push(format!("letter seen: {seen}"));
        }
        if !plain || matches!(self.letters.done, LetterMode::Off | LetterMode::Log) {
            return false;
        }
        let at = Instant::now();
        let g = trace.stage("letter");
        let d = self.planner.is_done(shown).await;
        g.finish();
        let Some(d) = d else {
            rep.looks.push("letter done: no answer".into());
            return false;
        };
        rep.looks.push(format!(
            "letter done: p {:.4} mass {:.3} ms {}",
            d.p,
            d.mass,
            at.elapsed().as_millis()
        ));
        self.letters.done == LetterMode::On && d.p >= self.letters.sure_done && d.mass >= MASS
    }

    /// The press the letter chooses, where no rule had an answer and before the planner writes one.
    pub(super) async fn letter_picks(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        if matches!(self.letters.pick, LetterMode::Off | LetterMode::Log)
            || !names_one_press(&tr.text)
        {
            return None;
        }
        let els = self
            .px_elements(cancel, rep, Some(Duration::from_secs(5)))
            .await?;
        let list = choices(&els, &tr.text);
        let shown: Vec<String> = list
            .iter()
            .map(|e| {
                let label: String = e.label.chars().take(70).collect();
                format!("{} {label}", e.role.to_lowercase())
            })
            .collect();
        let (app, title) = self.px.front();
        let at = Instant::now();
        let g = trace.stage("letter");
        let p = self
            .planner
            .pick(&tr.text, &format!("{app}, {title}"), &shown)
            .await;
        g.finish();
        let p = p?;
        let e = p.index.and_then(|i| list.get(i)).copied();
        rep.looks.push(format!(
            "letter pick: {} p {:.4} press {:.3} ms {}",
            e.map_or("none".to_string(), |e| format!(
                "{} \"{}\"",
                e.r#ref, e.label
            )),
            p.p,
            p.press,
            at.elapsed().as_millis()
        ));
        let e = e.filter(|e| {
            self.letters.pick == LetterMode::On
                && p.p >= self.letters.sure
                && p.press >= self.letters.sure
                && !unasked_commit(&tr.text, &e.label)
        })?;
        rep.rules.push("letter.pick".into());
        Some(vec![ToolCall::new(
            "ui_click",
            json!({"ref": e.r#ref.clone()}),
        )])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_press_of_a_named_thing_is_put_to_the_letters() {
        for t in [
            "click on the reject everything thing",
            "Uh, could you please press the save option",
            "select dark appearance",
        ] {
            assert!(names_one_press(t), "{t}");
        }
        for t in [
            "click",
            "click on the second link",
            "press the one below Home",
            "click on that",
            "click on Save and close the window",
            "turn the volume down by twenty percent",
            "check show contact photos",
            "scroll down",
            "open Notes",
            "hmm okay",
            "delete all my notes",
        ] {
            assert!(!names_one_press(t), "{t}");
        }
    }

    #[test]
    fn boxes_and_nameless_things_are_no_choices_and_the_order_is_kept() {
        let mut tree =
            String::from("e1 TextField \"Search\" @0,0,100,20\n e2 Button \"\" @0,30,20,20\n");
        for i in 3..90 {
            tree.push_str(&format!(" e{i} Button \"Item {i}\" @0,{},80,20\n", i * 22));
        }
        tree.push_str(" e95 Button \"Reject all\" @0,2200,80,20\n");
        let els = nf_screen::parse_tree(&tree);
        let got = choices(&els, "click on reject everything");
        assert_eq!(got.len(), nf_planner::MOST);
        assert!(got
            .iter()
            .all(|e| e.role == "Button" && !e.label.is_empty()));
        assert_eq!(got.last().unwrap().label, "Reject all");
        assert_eq!(got[0].label, "Item 3");
    }

    #[test]
    fn an_unknown_word_leaves_a_question_off() {
        assert_eq!(LetterMode::named("Shadow"), LetterMode::Shadow);
        assert_eq!(LetterMode::named("on"), LetterMode::On);
        assert_eq!(LetterMode::named("0"), LetterMode::Off);
        assert_eq!(Letters::default().done, LetterMode::Off);
        assert_eq!(Letters::default().pick, LetterMode::Off);
    }
}

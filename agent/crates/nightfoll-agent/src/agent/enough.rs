//! Whether what ran is all that was asked for, told by the request and the act and by no model.
//!
//! After an act the screen is looked at once more, which takes the model about two seconds. Of 277
//! such looks in ten versions of the real-screen trials 15 led to a further act, most of them to a
//! second press nobody wanted. "Open Chrome and go to youtube.com", "switch to the first tab" and
//! "open the second video" are over when that one thing was brought up; a box to fill in, a setting
//! or a second part is not, and is still looked after.

use super::finish::words;
use super::finish::{asking_part, opens_by_double_click, opens_one_thing, order, FILLERS};
use super::*;
use nf_screen::Element;
use std::collections::HashSet;

/// Rules that read a request from its first word to its last and did all of it.
const WHOLE: &[&str] = &["site.launch_browser_then"];

/// Tools that bring something up and leave nothing open.
const BRINGS_UP: &[&str] = &[
    "app_open",
    "app_focus",
    "browser_open_url",
    "browser_tab_new",
    "browser_tab_switch",
];

/// How many things a request asks for, by its commas and joining words: "ten minutes, name it
/// eggs, and start it" are three. Rather too many than too few: one too many costs a look.
fn parts(goal: &str) -> usize {
    asking_part(goal)
        .split([',', ';'])
        .flat_map(|c| {
            words(c)
                .split(|w| {
                    matches!(
                        w.as_str(),
                        "and" | "then" | "with" | "called" | "named" | "but"
                    )
                })
                .map(|p| p.iter().any(|w| !FILLERS.contains(&w.as_str())))
                .collect::<Vec<_>>()
        })
        .filter(|says| *says)
        .count()
        .max(1)
}

/// The words of a request that are numbers: "seven thirty" are two, and may go into two boxes.
fn number_words(goal: &str) -> usize {
    const SAID: &[&str] = &[
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "sixty",
        "seventy",
        "eighty",
        "ninety",
        "half",
        "quarter",
        "hundred",
        "thousand",
    ];
    words(goal)
        .iter()
        .filter(|w| SAID.contains(&w.as_str()) || w.starts_with(|c: char| c.is_ascii_digit()))
        .count()
}

/// "Open the clock to set an alarm" goes on after the opening; "switch to Finder" does not.
fn goes_on(order: &[String]) -> bool {
    // "Take me to GitHub for me".
    let order = match order {
        [rest @ .., a, b] if a == "for" && matches!(b.as_str(), "me" | "us" | "now") => rest,
        all => all,
    };
    let from = order
        .iter()
        .position(|w| w == "to")
        .filter(|i| *i <= 2)
        .map_or(0, |i| i + 1);
    order[from..].iter().any(|w| {
        matches!(
            w.as_str(),
            "to" | "for" | "so" | "because" | "named" | "off" | "out" | "away" | "from"
        )
    })
}

/// A list, a menu, a box or a file that is only selected still waits for something after a press.
pub(super) fn waits(e: &Element, els: &[Element], app: &str) -> bool {
    matches!(
        e.role.as_str(),
        "PopUpButton"
            | "MenuButton"
            | "ComboBox"
            | "DisclosureTriangle"
            // One press may only have selected it.
            | "Row"
            | "Cell"
            | "ListItem"
            | "TextField"
            | "TextArea"
            | "SearchField"
    ) || opens_by_double_click(e, els, app)
}

/// Why nothing can be left to do, or `None` when the screen has to tell. `on` is the control that
/// was pressed last, `els` the screen it was pressed on.
pub(super) fn enough(
    goal: &str,
    rep: &RequestReport,
    on: Option<&Element>,
    els: &[Element],
    app: &str,
) -> Option<&'static str> {
    let last = rep.calls.last()?;
    if rep.rules.iter().any(|r| WHOLE.contains(&r.as_str())) {
        return Some("whole");
    }
    let w = order(asking_part(goal));
    // "Play the first video" and "watch the third one" open it, and it plays.
    let also = w.first().is_some_and(|f| {
        matches!(
            f.as_str(),
            "play" | "watch" | "visit" | "launch" | "return" | "see"
        )
    }) && !w
        .iter()
        .any(|x| matches!(x.as_str(), "and" | "then" | "with" | "called"));
    if !(opens_one_thing(goal) || also) || goes_on(&w) || parts(goal) > 1 {
        return None;
    }
    // "Open the clock ten minutes": the number is for something in the app.
    if last.tool.starts_with("app_") && number_words(goal) > 0 {
        return None;
    }
    if BRINGS_UP.contains(&last.tool.as_str()) {
        return Some("brought up");
    }
    let e = on.filter(|_| last.tool == "ui_click")?;
    let waits = waits(e, els, app);
    // A press on a group or a line of text may have done nothing: "open the last tag" hit the frame
    // round the tags, and the look after it pressed the tag.
    let does = matches!(
        e.role.as_str(),
        "Link" | "Button" | "Tab" | "TabItem" | "RadioButton" | "MenuItem" | "DockItem" | "Icon"
    );
    // The rules counted it out or found it by its name.
    let meant = rep.rules.iter().any(|r| {
        r.starts_with("salience:number")
            || r.starts_with("salience:counted")
            || r.starts_with("salience:last")
            || r.starts_with("salience:exact")
            || r == "salience:close name, the only match"
            || r.starts_with("place.")
    });
    (does && !waits && meant).then_some("pressed it")
}

/// What a look after a step said was missing, and the step that ran for it.
#[derive(Debug, Clone)]
pub(super) struct Last {
    left: String,
    next: String,
    role: String,
    label: String,
    /// The controls that were there before it ran, by role and name.
    had: HashSet<(String, String)>,
}

impl Last {
    pub(super) fn new(
        step: &nf_planner::NextStep,
        on: Option<&Element>,
        list: &[&Element],
    ) -> Self {
        Self {
            left: step.left.to_lowercase(),
            next: step.next.clone(),
            role: on.map(|e| e.role.clone()).unwrap_or_default(),
            label: on.map(|e| e.label.to_lowercase()).unwrap_or_default(),
            had: list.iter().map(|e| named(e)).collect(),
        }
    }

    /// Whether that step was all that was missing. The look named one thing and it was done; it
    /// was only a start when it brought up something to fill in or to pick from. A look names what
    /// comes next, not always all that is open: `acts` steps ran, and a request with more parts
    /// than that is not over.
    pub(super) fn was_all(
        &self,
        goal: &str,
        acts: usize,
        now: &[&Element],
    ) -> Option<&'static str> {
        const WAITS: &[&str] = &[
            "TextField",
            "TextArea",
            "SearchField",
            "ComboBox",
            "PopUpButton",
            "MenuItem",
            "Sheet",
            "Dialog",
        ];
        const WRITES: &[&str] = &["type", "enter", "change", "write", "put", "fill", "set"];
        const ENDS: &[&str] = &[
            "start", "save", "send", "add", "submit", "done", "ok", "book", "create", "set",
            "apply", "confirm", "post", "reply",
        ];
        let left = words(&self.left);
        let several = self.left.contains([',', ';'])
            || left
                .iter()
                .any(|x| matches!(x.as_str(), "then" | "and" | "before" | "after" | "first"));
        let opened = now
            .iter()
            .any(|e| WAITS.contains(&e.role.as_str()) && !self.had.contains(&named(e)));
        if left.is_empty() || several || opened || acts < parts(goal) {
            return None;
        }
        let label = words(&self.label);
        let small = |x: &str| x.len() < 3 && !x.chars().all(|c| c.is_ascii_digit());
        match self.next.as_str() {
            "double_click" if opens_one_thing(goal) => Some("opened"),
            "type"
                if number_words(goal) < 2 && left.iter().any(|x| WRITES.contains(&x.as_str())) =>
            {
                Some("typed")
            }
            "click" => match self.role.as_str() {
                "CheckBox" | "Switch" => Some("switched"),
                "MenuItem" => Some("picked"),
                "Button" | "Link"
                    if label.iter().any(|l| !small(l) && left.contains(l))
                        || label.first().is_some_and(|l| ENDS.contains(&l.as_str())) =>
                {
                    Some("pressed what was left")
                }
                _ => None,
            },
            _ => None,
        }
    }
}

fn named(e: &Element) -> (String, String) {
    (e.role.clone(), e.label.trim().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tell(goal: &str, tool: &str, args: Value, rule: &str) -> Option<&'static str> {
        let els = nf_screen::parse_tree(concat!(
            "e1 Link \"Two otters\" @10,10,40,40\n",
            "e2 PopUpButton \"Quality\" @60,10,40,40\n",
            "e3 Cell \"report.pdf\" @60,60,40,40\n",
            "e4 Group \"Tags: humor open-mind\" @60,90,40,40\n",
        ));
        let mut rep = RequestReport::new("t".into(), goal.into());
        rep.rules.push(rule.into());
        let on = args
            .get("ref")
            .and_then(Value::as_str)
            .and_then(|r| els.iter().find(|e| e.r#ref == r));
        rep.calls.push(ExecutedCall {
            tool: tool.into(),
            args: args.clone(),
            ok: Some(true),
            summary: String::new(),
            error_code: None,
            dry_run: false,
            ms: 0.0,
            snap: None,
            input_route: None,
            on: None,
        });
        enough(goal, &rep, on, &els, "Safari")
    }

    #[test]
    fn one_thing_brought_up_is_all() {
        for (goal, tool, args, rule) in [
            (
                "open Chrome and go to youtube.com",
                "browser_open_url",
                json!({"url": "youtube.com"}),
                "site.launch_browser_then",
            ),
            (
                "switch to the first tab",
                "browser_tab_switch",
                json!({"index": 1}),
                "tab.embedded_ordinal",
            ),
            (
                "uh switch to Finder",
                "app_focus",
                json!({"app": "Finder"}),
                "",
            ),
            (
                "open the second video",
                "ui_click",
                json!({"ref": "e1"}),
                "salience:number 2 of the content list",
            ),
        ] {
            assert!(tell(goal, tool, args, rule).is_some(), "{goal}");
        }
    }

    #[test]
    fn what_may_be_a_start_is_looked_after() {
        for (goal, tool, args, rule) in [
            (
                "open Notes and start a new one",
                "app_open",
                json!({"app": "Notes"}),
                "",
            ),
            (
                "open the clock to set an alarm",
                "app_open",
                json!({"app": "Clock"}),
                "",
            ),
            (
                "set the quality to ten eighty",
                "ui_click",
                json!({"ref": "e1"}),
                "salience:exact label",
            ),
            (
                "open the quality list",
                "ui_click",
                json!({"ref": "e2"}),
                "salience:exact label",
            ),
            (
                "open the third file",
                "ui_click",
                json!({"ref": "e3"}),
                "salience:number 3 of the content list",
            ),
            (
                "take it off my calendar",
                "ui_click",
                json!({"ref": "e1"}),
                "salience:exact label",
            ),
            (
                "start the stopwatch",
                "app_open",
                json!({"app": "Clock"}),
                "",
            ),
            ("show me the otters", "ui_click", json!({"ref": "e1"}), ""),
            (
                "open the clock, ten minutes, start it",
                "app_open",
                json!({"app": "Clock"}),
                "",
            ),
            (
                "open the clock ten minutes",
                "app_open",
                json!({"app": "Clock"}),
                "",
            ),
        ] {
            assert_eq!(tell(goal, tool, args, rule), None, "{goal}");
        }
    }

    fn after(
        left: &str,
        next: &str,
        on: &str,
        before: &str,
        now: &str,
        goal: &str,
    ) -> Option<&'static str> {
        let (b, n) = (nf_screen::parse_tree(before), nf_screen::parse_tree(now));
        let step = nf_planner::NextStep {
            have: String::new(),
            left: left.into(),
            next: next.into(),
            on: 1,
            text: String::new(),
            then: Vec::new(),
        };
        let list: Vec<&Element> = b.iter().collect();
        let e = b.iter().find(|e| e.r#ref == on);
        Last::new(&step, e, &list).was_all(goal, 1, &n.iter().collect::<Vec<_>>())
    }

    const FORM: &str = "e1 TextField \"min\" @10,10,40,40\ne2 Button \"Start\" @60,10,40,40\ne3 PopUpButton \"Room\" @60,60,40,40\ne4 Button \"Add\" @60,90,40,40\ne5 Row \"General\" @0,90,40,40\n";

    #[test]
    fn the_one_thing_that_was_missing_was_done() {
        let full = FORM.replace("\"min\"", "\"min\" =\"4\"");
        for (left, next, on) in [
            ("start it", "click", "e2"),
            ("type 4 into min", "type", "e1"),
            ("open it", "double_click", "e5"),
        ] {
            assert!(
                after(left, next, on, FORM, &full, "open the general one").is_some(),
                "{left}"
            );
        }
    }

    #[test]
    fn a_request_with_more_parts_than_steps_is_looked_after() {
        for (goal, n) in [
            ("um, open the second video, please", 1),
            ("ten minutes, name it eggs, and start it", 3),
            ("last name Okafor and email chidi", 2),
            ("Could you open it? Thanks.", 1),
        ] {
            assert_eq!(parts(goal), n, "{goal}");
        }
        let full = FORM.replace("\"min\"", "\"min\" =\"10\"");
        for goal in [
            "ten minutes, name it eggs",
            "ten minutes and start it",
            "set it for seven thirty",
        ] {
            assert_eq!(
                after("type 10 into min", "type", "e1", FORM, &full, goal),
                None,
                "{goal}"
            );
        }
    }

    #[test]
    fn a_step_that_was_only_a_start_is_looked_after() {
        let menu = format!("{FORM}e9 MenuItem \"Neem\" @60,100,40,40\n");
        let search = format!("{FORM}e9 SearchField \"Search for a city\" @60,100,40,40\n");
        for (left, next, on, now) in [
            ("type 4 into min, then Start", "type", "e1", FORM),
            ("pick the Neem room", "click", "e3", &menu),
            ("add Tokyo", "click", "e4", &search),
            ("start when I log in", "click", "e5", FORM),
            ("find it", "find", "e2", FORM),
            ("", "click", "e2", FORM),
        ] {
            assert_eq!(
                after(left, next, on, FORM, now, "set it up"),
                None,
                "{left}"
            );
        }
    }
}

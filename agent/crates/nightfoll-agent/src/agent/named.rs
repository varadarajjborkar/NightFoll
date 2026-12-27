//! A named thing is clicked only when the click lands on it.
//!
//! "Click on Tanmay" names a thing. A planner or a pointing model asked for a thing that is not on
//! the screen picks another one, and the click would be reported as done. So, for the one click of
//! a plan: when the request says a name, the element about to be clicked carries other words and
//! the name is nowhere on the screen, nothing is clicked and that is said. When exactly one other
//! element carries the whole name, it is clicked instead.

use super::*;
use nf_screen::Element;

/// Words that ask for a click.
const CLICKS: &[&str] = &["click", "tap", "press", "select", "hit", "choose"];
/// Words that make the name say where the control is, not what it is.
const BESIDE: &[&str] = &[
    "for", "of", "next", "under", "above", "below", "beside", "near", "from", "with", "by",
];
/// Colour words: a tree says nothing of them, the screen does.
const COLOURS: &[&str] = &[
    "red", "blue", "green", "orange", "yellow", "pink", "purple", "teal", "black", "white", "grey",
    "gray", "brown",
];

/// What a thing picked by its colour is called.
const THINGS: &[&str] = &[
    "button", "icon", "box", "card", "tile", "square", "circle", "dot", "link", "profile",
    "picture", "image", "folder", "tab", "label", "flag",
];

/// The colour the request picks a thing by ("the blue one").
fn colour(request: &str) -> Option<&'static str> {
    request
        .split(|c: char| !c.is_alphanumeric())
        .find_map(|w| COLOURS.iter().find(|c| w.eq_ignore_ascii_case(c)).copied())
}

/// A click picked by colour and aimed at an element whose words say nothing of it is pointed on
/// the screen instead, where the colour can be seen.
pub(super) fn by_colour(request: &str, calls: &mut [ToolCall], els: &[Element]) -> bool {
    let Some(c) = colour(request) else {
        return false;
    };
    // "The blue bicycle one" where something is called Blue Bicycle: a name, not a colour.
    let said: Vec<String> = request
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let titled = said.windows(2).any(|p| {
        p[0] == c
            && els
                .iter()
                .any(|e| e.label.to_lowercase().contains(&format!("{c} {}", p[1])))
    });
    if titled {
        return false;
    }
    let mut clicks = calls.iter_mut().filter(|c| c.name == "ui_click");
    let (Some(click), None) = (clicks.next(), clicks.next()) else {
        return false;
    };
    let hit = click
        .arguments
        .get("ref")
        .and_then(Value::as_str)
        .and_then(|r| els.iter().find(|e| e.r#ref == r));
    if hit.is_none_or(|e| holds(e, c)) {
        return false;
    }
    // What they called it: the pointing model is unsure of a "button" that is a round picture.
    let kind = said
        .iter()
        .skip_while(|w| *w != c)
        .skip(1)
        .find(|w| {
            !matches!(
                w.as_str(),
                "colour" | "color" | "coloured" | "colored" | "uh" | "um" | "like"
            )
        })
        .filter(|w| THINGS.contains(&w.as_str()))
        .map_or("one", String::as_str);
    click.arguments["ref"] = json!(format!("screen: the {c} {kind}"));
    true
}

/// Capitalised words that are not names of a thing on the screen.
const NOT_A_NAME: &[&str] = &[
    "i", "okay", "ok", "yeah", "yes", "no", "so", "now", "uh", "um", "and", "then", "also",
    "please", "just", "can", "could", "would", "will", "you", "hey", "alright", "go", "ahead",
    "the", "this", "that", "it", "one", "enter", "return", "escape", "tab", "space", "shift",
    "command", "control", "option",
];
/// Containers: what a point lies on when it lies on nothing of its own.
const CONTAINERS: &[&str] = &["Window", "WebArea", "ScrollArea", "Group", "Application"];
/// A tree with fewer named elements says too little about what is on the screen.
const ENOUGH: usize = 5;

/// The names the request asks to click: capitalised words inside a clause, after a click verb.
fn names(request: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut asked = false;
    let mut starts = true;
    for raw in request.split_whitespace() {
        let word = raw.trim_matches(|c: char| !c.is_alphanumeric());
        let low = word.to_lowercase();
        if CLICKS.contains(&low.as_str()) {
            asked = true;
        } else if asked
            && !starts
            && word.chars().count() > 2
            && word.chars().next().is_some_and(char::is_uppercase)
            && !NOT_A_NAME.contains(&low.as_str())
        {
            out.push(low);
        }
        starts = raw.ends_with(['.', '?', '!']);
    }
    // a word heard again is one name
    out.dedup();
    out
}

/// What follows the click word, as said: "click on Terms of use" is "Terms of use".
fn said_after_click(request: &str) -> Option<String> {
    let w: Vec<&str> = request
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect();
    let at = w
        .iter()
        .position(|x| CLICKS.contains(&x.to_lowercase().as_str()))?;
    let rest: Vec<&str> = w[at + 1..]
        .iter()
        .copied()
        .skip_while(|x| ["on", "the", "at"].contains(&x.to_lowercase().as_str()))
        .collect();
    (1..=8).contains(&rest.len()).then(|| rest.join(" "))
}

/// Whether the thing to click is named for a later step: "open the form, fill it in and press Save
/// draft". Before the click word stands an act of its own, so the first click is not that one.
fn named_for_later(request: &str) -> bool {
    /// Acts that come before a click. Finding and going somewhere is part of the click itself.
    const ACTS: &[&str] = &[
        "read", "fill", "write", "type", "enter", "book", "complete", "choose", "select", "open",
        "add", "set", "search", "copy", "paste", "put", "check", "click", "tap", "press",
    ];
    let w: Vec<String> = request
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .collect();
    // The click word the name stands behind.
    let Some(name) = names(request).first().cloned() else {
        return false;
    };
    let Some(at) = w.iter().position(|x| *x == name) else {
        return false;
    };
    let Some(verb) = w[..at].iter().rposition(|x| CLICKS.contains(&x.as_str())) else {
        return false;
    };
    let steps = w[..verb].iter().any(|x| ACTS.contains(&x.as_str()));
    let joined = w[..verb].iter().any(|x| {
        matches!(
            x.as_str(),
            "then" | "and" | "when" | "after" | "once" | "finally"
        )
    });
    steps && joined
}

impl Agent {
    /// Whether the words said after the click word stand as one line in the picture of the
    /// window; if so the click goes to the middle of that line.
    async fn seen_in_picture(
        &self,
        request: &str,
        els: &[Element],
        call: &mut ToolCall,
        cancel: &CancelToken,
    ) -> bool {
        let Some(said) = said_after_click(request) else {
            return false;
        };
        let Some((x, y)) = self.read_off(&format!("\"{said}\""), els, cancel).await else {
            return false;
        };
        let Some(a) = call.arguments.as_object_mut() else {
            return false;
        };
        a.remove("ref");
        a.insert("x".into(), json!(x));
        a.insert("y".into(), json!(y));
        true
    }
}

/// Whether the two words are one, allowing for how a name is heard.
fn heard_as(said: &str, seen: &str) -> bool {
    let n = said.chars().count().min(seen.chars().count());
    said == seen
        || (n >= 4 && (seen.starts_with(said) || said.starts_with(seen)))
        || (n >= 4 && nf_fuzzy::levenshtein(said, seen) <= if n >= 7 { 2 } else { 1 })
}

fn words_of(e: &Element) -> Vec<String> {
    [&e.label, &e.value]
        .iter()
        .flat_map(|t| t.split(|c: char| !(c.is_alphanumeric() || c == '\'')))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn holds(e: &Element, name: &str) -> bool {
    let words = words_of(e);
    words.iter().any(|w| heard_as(name, w)) || words.concat().contains(name)
}

/// What to do with a click.
#[derive(Debug, PartialEq)]
pub(super) enum Named {
    /// It fits, or nothing here can tell.
    Fits,
    /// This other element carries the name.
    Instead(String),
    /// The name is nowhere on the screen.
    Absent(String),
}

/// Judge the click of `call` against the names the request says. `app` says whether a word is
/// the name of an app, which says where and not what.
pub(super) fn judge(
    request: &str,
    call: &ToolCall,
    els: &[Element],
    app: impl Fn(&str) -> bool,
) -> Named {
    // A window's or a page's own name says where, too.
    let place = |n: &str| {
        app(n)
            || els
                .iter()
                .filter(|e| matches!(e.role.as_str(), "Window" | "WebArea"))
                .any(|e| holds(e, n))
    };
    let names: Vec<String> = names(request).into_iter().filter(|n| !place(n)).collect();
    if names.is_empty() {
        return Named::Fits;
    }
    let containers = |e: &&Element| !CONTAINERS.contains(&e.role.as_str());
    let by_ref = call
        .arguments
        .get("ref")
        .and_then(Value::as_str)
        .and_then(|r| els.iter().find(|e| e.r#ref == r));
    let by_point = || {
        let x = call.arguments.get("x")?.as_f64()?.round() as i64;
        let y = call.arguments.get("y")?.as_f64()?.round() as i64;
        els.iter()
            .filter(containers)
            .filter(|e| {
                e.frame
                    .is_some_and(|(l, t, w, h)| x >= l && x <= l + w && y >= t && y <= t + h)
            })
            .min_by_key(|e| e.frame.map_or(i64::MAX, |f| f.2 * f.3))
    };
    // An element with no words of its own (an icon, a canvas) cannot be told apart.
    let Some(hit) = by_ref.or_else(by_point).filter(|e| !words_of(e).is_empty()) else {
        return Named::Fits;
    };
    if names.iter().any(|n| holds(hit, n)) {
        return Named::Fits;
    }
    let on_screen: Vec<&Element> = els
        .iter()
        .filter(containers)
        .filter(|e| names.iter().any(|n| holds(e, n)))
        .collect();
    if on_screen.is_empty() {
        let shown = els.iter().filter(|e| !words_of(e).is_empty()).count();
        return if shown >= ENOUGH {
            Named::Absent(names.join(" "))
        } else {
            Named::Fits
        };
    }
    let beside = request
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .any(|w| BESIDE.contains(&w) || w.ends_with("'s"));
    let whole: Vec<&&Element> = on_screen
        .iter()
        .filter(|e| {
            let lead = e.lead().to_lowercase();
            e.is_actionable() && names.iter().all(|n| lead.contains(n.as_str()))
        })
        .collect();
    match whole.as_slice() {
        [e] if !beside => Named::Instead(e.r#ref.clone()),
        _ => Named::Fits,
    }
}

impl Agent {
    /// See [`by_colour`].
    pub(super) async fn point_by_colour(
        &self,
        request: &str,
        calls: &mut [ToolCall],
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        if self.platform == Platform::Android
            || !self.cfg.perception.enabled
            || colour(request).is_none()
            // "Go to shop.com/find?q=red+hat": the colour is part of an address.
            || super::salience::has_address(&request.to_lowercase())
            // Its colour was measured in the picture of the screen: nothing knows it better.
            // "I am white here" names a side of the game, not the colour of a button.
            || rep
                .rules
                .iter()
                .any(|r| r == "described.colour" || r == "chess.names")
        {
            return;
        }
        let els = self
            .px_elements_req(cancel, rep, None)
            .await
            .unwrap_or_default();
        // "Yeah, the red one": which one is red is measured, as for "select the red one". Only a
        // single hit counts; with none or several the pointing model looks.
        let mut tried = calls.to_vec();
        if by_colour(request, &mut tried, &els) {
            let (route, message, reply) = (rep.route, rep.message.clone(), rep.reply.clone());
            let rules = rep.rules.len();
            let said = nf_screen::spatial::said(request);
            let found = match colour(request) {
                Some(c) => self.of_colour(c, &said, trace, cancel, rep).await,
                None => None,
            };
            if let Some([one]) = found.as_deref() {
                if let Some(c) = calls.iter_mut().find(|c| c.name == "ui_click") {
                    *c = one.clone();
                    return;
                }
            }
            rep.rules.truncate(rules);
            (rep.route, rep.message, rep.reply) = (route, message, reply);
        }
        if by_colour(request, calls, &els) {
            rep.rules.push("colour:pointed".into());
        }
    }

    /// The one place a click of any route is held against the name the user said. `false`: the
    /// name is not on the screen, and that was said.
    pub(super) async fn check_named(
        &self,
        request: &str,
        calls: &mut [ToolCall],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        let first = calls
            .iter()
            .position(|c| !perception::is_read_tool(&c.name));
        let Some(i) = first.filter(|&i| calls[i].name == "ui_click") else {
            return true;
        };
        if self.platform == Platform::Android
            || !self.cfg.perception.enabled
            || names(request).is_empty()
            || named_for_later(request)
            || calls.iter().filter(|c| c.name == "ui_click").count() != 1
        {
            return true;
        }
        let els = self
            .px_elements_req(cancel, rep, None)
            .await
            .unwrap_or_default();
        let apps = self.fast.resolver().apps().clone();
        match judge(request, &calls[i], &els, |n| {
            n == "apple" || apps.resolve(n, false).is_some()
        }) {
            Named::Fits => true,
            Named::Instead(r) => {
                rep.rules.push("named:other_element".into());
                if let Some(a) = calls[i].arguments.as_object_mut() {
                    a.remove("x");
                    a.remove("y");
                    a.insert("ref".into(), json!(r));
                }
                true
            }
            // It was pressed already and is gone since: a menu or the next page is there now.
            Named::Absent(_)
                if rep
                    .calls
                    .iter()
                    .any(|c| c.tool == "ui_click" && c.ok == Some(true)) =>
            {
                rep.rules.push("named:pressed_before".into());
                false
            }
            // Not in the tree, but its words are plain to read in the picture (a canvas, a
            // picture of text): it is pointed at there, as a person would see it.
            Named::Absent(_)
                if self.cfg.pointer.read
                    && self
                        .seen_in_picture(request, &els, &mut calls[i], cancel)
                        .await =>
            {
                rep.rules.push("named:seen_in_picture".into());
                true
            }
            Named::Absent(name) => {
                rep.rules.push("named:absent".into());
                let q =
                    format!("I do not see \"{name}\" on the screen, so I did not click anything.");
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    const CHATS: &str = "e1 Window \"Chats\" @0,0,900,700\n e2 Row \"Priya Sharma | ok\" @0,100,300,60\n e3 Row \"Aryan Sethi | hi\" @0,160,300,60\n e4 Button \"New chat\" @0,20,40,40\n e5 TextField \"Search\" @0,60,300,30\n e6 Button \"\" @400,20,40,40\n e7 Row \"Club | Meher: see you\" @0,220,300,60";

    fn click(r: &str) -> ToolCall {
        ToolCall::new("ui_click", json!({ "ref": r }))
    }

    fn judged(said: &str, call: ToolCall) -> Named {
        judge(said, &call, &parse_tree(CHATS), |n| n == "whatsapp")
    }

    #[test]
    fn a_name_of_a_later_step_does_not_judge_the_first_click() {
        assert!(named_for_later(
            "Read the CV, then fill in the form. When it is complete, press Save draft."
        ));
        assert!(named_for_later("Open the settings and click on Advanced"));
        assert!(!named_for_later("Click on Lighthouse of Alexandria"));
        assert!(!named_for_later("Okay so go down and click on Tanmay"));
    }

    #[test]
    fn the_words_after_the_click_word_are_what_is_seen() {
        assert_eq!(
            said_after_click("click Terms of use").as_deref(),
            Some("Terms of use")
        );
        assert_eq!(
            said_after_click("please click on the Export map.").as_deref(),
            Some("Export map")
        );
        assert_eq!(said_after_click("open the menu"), None);
        assert_eq!(said_after_click("click"), None);
    }

    #[test]
    fn a_thing_picked_by_colour_is_looked_for_on_the_screen() {
        let els = parse_tree(CHATS);
        let mut calls = [click("e4")];
        assert!(by_colour("Uh the blue one.", &mut calls, &els));
        assert_eq!(calls[0].arguments["ref"], "screen: the blue one");
        let mut calls = [click("e4")];
        assert!(by_colour(
            "select the yellow colour profile",
            &mut calls,
            &els
        ));
        assert_eq!(calls[0].arguments["ref"], "screen: the yellow profile");
        let mut calls = [click("e2")];
        assert!(!by_colour("click on Priya", &mut calls, &els));
        assert!(!by_colour("scroll down", &mut [], &els));
    }

    #[test]
    fn a_name_that_is_not_on_the_screen_is_not_clicked() {
        for said in [
            "Could you click on Tanmay?",
            "so tap the Tanmay chat",
            "Yeah, go ahead and select Nisha Verma",
        ] {
            assert!(
                matches!(judged(said, click("e2")), Named::Absent(_)),
                "{said}"
            );
        }
        // the same by a point on a labelled element
        let at = ToolCall::new("ui_click", json!({ "x": 50.0, "y": 120.0 }));
        assert!(matches!(judged("click on Tanmay", at), Named::Absent(_)));
    }

    #[test]
    fn what_carries_the_name_fits_however_it_was_heard() {
        for (said, r) in [
            ("click on Priya", "e2"),
            ("Now click Ryan Sethi.", "e3"),
            ("click on Arian", "e3"),
            ("Click the Search field.", "e5"),
        ] {
            assert_eq!(judged(said, click(r)), Named::Fits, "{said}");
        }
    }

    #[test]
    fn the_one_element_with_the_whole_name_is_clicked_instead() {
        assert_eq!(
            judged("click on Aryan Sethi", click("e2")),
            Named::Instead("e3".into())
        );
        // a control beside the name is not the name
        assert_eq!(
            judged("click the button next to Aryan Sethi", click("e4")),
            Named::Fits
        );
    }

    #[test]
    fn no_name_no_words_or_a_poor_tree_cannot_tell() {
        for said in [
            "click on the new chat button",
            "Click it.",
            "open Tanmay",
            "I said click. Tanmay was there",
            "click the first one in WhatsApp",
            "click the Chats heading",
        ] {
            assert_eq!(judged(said, click("e2")), Named::Fits, "{said}");
        }
        assert_eq!(judged("click on Tanmay", click("e6")), Named::Fits);
        let poor = parse_tree("e1 Window \"Paint\" @0,0,900,700\n e2 Button \"Undo\" @0,0,40,40");
        assert_eq!(
            judge("click on Tanmay", &click("e2"), &poor, |_| false),
            Named::Fits
        );
    }
}

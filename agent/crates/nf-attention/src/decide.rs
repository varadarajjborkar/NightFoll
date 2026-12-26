//! The "open / click / go to / show / play X" ladder: what is on screen first.
//!
//! 1. The user said "app": a launch, the caller's normal path.
//! 2. An exact running app of that name with "open" or "go to": focus the app (the caller's path).
//! 3. A visible element of the attended windows that matches: click it. Two different labels that
//!    fit about equally are a question.
//! 4. Nothing visible, the fast path found no app or site, and X looks like a label: ground it on
//!    the attended window.
//! 5. Otherwise the caller goes on: running app, installed app, then the website.

use crate::ask::{Ask, Verb};
use crate::label::{pick_hits, Hit};
use crate::model::{AppState, Attention};

/// What the fast path made of the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fast {
    /// It resolved to this app.
    App(String),
    /// It resolved to a website.
    Site,
    /// It resolved to nothing (deferred to the planner).
    Nothing,
}

/// The decision.
#[derive(Debug, Clone, PartialEq)]
pub enum OpenPlan {
    /// Click this element of the window `window` (index in [`Attention::windows`]).
    Click(Hit),
    /// Two labels fit about equally.
    Ambiguous(Vec<Hit>),
    /// Find `description` with the grounder on the attended window of `app`.
    Ground {
        /// What to find.
        description: String,
        /// The attended app.
        app: String,
    },
    /// Not for the on-screen route: the normal path (focus, launch, site, planner).
    Continue,
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

/// Whether a name can be a label of a control: one to three plain words.
pub fn looks_like_label(name: &str) -> bool {
    let n = name.split_whitespace().count();
    (1..=3).contains(&n) && name.chars().count() <= 24 && !name.chars().any(|c| c.is_ascii_digit())
}

/// Decide an ask against the attention view.
pub fn plan_open(ask: &Ask, att: &Attention, fast: &Fast) -> OpenPlan {
    if ask.app_word || att.is_empty() {
        return OpenPlan::Continue;
    }
    if let Fast::App(app) = fast {
        let running = matches!(att.app_state(app), AppState::Visible | AppState::Running);
        let exact = squash(app) == squash(&ask.name)
            || squash(app).trim_start_matches("google") == squash(&ask.name);
        if running && exact && matches!(ask.verb, Verb::Open | Verb::GoTo) {
            return OpenPlan::Continue;
        }
    }
    let mut hits = att.find_visible(&ask.name);
    // "on YouTube": prefer the windows that carry that word.
    if let Some(scope) = ask.scope.as_deref() {
        let s = squash(scope);
        let scoped: Vec<usize> = att
            .windows()
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                w.is_visible() && (squash(&w.app).contains(&s) || squash(&w.title).contains(&s))
            })
            .map(|(i, _)| i)
            .collect();
        if !scoped.is_empty() {
            let narrowed: Vec<Hit> = hits
                .iter()
                .filter(|h| scoped.contains(&h.window))
                .cloned()
                .collect();
            if !narrowed.is_empty() {
                hits = narrowed;
            }
        }
    }
    // A site the fast path found is only replaced by a label that matches it closely.
    if *fast == Fast::Site {
        hits.retain(|h| h.score >= crate::label::score::PLURAL);
    }
    // "Open YouTube Music" is that app, not a link of the same name in a window behind the front one.
    if let (Fast::App(app), Verb::Open | Verb::GoTo) = (fast, ask.verb) {
        if squash(app) == squash(&ask.name) {
            let at = att.attended().map(|w| w.id);
            hits.retain(|h| att.windows().get(h.window).map(|w| w.id) == at);
        }
    }
    match pick_hits(hits) {
        Ok(Some(h)) => return OpenPlan::Click(h),
        Err(c) => return OpenPlan::Ambiguous(c),
        Ok(None) => {}
    }
    let may_ground = matches!(ask.verb, Verb::Open | Verb::Click | Verb::GoTo | Verb::Show);
    if *fast == Fast::Nothing && may_ground && looks_like_label(&ask.name) {
        if let Some(w) = att.attended() {
            return OpenPlan::Ground {
                description: ask.name.clone(),
                app: w.app.clone(),
            };
        }
    }
    OpenPlan::Continue
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::parse_ask;
    use crate::model::{Inputs, Snapshot};
    use serde_json::json;

    fn att(running: &[&str], tree: &str) -> Attention {
        Attention::build(
            Snapshot::from_value(&json!({
                "front": {"app": "Terminal"},
                "windows": [
                    {"id": 1, "app": "Terminal", "title": "nightfoll", "x": 0, "y": 0, "w": 500, "h": 300, "visible": 1.0, "focused": true},
                    {"id": 2, "app": "Google Chrome", "title": "YouTube", "x": 0, "y": 0, "w": 1200, "h": 800, "visible": 0.8}
                ],
                "trees": [{"window": 2, "tree": tree}],
            })),
            Inputs {
                host_apps: vec!["Terminal".into()],
                running: running.iter().map(|s| s.to_string()).collect(),
                installed: vec!["Spotify".into(), "Messages".into()],
                ..Inputs::default()
            },
        )
    }

    const YT: &str = "e1 Link \"Home\" @0,100,200,40\ne2 Link \"Shorts\" @0,140,200,40\ne3 Link \"Subscriptions\" @0,180,200,40\ne4 Link \"Messages\" @0,220,200,40";

    fn plan(text: &str, a: &Attention, fast: Fast) -> OpenPlan {
        plan_open(&parse_ask(text).unwrap(), a, &fast)
    }

    #[test]
    fn shots_clicks_the_visible_shorts_instead_of_launching_or_typing() {
        let a = att(&["Terminal", "Google Chrome"], YT);
        for t in [
            "Now please open shots.",
            "Please open shots on the screen.",
            "Could you please open shots on YouTube?",
            "Uh could you please open shorts on YouTube?",
            "Could you please open shorts S-H-O-R-T S on that?",
            "click on shorts",
        ] {
            match plan(t, &a, Fast::Nothing) {
                OpenPlan::Click(h) => assert_eq!(h.r#ref, "e2", "{t}"),
                x => panic!("{t}: {x:?}"),
            }
        }
        match plan("open subscriptions", &a, Fast::Nothing) {
            OpenPlan::Click(h) => assert_eq!(h.r#ref, "e3"),
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn a_running_app_of_that_exact_name_is_focused_not_clicked() {
        let a = att(&["Terminal", "Google Chrome", "Messages"], YT);
        assert_eq!(
            plan("open messages", &a, Fast::App("Messages".into())),
            OpenPlan::Continue
        );
        // not running: the visible link wins (demo v3: Messages launched from the Instagram page)
        let a = att(&["Terminal", "Google Chrome"], YT);
        assert!(matches!(
            plan("open messages", &a, Fast::App("Messages".into())),
            OpenPlan::Click(_)
        ));
        // the user said app
        assert_eq!(
            plan("open the messages app", &a, Fast::App("Messages".into())),
            OpenPlan::Continue
        );
        // an app that is on no page is launched
        assert_eq!(
            plan("open spotify", &a, Fast::App("Spotify".into())),
            OpenPlan::Continue
        );
    }

    #[test]
    fn an_app_of_that_exact_name_comes_before_a_link_in_a_window_behind() {
        let a = Attention::build(
            Snapshot::from_value(&json!({
                "front": {"app": "Code"},
                "windows": [
                    {"id": 1, "app": "Code", "title": "nightfall", "x": 90, "y": 30, "w": 1200, "h": 780, "visible": 1.0, "focused": true},
                    {"id": 2, "app": "Helium", "title": "Some video", "x": 0, "y": 30, "w": 1440, "h": 780, "visible": 0.2}
                ],
                "trees": [{"window": 2, "tree": "e4 Link \"YouTube Music\" @1300,300,120,30"}],
            })),
            Inputs {
                running: vec!["Code".into(), "Helium".into()],
                installed: vec!["YouTube Music".into()],
                ..Inputs::default()
            },
        );
        assert_eq!(
            plan("open youtube music", &a, Fast::App("YouTube Music".into())),
            OpenPlan::Continue
        );
    }

    #[test]
    fn an_unknown_name_with_nothing_visible_goes_to_the_grounder_but_apps_and_sites_do_not() {
        let a = att(&["Terminal", "Google Chrome"], YT);
        match plan("open the trending", &a, Fast::Nothing) {
            OpenPlan::Ground { description, app } => {
                assert_eq!(description, "trending");
                assert_eq!(app, "Google Chrome");
            }
            x => panic!("{x:?}"),
        }
        assert_eq!(plan("open trending", &a, Fast::Site), OpenPlan::Continue);
        assert_eq!(
            plan("play despacito", &a, Fast::Nothing),
            OpenPlan::Continue
        );
        // only the terminal visible: nothing to ground on
        let only_host = Attention::build(
            Snapshot::from_value(&json!({"front": {"app": "Terminal"}, "windows": [
                {"id": 1, "app": "Terminal", "title": "x", "x": 0, "y": 0, "w": 500, "h": 300, "visible": 1.0, "focused": true}]})),
            Inputs {
                host_apps: vec!["Terminal".into()],
                ..Inputs::default()
            },
        );
        assert_eq!(
            plan("open trending", &only_host, Fast::Nothing),
            OpenPlan::Continue
        );
    }

    #[test]
    fn a_site_the_fast_path_found_is_replaced_only_by_a_close_label() {
        let a = att(
            &["Terminal", "Google Chrome"],
            "e1 Link \"YouTube\" @0,0,100,40",
        );
        assert!(matches!(
            plan("open youtube", &a, Fast::Site),
            OpenPlan::Click(_)
        ));
        let loose = att(
            &["Terminal", "Google Chrome"],
            "e1 Link \"Youtub\" @0,0,100,40",
        );
        assert_eq!(plan("open youtube", &loose, Fast::Site), OpenPlan::Continue);
    }

    #[test]
    fn the_scope_word_picks_the_window() {
        let a = Attention::build(
            Snapshot::from_value(&json!({
                "front": {"app": "Terminal"},
                "windows": [
                    {"id": 1, "app": "Safari", "title": "Docs", "x": 0, "y": 0, "w": 900, "h": 700, "visible": 0.9},
                    {"id": 2, "app": "Google Chrome", "title": "YouTube", "x": 0, "y": 0, "w": 900, "h": 700, "visible": 0.6}
                ],
                "trees": [
                    {"window": 1, "tree": "e1 Link \"Shorts\" @0,0,100,40"},
                    {"window": 2, "tree": "e2 Link \"Shorts\" @0,0,100,40"}
                ],
            })),
            Inputs::default(),
        );
        match plan("open shorts on youtube", &a, Fast::Nothing) {
            OpenPlan::Click(h) => assert_eq!(h.r#ref, "e2"),
            x => panic!("{x:?}"),
        }
    }
}

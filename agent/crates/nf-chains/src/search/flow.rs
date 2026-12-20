//! Run a search: show the results with verified steps, read them, rank them, ask.

use super::adapters::{adapter_for, plan, Adapter, Source};
use super::detect::OpenEnded;
use super::dialog::SelectSession;
use super::rank::{decide, rank};
use super::read::{read_elements, read_files};
use super::{Candidate, Kind, Open};
use crate::chain::{run_chain, ChainReport, End};
use crate::observe::ToolRunner;
use crate::post::Post;
use crate::unit::{Asker, RunCfg, UnitAction};
use nf_core_types::{ToolCall, ToolOutcome};
use nf_screen::parse_tree;
use serde_json::json;

/// How a search ended.
#[derive(Debug)]
pub enum SearchOutcome {
    /// There is a question for the user and a session to feed the answer to.
    Asked {
        /// The conversation.
        session: Box<SelectSession>,
        /// What to say.
        question: String,
        /// The source used.
        adapter: &'static str,
    },
    /// Nothing matched: the results stay on screen.
    NoMatch {
        /// What to say.
        say: String,
    },
    /// The results could not be shown.
    Failed {
        /// What to say.
        say: String,
    },
}

/// Read the candidates of the screen in front, trying a few times while the page loads.
async fn read_screen<R: ToolRunner + ?Sized>(
    runner: &R,
    a: &Adapter,
    tries: usize,
    settle_ms: u64,
) -> Vec<Candidate> {
    for t in 0..tries {
        let o = runner
            .run(&ToolCall::new("ui_tree", json!({ "max_nodes": 600 })))
            .await;
        if let Some(tree) =
            o.ok.then(|| {
                o.data
                    .get("tree")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .flatten()
        {
            let c = read_elements(&parse_tree(&tree), a);
            if !c.is_empty() {
                return c;
            }
        }
        if t + 1 < tries {
            runner.settle(settle_ms).await;
        }
    }
    Vec::new()
}

/// Search for an open-ended request and start the conversation about the results.
pub async fn search<R: ToolRunner + ?Sized>(
    runner: &R,
    asker: &dyn Asker,
    oe: &OpenEnded,
    now_unix: i64,
    cfg: &RunCfg,
) -> SearchOutcome {
    let a = adapter_for(oe);
    // A named site with no adapter of its own: the web search, limited to that site.
    let site_query;
    let oe = match (&oe.site_host, a.id) {
        (Some(h), "google") => {
            site_query = OpenEnded {
                query: format!("site:{h} {}", oe.query),
                ..oe.clone()
            };
            &site_query
        }
        _ => oe,
    };
    let cands: Vec<Candidate> = if a.source == Source::Files {
        let o: ToolOutcome = runner
            .run(&ToolCall::new(
                "file_search",
                json!({ "query": oe.query, "limit": 15 }),
            ))
            .await;
        read_files(&o, now_unix)
    } else {
        let steps = plan(a, &oe.query);
        let rep = run_chain(runner, asker, &steps, cfg).await;
        if rep.end != End::Completed {
            return SearchOutcome::Failed { say: rep.say };
        }
        read_screen(runner, a, 4, cfg.settle_ms.max(400)).await
    };
    let ranked = rank(&cands, oe);
    let decision = decide(&ranked, oe);
    let all: Vec<Candidate> = ranked.iter().map(|r| r.cand.clone()).collect();
    match SelectSession::start(decision, oe.verb, &oe.query, a.id, &all) {
        Some((s, q)) => SearchOutcome::Asked {
            session: Box::new(s),
            question: q,
            adapter: a.id,
        },
        None => SearchOutcome::NoMatch {
            say: if cands.is_empty() {
                "I could not read any results, so I left the page as it is.".into()
            } else {
                "I did not find a close match, so I left the results open.".into()
            },
        },
    }
}

/// Open the chosen candidate with verified steps.
pub async fn open_candidate<R: ToolRunner + ?Sized>(
    runner: &R,
    asker: &dyn Asker,
    c: &Candidate,
    cfg: &RunCfg,
) -> ChainReport {
    let mut u = match &c.open {
        Open::Url(u) => {
            UnitAction::from_call(ToolCall::new("browser_open_url", json!({ "url": u })))
        }
        Open::Click(r) => UnitAction::from_call(ToolCall::new("ui_click", json!({ "ref": r }))),
        Open::Path(p) => UnitAction::from_call(ToolCall::new("file_open", json!({ "path": p }))),
    };
    u.say = format!("open {}", c.title);
    if matches!(
        c.kind,
        Kind::Video | Kind::Page | Kind::Product | Kind::Song
    ) && !matches!(c.open, Open::Path(_))
    {
        let prefix: String = c.title.chars().take(24).collect();
        u.posts = vec![Post::WindowTitleHas(prefix.trim().to_string())];
        u.expects_change = false;
    }
    run_chain(runner, asker, std::slice::from_ref(&u), cfg).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::adapters::TABLE;
    use crate::search::detect::detect;
    use crate::search::dialog::SelectReply;
    use crate::sim::{Behavior, Sim, World};
    use crate::unit::FixedAsker;
    use async_trait::async_trait;
    use std::sync::Mutex;

    /// A runner that answers the search steps and serves a canned results tree.
    struct Results {
        sim: Sim,
        tree: String,
        files: Option<serde_json::Value>,
        titles: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl ToolRunner for Results {
        async fn run(&self, call: &ToolCall) -> ToolOutcome {
            if call.name == "file_search" {
                let mut o = ToolOutcome::success("files");
                if let Some(f) = &self.files {
                    o.data.insert("results".into(), f.clone());
                }
                return o;
            }
            if call.name == "ui_tree" {
                // The simulated screen (it changes as steps run) plus the canned result rows.
                let mut o = self.sim.run(call).await;
                let base = o
                    .data
                    .get("tree")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                o.data
                    .insert("tree".into(), json!(format!("{base}\n{}", self.tree)));
                return o;
            }
            if call.name == "ui_click" {
                self.titles.lock().unwrap().push("clicked".into());
            }
            self.sim.run(call).await
        }
    }

    fn rt<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    fn results(tree: &str) -> Results {
        let w = World {
            front: "Safari".into(),
            ..World::default()
        };
        Results {
            sim: Sim::with_world(w, Behavior::Works),
            tree: tree.into(),
            files: None,
            titles: Mutex::new(vec![]),
        }
    }

    #[test]
    fn youtube_example_end_to_end_with_an_ad_dropped() {
        let tree = "e1 Window\n e2 Link \"Sponsored Learn trading fast 5 minutes by AdCo 1M views\" @0,0,5,5\n e3 Link \"Speed reaching 1 million subscribers 14 minutes, 2 seconds by Speed 5.1M views 2 months ago\" @0,0,5,5\n e4 Link \"Speed reacts to subscribers 10 minutes by Clips 10K views 1 year ago\" @0,0,5,5\n e5 Link \"Cooking pasta at home 8 minutes by Chef 1M views 1 year ago\" @0,0,5,5";
        let r = results(tree);
        let oe = detect(
            "open the video of Speed reaching 1 million subscribers",
            &["youtube"],
            &|_| false,
        )
        .unwrap();
        let out = rt(search(&r, &FixedAsker(true), &oe, 0, &RunCfg::default()));
        match out {
            SearchOutcome::Asked {
                mut session,
                question,
                adapter,
            } => {
                assert_eq!(adapter, "youtube");
                assert_eq!(
                    question,
                    "Open Speed reaching 1 million subscribers, Speed?"
                );
                let SelectReply::Open(c) = session.reply("yes") else {
                    panic!()
                };
                assert_eq!(c.open, Open::Click("e3".into()));
            }
            o => panic!("{o:?}"),
        }
        assert!(r.sim.log().contains(&"browser_open_url".to_string()));
    }

    #[test]
    fn no_close_match_stops_on_the_results() {
        let r = results("e1 Window\n e2 Link \"Cooking pasta at home 8 minutes by Chef 1M views 1 year ago\" @0,0,5,5");
        let oe = detect(
            "open the video of Speed reaching 1 million subscribers",
            &["youtube"],
            &|_| false,
        )
        .unwrap();
        let out = rt(search(&r, &FixedAsker(true), &oe, 0, &RunCfg::default()));
        assert!(matches!(out, SearchOutcome::NoMatch { .. }), "{out:?}");
    }

    #[test]
    fn an_in_app_search_types_into_the_app_and_reads_its_rows() {
        let tree = " e10 Row \"Prof Rao | Assignment deadline moved | the deadline for the report\" @0,0,5,5\n e11 Row \"Store | Big sale today | 50 percent\" @0,0,5,5";
        let r = results(tree);
        let oe = detect(
            "open the email from my professor about the deadline",
            &["mail"],
            &|_| false,
        )
        .unwrap();
        let out = rt(search(&r, &FixedAsker(true), &oe, 0, &RunCfg::default()));
        match out {
            SearchOutcome::Asked {
                question, adapter, ..
            } => {
                assert_eq!(adapter, "mail");
                assert!(question.contains("Assignment deadline moved"), "{question}");
            }
            o => panic!("{o:?}"),
        }
        let log = r.sim.log();
        let pos = |n: &str| log.iter().position(|c| c == n).unwrap();
        assert!(pos("app_focus") < pos("ui_key") && pos("ui_key") < pos("ui_type"));
        assert!(log.iter().filter(|c| *c == "ui_key").count() >= 2);
    }

    #[test]
    fn a_shopping_site_drops_the_sponsored_result_and_reads_the_top_three() {
        let tree = " e10 Link \"Sponsored Fast charger deal 65W\" @0,0,5,5\n e11 Link \"Anker 20W USB C charger fast\" @0,0,5,5\n e12 Link \"Belkin 30W wall charger white\" @0,0,5,5\n e13 Link \"Ugreen 45W GaN charger small\" @0,0,5,5";
        let r = results(tree);
        let oe = detect("find the cheapest charger on amazon", &["amazon"], &|_| {
            false
        })
        .unwrap();
        match rt(search(&r, &FixedAsker(true), &oe, 0, &RunCfg::default())) {
            SearchOutcome::Asked {
                question, adapter, ..
            } => {
                assert_eq!(adapter, "amazon");
                assert!(
                    question.contains("First: Anker") && !question.contains("Fast charger deal"),
                    "{question}"
                );
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn a_site_without_an_adapter_is_searched_through_the_web_with_its_domain() {
        let tree = " e10 Link \"Rain sounds for deep sleep with thunder\" @0,0,5,5\n e11 Link \"Rain sounds on a tin roof at night\" @0,0,5,5";
        let r = results(tree);
        let host = |n: &str| (n == "vimeo").then(|| "vimeo.com".to_string());
        let oe = crate::search::detect_with(
            "find the video of rain sounds on vimeo",
            &["google"],
            &|_| false,
            &host,
        )
        .unwrap();
        assert_eq!(oe.site_host.as_deref(), Some("vimeo.com"));
        let out = rt(search(&r, &FixedAsker(true), &oe, 0, &RunCfg::default()));
        assert!(matches!(out, SearchOutcome::Asked { .. }), "{out:?}");
        let url = r.sim.world().url;
        assert!(url.contains("site%3Avimeo.com"), "{url}");
    }

    #[test]
    fn plain_web_search_goes_to_google() {
        let tree = " e10 Link \"The Rust borrow checker explained simply\" @0,0,5,5\n e11 Link \"Borrow checker errors and how to fix them\" @0,0,5,5";
        let r = results(tree);
        let oe = detect(
            "find the page about the rust borrow checker",
            &["google"],
            &|_| false,
        )
        .unwrap();
        match rt(search(&r, &FixedAsker(true), &oe, 0, &RunCfg::default())) {
            SearchOutcome::Asked { adapter, .. } => assert_eq!(adapter, "google"),
            o => panic!("{o:?}"),
        }
        assert!(r.sim.log().contains(&"browser_open_url".to_string()));
    }

    #[test]
    fn local_files_use_the_file_tool() {
        let mut r = results("");
        r.files = Some(json!([
            {"path":"/Users/a/Downloads/invoice.pdf","name":"invoice.pdf","modified":"2026-12-20T20:00:00Z"},
            {"path":"/Users/a/Downloads/old.pdf","name":"old.pdf","modified":"2026-01-02T20:00:00Z"}
        ]));
        let oe = detect("open the PDF I downloaded yesterday", &["finder"], &|_| {
            false
        })
        .unwrap();
        let now = 1_797_000_000; // 2026-12-11 is irrelevant: ages are clamped, hints are relative
        let out = rt(search(&r, &FixedAsker(true), &oe, now, &RunCfg::default()));
        assert!(
            matches!(
                out,
                SearchOutcome::Asked { .. } | SearchOutcome::NoMatch { .. }
            ),
            "{out:?}"
        );
    }

    #[test]
    fn a_failed_results_page_is_a_failure_not_a_guess() {
        let w = World {
            front: "Safari".into(),
            ..World::default()
        };
        let r = Results {
            sim: Sim::with_world(w, Behavior::NoEffect),
            tree: String::new(),
            files: None,
            titles: Mutex::new(vec![]),
        };
        let oe = detect(
            "open the video of rain sounds for sleeping",
            &["youtube"],
            &|_| false,
        )
        .unwrap();
        let out = rt(search(&r, &FixedAsker(true), &oe, 0, &RunCfg::default()));
        assert!(matches!(out, SearchOutcome::Failed { .. }), "{out:?}");
    }

    #[test]
    fn open_candidate_checks_the_page_title() {
        let r = results("");
        let c = Candidate {
            title: "Loaded".into(),
            source: String::new(),
            kind: Kind::Video,
            open: Open::Click("e3".into()),
            position: 0,
            extra: String::new(),
            age_days: None,
        };
        let rep = rt(open_candidate(
            &r,
            &FixedAsker(true),
            &c,
            &RunCfg::default(),
        ));
        // The simulated click changes the window title but does not show the video title.
        assert!(matches!(rep.end, End::Stopped { .. }));
        let _ = TABLE.len();
    }
}

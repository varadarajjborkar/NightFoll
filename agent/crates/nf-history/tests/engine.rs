//! The diary, the segmenter and the gate through the public API only.

use nf_config::HistoryConfig;
use nf_history::eval::NOW;
use nf_history::{Decision, Gate, History, Obs, Status};

const MIN: i64 = 60;

fn cfg() -> HistoryConfig {
    HistoryConfig {
        enabled: true,
        ..HistoryConfig::default()
    }
}

fn hist() -> History {
    History::in_memory(&cfg()).unwrap()
}

fn chrome(ts: i64, title: &str, url: &str) -> Obs {
    Obs::window(ts, "Google Chrome", title).with_url(url)
}

/// A session in Chrome on one site, one event every `step` minutes.
fn session(h: &mut History, from: i64, n: i64, step: i64, url: &str) -> i64 {
    let mut id = 0;
    for i in 0..n {
        id = h
            .observe(&chrome(from + i * step * MIN, &format!("Page {i}"), url))
            .unwrap()
            .unwrap();
    }
    id
}

#[test]
fn events_keep_only_what_may_be_stored() {
    let mut h = hist();
    h.observe(&chrome(
        NOW,
        "Inbox",
        "https://user:pw@www.Example.com:8443/a/b?token=abc#frag",
    ))
    .unwrap();
    h.observe(&Obs::request(NOW + 5, "my password is hunter2"))
        .unwrap();
    let ev = h.store().recent_events(10).unwrap();
    let all = format!("{ev:?}");
    for leak in ["token", "frag", "pw@", "8443", "hunter2"] {
        assert!(!all.contains(leak), "{leak} leaked: {all}");
    }
    assert!(all.contains("example.com") && all.contains("[hidden]"));
}

#[test]
fn an_idle_gap_ends_an_episode_and_a_topic_change_splits_it() {
    let mut h = hist();
    let a = session(&mut h, NOW - 300 * MIN, 5, 5, "https://arxiv.org/abs/1");
    // same site, short gap: same episode
    let a2 = h
        .observe(&chrome(NOW - 270 * MIN, "More", "https://arxiv.org/abs/2"))
        .unwrap()
        .unwrap();
    assert_eq!(a, a2);
    // another site in the same app is a topic change
    let b = h
        .observe(&chrome(
            NOW - 268 * MIN,
            "Shoes",
            "https://shop.example.org/x",
        ))
        .unwrap()
        .unwrap();
    assert_ne!(a, b);
    let first = h.store().episode(a).unwrap().unwrap();
    assert_eq!(first.state(), Status::Suspended);
    assert!(first.open_loop, "20 minutes of work is unfinished business");
    // a long silence ends the shop episode, which was too short to matter
    let c = h
        .observe(&Obs::window(NOW - 100 * MIN, "Notes", "Todo"))
        .unwrap()
        .unwrap();
    let shop = h.store().episode(b).unwrap().unwrap();
    assert_ne!(b, c);
    assert_eq!(shop.state(), Status::Abandoned);
    assert!(!shop.open_loop);
}

#[test]
fn a_short_detour_folds_back_into_the_task() {
    let mut h = hist();
    let a = session(&mut h, NOW - 100 * MIN, 8, 3, "https://arxiv.org/abs/1");
    let t = NOW - 100 * MIN + 8 * 3 * MIN;
    h.observe(&Obs::window(t, "Slack", "general")).unwrap();
    let back = h
        .observe(&chrome(t + MIN, "Back", "https://arxiv.org/abs/9"))
        .unwrap()
        .unwrap();
    assert_eq!(a, back, "the Slack visit must not split the research");
    assert_eq!(h.store().counts().unwrap().1, 1, "no stray episode is left");
}

#[test]
fn a_task_is_resumed_hours_later_by_sharing_a_site() {
    let mut h = hist();
    let a = session(&mut h, NOW - 600 * MIN, 8, 5, "https://arxiv.org/abs/1");
    h.observe(&Obs::window(NOW - 400 * MIN, "Slack", "general"))
        .unwrap();
    h.observe(&Obs::window(NOW - 200 * MIN, "Notes", "todo"))
        .unwrap();
    let back = h
        .observe(&chrome(
            NOW - 10 * MIN,
            "Paper again",
            "https://arxiv.org/abs/1",
        ))
        .unwrap()
        .unwrap();
    assert_eq!(a, back);
    let e = h.store().episode(a).unwrap().unwrap();
    assert_eq!(e.state(), Status::Active);
    assert_eq!(e.resumes, 1);
    assert_eq!(h.store().link_count(a, "resumed_from").unwrap(), 1);
}

#[test]
fn the_same_app_alone_does_not_resume_a_task() {
    let mut h = hist();
    let a = session(&mut h, NOW - 600 * MIN, 8, 5, "https://arxiv.org/abs/1");
    let b = h
        .observe(&Obs::window(NOW - 100 * MIN, "Google Chrome", "New Tab"))
        .unwrap()
        .unwrap();
    assert_ne!(a, b);
}

#[test]
fn private_windows_and_password_managers_are_never_recorded() {
    let mut h = hist();
    assert_eq!(
        h.observe(&Obs::window(NOW, "1Password 7", "Vault"))
            .unwrap(),
        None
    );
    assert_eq!(
        h.observe(&Obs::window(NOW, "Safari", "Bank - Private Browsing"))
            .unwrap(),
        None
    );
    assert_eq!(h.store().counts().unwrap(), (0, 0));
}

#[test]
fn the_diary_survives_a_restart_and_can_be_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ctx").join("history.db");
    let mut h = History::open(&cfg(), &path).unwrap();
    session(&mut h, NOW - 50 * MIN, 5, 5, "https://arxiv.org/abs/1");
    let cur = h.current_episode().unwrap();
    drop(h);
    let mut h = History::open(&cfg(), &path).unwrap();
    assert_eq!(h.current_episode(), Some(cur));
    assert!(h.store().counts().unwrap().0 >= 5);
    h.clear().unwrap();
    assert_eq!(h.store().counts().unwrap(), (0, 0));
    assert_eq!(h.current_episode(), None);
}

#[test]
fn forget_the_last_hour_keeps_what_came_before() {
    let mut h = hist();
    session(&mut h, NOW - 300 * MIN, 5, 5, "https://arxiv.org/abs/1");
    h.observe(&Obs::window(NOW - 20 * MIN, "Notes", "secret plans"))
        .unwrap();
    let n = h.forget_last(NOW, 60 * MIN).unwrap();
    assert!(n >= 1);
    let left = format!("{:?}", h.store().recent_events(50).unwrap());
    assert!(!left.contains("secret plans") && left.contains("Page 0"));
}

#[test]
fn retention_deletes_old_events_and_episodes() {
    let mut c = cfg();
    c.event_days = 1;
    c.retention_days = 3;
    let mut h = History::in_memory(&c).unwrap();
    session(&mut h, NOW - 10 * 86_400, 4, 5, "https://old.example.org/a");
    session(&mut h, NOW - 2 * 86_400, 4, 5, "https://mid.example.org/a");
    session(&mut h, NOW - 30 * MIN, 4, 5, "https://new.example.org/a");
    let (ev, ep) = h.prune(NOW).unwrap();
    assert!(ev >= 8, "events older than a day go: {ev}");
    assert_eq!(ep, 1, "only the ten day old episode outlives its retention");
    assert!(h.store().recent_events(100).unwrap().len() <= 4);
}

#[test]
fn nothing_is_injected_without_a_cue() {
    let mut h = hist();
    session(&mut h, NOW - 300 * MIN, 8, 5, "https://arxiv.org/abs/1");
    h.observe(&Obs::window(NOW - 100 * MIN, "Notes", "todo"))
        .unwrap();
    for r in [
        "open apple.com",
        "open Chrome",
        "volume down",
        "open budget.xlsx",
    ] {
        let (d, c) = h.decide(r, NOW, Gate::default()).unwrap();
        assert!(matches!(d, Decision::Nothing(_)), "{r}: {d:?}");
        assert!(c.is_empty(), "no candidates are even gathered for {r}");
    }
    let inj = h.context("open apple.com", NOW).unwrap();
    assert!(inj.text().is_empty() && inj.tokens == 0, "{:?}", inj.text());
}

#[test]
fn the_apple_trap_injects_nothing() {
    let mut h = hist();
    h.observe(&Obs::request(
        NOW - 300 * MIN,
        "I ate an apple, please open Chrome",
    ))
    .unwrap();
    h.observe(&chrome(
        NOW - 299 * MIN,
        "New Tab",
        "https://www.google.com/",
    ))
    .unwrap();
    h.observe(&Obs::window(NOW - 100 * MIN, "Notes", "todo"))
        .unwrap();
    for r in [
        "open apple.com",
        "open the Apple Music app",
        "go to apple.com/store",
    ] {
        let inj = h.context(r, NOW).unwrap();
        assert!(matches!(inj.decision, Decision::Nothing(_)), "{r}");
        assert!(inj.card.is_empty(), "{r}");
    }
}

#[test]
fn continue_that_offers_the_unfinished_task_with_a_small_card() {
    let mut h = hist();
    h.observe(&Obs::request(
        NOW - 400 * MIN,
        "open the PagedAttention paper on arxiv",
    ))
    .unwrap();
    session(
        &mut h,
        NOW - 395 * MIN,
        12,
        9,
        "https://arxiv.org/abs/2309.06180",
    );
    h.observe(&Obs::window(NOW - 200 * MIN, "Slack", "general"))
        .unwrap();
    let inj = h.context("continue that", NOW).unwrap();
    let Decision::Inject { card, .. } = &inj.decision else {
        panic!("{:?}", inj.decision);
    };
    assert!(card.contains("arxiv.org/abs/2309.06180"), "{card}");
    assert!(
        card.contains("PagedAttention"),
        "goal is the user's request: {card}"
    );
    assert!(
        nf_context::est_tokens(card) <= 300,
        "{}",
        nf_context::est_tokens(card)
    );
    assert!(inj.tokens <= 900);
}

#[test]
fn a_close_second_makes_the_host_ask() {
    let mut h = hist();
    session(&mut h, NOW - 500 * MIN, 8, 5, "https://arxiv.org/abs/1");
    session(&mut h, NOW - 300 * MIN, 8, 5, "https://shop.example.org/x");
    h.observe(&Obs::window(NOW - 100 * MIN, "Notes", "todo"))
        .unwrap();
    let inj = h.context("continue that", NOW).unwrap();
    let q = inj.question().expect("two unfinished tasks: ask");
    assert!(q.starts_with("Do you mean") && q.contains(" or "), "{q}");
    assert!(inj.card.is_empty(), "a question injects no card");
    // naming one of them decides
    let inj = h.context("back to the arxiv one", NOW).unwrap();
    assert!(
        matches!(inj.decision, Decision::Inject { .. }),
        "{:?}",
        inj.decision
    );
}

#[test]
fn a_finished_task_is_not_offered_unless_named() {
    let mut h = hist();
    h.observe(
        &Obs::window(NOW - 500 * MIN, "Xcode", "Planner.swift").with_file("/dev/Planner.swift"),
    )
    .unwrap();
    for i in 1..8 {
        h.observe(
            &Obs::window(NOW - (500 - 5 * i) * MIN, "Xcode", "Planner.swift")
                .with_file("/dev/Planner.swift"),
        )
        .unwrap();
    }
    h.observe(&Obs::request(NOW - 460 * MIN, "ok I'm done with this"))
        .unwrap();
    h.observe(&Obs::window(NOW - 100 * MIN, "Notes", "todo"))
        .unwrap();
    assert!(matches!(
        h.context("continue that", NOW).unwrap().decision,
        Decision::Nothing(_)
    ));
    assert!(matches!(
        h.context("continue with Xcode", NOW).unwrap().decision,
        Decision::Inject { .. }
    ));
}

#[test]
fn the_trail_lists_recent_windows_and_requests_within_its_cap() {
    let mut h = hist();
    for (i, (app, title)) in [
        ("Safari", "Inbox"),
        ("Notes", "Shopping list"),
        ("Finder", "Downloads"),
        ("Chrome", "arXiv"),
    ]
    .iter()
    .enumerate()
    {
        h.observe(&Obs::window(NOW - (40 - 8 * i as i64) * MIN, app, title))
            .unwrap();
    }
    for i in 0..6 {
        h.observe(&Obs::request(
            NOW - (30 - i) * MIN,
            &format!("request number {i}"),
        ))
        .unwrap();
    }
    let inj = h.context("close the other window", NOW).unwrap();
    assert!(inj.card.is_empty());
    let t = &inj.trail;
    assert!(t.contains("arxiv") || t.contains("chrome"), "{t}");
    assert!(!t.contains("inbox"), "only three windows: {t}");
    assert!(
        t.contains("request number 5") && !t.contains("request number 1"),
        "{t}"
    );
    // a request that cannot use it gets no trail
    assert!(h.context("volume down", NOW).unwrap().trail.is_empty());
    // a long title cannot push the block past its cap
    h.observe(&Obs::window(
        NOW - 5 * MIN,
        "Notes",
        &"very long title ".repeat(40),
    ))
    .unwrap();
    for i in 0..30 {
        h.observe(&Obs::request(
            NOW - 4 * MIN + i,
            &"a long request text ".repeat(20),
        ))
        .unwrap();
    }
    let inj = h.context("close the other window", NOW).unwrap();
    assert!(
        nf_context::est_tokens(&inj.trail) <= 600,
        "{}",
        nf_context::est_tokens(&inj.trail)
    );
}

#[test]
fn a_thousand_episodes_still_decide_fast() {
    let mut h = hist();
    for i in 0..1000 {
        h.observe(
            &Obs::window(NOW - 3_000_000 + i * 2_400, "Chrome", &format!("topic {i}"))
                .with_url(&format!("https://site{i}.example.org/p")),
        )
        .unwrap();
    }
    h.observe(&Obs::window(NOW - 10 * MIN, "Notes", "todo"))
        .unwrap();
    let t = std::time::Instant::now();
    h.context("continue that", NOW).unwrap();
    let ms = t.elapsed().as_millis();
    assert!(ms < 500, "decision took {ms} ms");
}

#[test]
fn the_answer_to_a_question_picks_one_of_the_two() {
    let mut h = hist();
    session(&mut h, NOW - 500 * MIN, 8, 5, "https://arxiv.org/abs/1");
    session(&mut h, NOW - 300 * MIN, 8, 5, "https://shop.example.org/x");
    h.observe(&Obs::window(NOW - 100 * MIN, "Notes", "todo"))
        .unwrap();
    assert!(h
        .context("continue that", NOW)
        .unwrap()
        .question()
        .is_some());
    let inj = h.context("the arxiv one", NOW + 20).unwrap();
    assert!(inj.card.contains("arxiv.org"), "{}", inj.card);
    // the question is used up
    assert!(h
        .context("the arxiv one", NOW + 30)
        .unwrap()
        .card
        .is_empty());
    // ordinals follow the order of the question
    let q = h.context("continue that", NOW + 40).unwrap();
    let first_named = q.question().unwrap().to_string();
    assert!(first_named.starts_with("Do you mean"));
    let inj = h.context("the first one", NOW + 50).unwrap();
    assert!(
        matches!(inj.decision, Decision::Inject { .. }),
        "{:?}",
        inj.decision
    );
    let second_q = h.context("continue that", NOW + 55).unwrap();
    assert_eq!(second_q.question(), Some(first_named.as_str()));
    let inj2 = h.context("the second one", NOW + 58).unwrap();
    assert_ne!(
        inj.card, inj2.card,
        "first and second are different episodes"
    );
    // an answer after three minutes is not an answer
    h.context("continue that", NOW + 60).unwrap();
    assert!(h
        .context("the arxiv one", NOW + 400)
        .unwrap()
        .card
        .is_empty());
}

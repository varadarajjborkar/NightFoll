//! The one-letter questions against the mock server.

use nf_config::PlannerConfig;
use nf_core_types::{Platform, ToolCatalog};
use nf_planner::{ChatClient, Planner, ToolSet, ToolSetOptions};
use nf_testkit::{MockOpenAi, MockReply};
use serde_json::{json, Value};
use std::sync::Arc;

fn planner(url: &str) -> Planner {
    let mut cfg = PlannerConfig::default();
    cfg.host.base_url = url.to_string();
    cfg.host.timeout_ms = 3000;
    cfg.host.retries = 0;
    let tools = ToolSet::new(
        &ToolCatalog::embedded(),
        &ToolSetOptions::for_platform(Platform::MacOs),
    )
    .unwrap();
    Planner::new(ChatClient::new(&cfg).unwrap(), Arc::new(tools), 0)
}

/// A reply of one token with the probabilities of the likeliest ones.
fn tops(p: &[(&str, f64)]) -> MockReply {
    let top: Vec<Value> = p
        .iter()
        .map(|(t, p)| json!({"token": t, "logprob": p.ln()}))
        .collect();
    MockReply::Json(
        json!({"choices": [{"message": {"role": "assistant", "content": p[0].0},
        "finish_reason": "length",
        "logprobs": {"content": [{"token": p[0].0, "logprob": p[0].1.ln(), "top_logprobs": top}]}}]}),
    )
}

fn last(r: &Value) -> String {
    let m = r["messages"].as_array().unwrap();
    m.last().unwrap()["content"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn done_is_asked_once_and_answered_with_a_word() {
    let m = MockOpenAi::start().await;
    m.push(tops(&[
        ("done", 0.6),
        (" done", 0.1),
        ("more", 0.1),
        ("{", 0.2),
    ]));
    let shown = "They asked: \"open it\"\nDone so far: Clicked.\n\nThe screen now (Files, Papers):\n1 Button \"Save\"";
    let d = planner(&m.base_url()).is_done(shown).await.unwrap();
    assert!((d.p - 0.875).abs() < 1e-6, "{d:?}");
    assert!((d.mass - 0.8).abs() < 1e-6, "{d:?}");
    let r = m.requests();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["max_tokens"], 1);
    assert_eq!(r[0]["logprobs"], true);
    assert_eq!(r[0]["top_logprobs"], 60);
    assert!(last(&r[0]).ends_with("The screen now (Files, Papers):\nButton \"Save\""));
}

#[tokio::test]
async fn an_answer_that_is_neither_makes_nothing_sure() {
    let m = MockOpenAi::start().await;
    m.set_fallback(|_| tops(&[("{", 0.98), ("done", 0.01)]));
    let d = planner(&m.base_url()).is_done("x").await.unwrap();
    assert!(d.mass < 0.02, "{d:?}");
}

/// A model that wants the control named `name`, whatever letter it has.
fn wants(name: &'static str, p: f64) -> impl Fn(&Value) -> MockReply + Send + 'static {
    move |r: &Value| {
        let sys = r["messages"][0]["content"].as_str().unwrap();
        if sys.contains("Say with one letter") {
            return tops(&[("P", 0.97), ("N", 0.03)]);
        }
        let l = sys.lines().find(|l| l.ends_with(name)).unwrap();
        tops(&[(&l[..1], p), ("n", 1.0 - p)])
    }
}

fn controls() -> Vec<String> {
    ["button Save", "link Help", "button Send"]
        .map(String::from)
        .to_vec()
}

#[tokio::test]
async fn a_control_counts_when_both_orders_pick_it() {
    let m = MockOpenAi::start().await;
    m.set_fallback(wants("Help", 0.9));
    let p = planner(&m.base_url())
        .pick("the help thing", "Mail", &controls())
        .await
        .unwrap();
    assert_eq!(p.index, Some(1));
    assert!((p.p - 0.9).abs() < 1e-6 && p.press > 0.9, "{p:?}");
    assert_eq!(m.requests().len(), 3);
}

#[tokio::test]
async fn a_pick_by_place_in_the_list_is_no_pick() {
    let m = MockOpenAi::start().await;
    // It says A each time: Save in one order, Send in the other.
    m.set_fallback(|r: &Value| {
        let kind = r["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Say with one letter");
        tops(&[(if kind { "P" } else { "A" }, 0.99)])
    });
    let p = planner(&m.base_url())
        .pick("the help thing", "Mail", &controls())
        .await
        .unwrap();
    assert_eq!((p.index, p.p), (None, 0.0));
}

#[tokio::test]
async fn talk_is_not_put_to_the_list_of_controls() {
    let m = MockOpenAi::start().await;
    m.push(tops(&[("N", 0.9), ("P", 0.1)]));
    let p = planner(&m.base_url())
        .pick("hmm, okay", "Mail", &controls())
        .await
        .unwrap();
    assert_eq!(p.index, None);
    assert_eq!(m.requests().len(), 1);
}

#[tokio::test]
async fn a_server_without_probabilities_gives_no_answer() {
    let m = MockOpenAi::start().await;
    m.set_fallback(|_| MockReply::Text("A".into()));
    let p = planner(&m.base_url());
    assert!(p.is_done("x").await.is_none());
    assert!(p.pick("x", "y", &controls()).await.is_none());
}

#[tokio::test]
async fn a_look_names_further_steps_only_when_it_may() {
    let m = MockOpenAi::start().await;
    m.set_fallback(|_| {
        MockReply::Text(
            json!({"have": "", "left": "x", "next": "type", "on": 1, "text": "4",
                "then": [{"next": "click", "on": 2, "text": ""}]})
            .to_string(),
        )
    });
    let mut p = planner(&m.base_url());
    let one = p.next_step(&[], "x", 2, false).await.unwrap();
    assert!(one.then.is_empty());
    p.set_ahead(2);
    let more = p.next_step(&[], "x", 2, false).await.unwrap();
    assert_eq!((more.then.len(), more.then[0].on), (1, 2));
    let r = m.requests();
    assert!(!r[0].to_string().contains("then:"));
    assert!(r[1].to_string().contains("then: the steps after that one"));
    // Every worked example is still JSON.
    for r in &r {
        for msg in r["messages"].as_array().unwrap() {
            if msg["role"] == "assistant" {
                let v: Value = serde_json::from_str(msg["content"].as_str().unwrap()).unwrap();
                assert!(v.get("next").is_some());
            }
        }
    }
}

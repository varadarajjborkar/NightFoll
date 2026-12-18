//! Planner against the mock OpenAI server (streaming and plain JSON).

use nf_config::PlannerConfig;
use nf_core_types::{ErrorCode, Platform, ToolCall, ToolCatalog, ToolOutcome};
use nf_planner::{
    ChatClient, PlanContext, PlanRequest, Planner, PlannerError, PriorStep, ToolSet, ToolSetOptions,
};
use nf_testkit::{MockOpenAi, MockReply};
use serde_json::json;
use std::sync::Arc;

fn planner(url: &str, stream: bool, retries: u32) -> Planner {
    let mut cfg = PlannerConfig::default();
    cfg.host.base_url = url.to_string();
    cfg.host.timeout_ms = 3000;
    cfg.host.retries = 0;
    cfg.stream = stream;
    cfg.repair_retries = retries;
    let tools = Arc::new(
        ToolSet::new(
            &ToolCatalog::embedded(),
            &ToolSetOptions::for_platform(Platform::MacOs),
        )
        .unwrap(),
    );
    Planner::new(ChatClient::new(&cfg).unwrap(), tools, retries)
}

fn ctx() -> PlanContext {
    PlanContext::new(Platform::MacOs)
}

async fn plan(p: &Planner, t: &str) -> Result<nf_planner::PlanOutput, PlannerError> {
    let c = ctx();
    p.plan(PlanRequest {
        transcript: t,
        context: &c,
        prior: &[],
    })
    .await
}

#[tokio::test]
async fn streaming_tool_call_is_parsed_and_validated() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::ToolCalls(vec![(
        "audio_change_volume".into(),
        json!({"delta": -20}),
    )]));
    let out = plan(&planner(&m.base_url(), true, 1), "turn the volume down 20%")
        .await
        .unwrap();
    assert_eq!(out.calls.len(), 1);
    assert_eq!(out.calls[0].name, "audio_change_volume");
    assert_eq!(out.calls[0].arguments, json!({"delta": -20}));
    assert_eq!(out.attempts, 1);
    assert!(!out.repaired);
    assert!(out.ttft_ms.is_some());
    assert_eq!(out.usage.prompt_tokens, 0);
    let req = &m.requests()[0];
    assert_eq!(req["stream"], true);
    assert_eq!(req["chat_template_kwargs"]["enable_thinking"], false);
    assert_eq!(req["tools"].as_array().unwrap().len(), 47);
    assert!(req["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("turn the volume down 20%"));
}

#[tokio::test]
async fn non_streaming_works_too_and_multiple_calls_keep_order() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::ToolCalls(vec![
        ("app_open".into(), json!({"app": "Notes"})),
        ("audio_mute".into(), json!({"muted": true})),
    ]));
    let out = plan(&planner(&m.base_url(), false, 1), "open notes and mute")
        .await
        .unwrap();
    assert_eq!(
        out.calls
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["app_open", "audio_mute"]
    );
    assert_eq!(out.usage.prompt_tokens, 10);
    assert!(out.ttft_ms.is_none());
}

#[tokio::test]
async fn text_reply_is_returned_without_calls() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::Text("Which tab do you mean?".into()));
    let out = plan(&planner(&m.base_url(), true, 1), "close that")
        .await
        .unwrap();
    assert!(out.calls.is_empty());
    assert_eq!(out.reply.as_deref(), Some("Which tab do you mean?"));
}

#[tokio::test]
async fn invalid_call_is_repaired_with_one_retry() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::ToolCalls(vec![(
        "audio_set_volume".into(),
        json!({"percent": 250}),
    )]));
    m.push(MockReply::ToolCalls(vec![(
        "audio_set_volume".into(),
        json!({"percent": 25}),
    )]));
    let out = plan(&planner(&m.base_url(), true, 1), "volume twenty five")
        .await
        .unwrap();
    assert!(out.repaired);
    assert_eq!(out.attempts, 2);
    assert_eq!(out.calls[0].arguments, json!({"percent": 25}));
    // The second request showed the model its bad call and the error.
    let second = &m.requests()[1]["messages"];
    let n = second.as_array().unwrap().len();
    assert_eq!(second[n - 2]["role"], "assistant");
    assert_eq!(second[n - 1]["role"], "tool");
    assert!(second[n - 1]["content"]
        .as_str()
        .unwrap()
        .contains("percent"));
}

#[tokio::test]
async fn broken_json_arguments_are_repaired() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::RawToolCall(
        "audio_mute".into(),
        "{\"muted\": tru".into(),
    ));
    m.push(MockReply::ToolCalls(vec![(
        "audio_mute".into(),
        json!({"muted": true}),
    )]));
    let out = plan(&planner(&m.base_url(), true, 1), "mute")
        .await
        .unwrap();
    assert!(out.repaired);
}

#[tokio::test]
async fn repair_is_bounded() {
    let m = MockOpenAi::start().await;
    m.set_fallback(|_| MockReply::ToolCalls(vec![("no_such_tool".into(), json!({}))]));
    let e = plan(&planner(&m.base_url(), true, 1), "x")
        .await
        .unwrap_err();
    assert!(matches!(e, PlannerError::InvalidCalls(_)), "{e:?}");
    assert_eq!(m.requests().len(), 2);
    let m2 = MockOpenAi::start().await;
    m2.set_fallback(|_| MockReply::ToolCalls(vec![("no_such_tool".into(), json!({}))]));
    let _ = plan(&planner(&m2.base_url(), true, 0), "x").await;
    assert_eq!(m2.requests().len(), 1);
}

#[tokio::test]
async fn inline_tool_call_text_is_recovered() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::Text(
        "<tool_call>\n<function=audio_set_volume>\n<parameter=percent>\n40\n</parameter>\n</function>\n</tool_call>".into(),
    ));
    let out = plan(&planner(&m.base_url(), true, 1), "volume forty")
        .await
        .unwrap();
    assert_eq!(out.calls[0].name, "audio_set_volume");
    assert_eq!(out.calls[0].arguments, json!({"percent": 40}));
}

#[tokio::test]
async fn prior_steps_are_sent_as_tool_messages() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::ToolCalls(vec![(
        "app_open".into(),
        json!({"app": "Slack"}),
    )]));
    let p = planner(&m.base_url(), true, 1);
    let c = ctx();
    let prior = vec![PriorStep {
        call: ToolCall::new("app_quit", json!({"app": "Slack"})),
        outcome: ToolOutcome::failure(ErrorCode::NotFound, "Slack is not running"),
    }];
    p.plan(PlanRequest {
        transcript: "restart slack",
        context: &c,
        prior: &prior,
    })
    .await
    .unwrap();
    let msgs = m.requests()[0]["messages"].as_array().unwrap().clone();
    assert_eq!(msgs.len(), 4);
    assert_eq!(msgs[3]["role"], "tool");
}

#[tokio::test]
async fn http_errors_and_unreachable_hosts_are_reported() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::Status(500, "boom".into()));
    let e = plan(&planner(&m.base_url(), true, 1), "x")
        .await
        .unwrap_err();
    assert!(matches!(e, PlannerError::Http { status: 500, .. }), "{e:?}");
    let e = plan(&planner("http://127.0.0.1:9/v1", true, 1), "x")
        .await
        .unwrap_err();
    assert!(matches!(e, PlannerError::Connect { .. }), "{e:?}");
}

#[tokio::test]
async fn slow_host_times_out() {
    let m = MockOpenAi::start().await;
    m.set_delay(std::time::Duration::from_millis(800));
    let mut cfg = PlannerConfig::default();
    cfg.host.base_url = m.base_url();
    cfg.host.timeout_ms = 200;
    let tools = Arc::new(
        ToolSet::new(
            &ToolCatalog::embedded(),
            &ToolSetOptions::for_platform(Platform::MacOs),
        )
        .unwrap(),
    );
    let p = Planner::new(ChatClient::new(&cfg).unwrap(), tools, 1);
    let e = plan(&p, "x").await.unwrap_err();
    assert!(matches!(e, PlannerError::Timeout(_)), "{e:?}");
}

#[tokio::test]
async fn health_check_works() {
    let m = MockOpenAi::start().await;
    planner(&m.base_url(), true, 1)
        .client()
        .health()
        .await
        .unwrap();
}

#[tokio::test]
async fn system_prompt_and_tools_are_stable_across_requests() {
    let m = MockOpenAi::start().await;
    let p = planner(&m.base_url(), true, 1);
    plan(&p, "one").await.unwrap();
    plan(&p, "two").await.unwrap();
    let r = m.requests();
    assert_eq!(r[0]["tools"], r[1]["tools"]);
    assert_eq!(r[0]["messages"][0], r[1]["messages"][0]);
}

fn retrying(url: &str, retries: u32) -> Planner {
    let mut cfg = PlannerConfig::default();
    cfg.host.base_url = url.to_string();
    cfg.host.timeout_ms = 3000;
    cfg.host.retries = retries;
    cfg.host.retry_backoff_ms = 5;
    let tools = Arc::new(
        ToolSet::new(
            &ToolCatalog::embedded(),
            &ToolSetOptions::for_platform(Platform::MacOs),
        )
        .unwrap(),
    );
    Planner::new(ChatClient::new(&cfg).unwrap(), tools, 0)
}

#[tokio::test]
async fn transient_5xx_is_retried_and_counted() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::Status(503, "loading model".into()));
    m.push(MockReply::Status(429, "slow down".into()));
    m.push(MockReply::ToolCalls(vec![(
        "audio_change_volume".into(),
        json!({"delta": -20}),
    )]));
    let out = plan(&retrying(&m.base_url(), 2), "volume down")
        .await
        .unwrap();
    assert_eq!(out.http_retries, 2);
    assert_eq!(out.attempts, 1);
    assert_eq!(m.requests().len(), 3);
}

#[tokio::test]
async fn retries_are_bounded() {
    let m = MockOpenAi::start().await;
    for _ in 0..5 {
        m.push(MockReply::Status(503, "down".into()));
    }
    let e = plan(&retrying(&m.base_url(), 2), "x").await.unwrap_err();
    assert!(matches!(e, PlannerError::Http { status: 503, .. }), "{e:?}");
    assert_eq!(m.requests().len(), 3);
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let m = MockOpenAi::start().await;
    m.push(MockReply::Status(400, "bad".into()));
    let e = plan(&retrying(&m.base_url(), 3), "x").await.unwrap_err();
    assert!(matches!(e, PlannerError::Http { status: 400, .. }), "{e:?}");
    assert_eq!(m.requests().len(), 1);
}

#[tokio::test]
async fn connect_failures_are_retried_then_reported() {
    let started = std::time::Instant::now();
    let e = plan(&retrying("http://127.0.0.1:9/v1", 2), "x")
        .await
        .unwrap_err();
    assert!(matches!(e, PlannerError::Connect { .. }), "{e:?}");
    // Two backoffs of 5 ms and 10 ms happened, and nothing hung.
    assert!(started.elapsed() >= std::time::Duration::from_millis(15));
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}

#[tokio::test]
async fn health_reports_latency_and_models() {
    let m = MockOpenAi::start().await;
    let h = retrying(&m.base_url(), 0).client().health().await.unwrap();
    assert_eq!(h.models, vec!["mock".to_string()]);
    assert!(h.latency < std::time::Duration::from_secs(2));
}

#[tokio::test]
async fn bare_origin_url_reaches_v1_endpoints() {
    let m = MockOpenAi::start().await;
    let origin = m.base_url().trim_end_matches("/v1").to_string();
    let out = plan(&retrying(&origin, 0), "hello").await.unwrap();
    assert_eq!(out.reply.as_deref(), Some("ok"));
}

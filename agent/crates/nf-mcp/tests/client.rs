//! Client tests against the in-process mock executor.

use nf_core_types::{CancelToken, ErrorCode, ToolCatalog};
use nf_mcp::{
    validate_tool_list, CallOptions, ClientOptions, Connection, FnConnector, McpClient, McpError,
};
use nf_testkit::{test_platform, MockConfig, MockExecutor};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn client_for(mock: &MockExecutor, opts: ClientOptions) -> McpClient {
    let mock = mock.clone();
    McpClient::new(
        Box::new(FnConnector(move || {
            let (r, w, task) = mock.spawn_duplex();
            Ok(Connection {
                reader: Box::new(r),
                writer: Box::new(w),
                guard: Some(Box::new(task_guard(task))),
            })
        })),
        opts,
    )
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
fn task_guard(t: tokio::task::JoinHandle<()>) -> AbortOnDrop {
    AbortOnDrop(t)
}

fn fast() -> ClientOptions {
    ClientOptions {
        init_timeout: Duration::from_secs(2),
        call_timeout: Duration::from_secs(2),
        max_restarts: 2,
        restart_window: Duration::from_secs(30),
    }
}

#[tokio::test]
async fn handshake_lists_conformant_tools() {
    let mock = MockExecutor::new();
    let c = client_for(&mock, fast());
    let info = c.start().await.unwrap();
    assert_eq!(info.name, "nf-mock-exec");
    assert_eq!(info.protocol_version, "2025-06-18");
    let tools = c.tools().await.unwrap();
    let catalog = ToolCatalog::embedded();
    let report = validate_tool_list(&tools, &catalog, test_platform());
    assert!(report.is_conformant(), "{}", report.describe());
    assert_eq!(tools.len(), catalog.tools().len());
}

#[tokio::test]
async fn call_changes_state_and_parses_outcome() {
    let mock = MockExecutor::new();
    let c = client_for(&mock, fast());
    let o = c
        .call_tool(
            "audio_change_volume",
            json!({"delta": -20}),
            CallOptions::default(),
        )
        .await
        .unwrap();
    assert!(o.ok, "{o:?}");
    assert_eq!(o.data["volume"], 30);
    assert_eq!(mock.state().volume, 30);
}

#[tokio::test]
async fn tool_failure_is_ok_result_with_error_code() {
    let mock = MockExecutor::new();
    let c = client_for(&mock, fast());
    let o = c
        .call_tool(
            "app_quit",
            json!({"app": "Nonexistent"}),
            CallOptions::default(),
        )
        .await
        .unwrap();
    assert!(!o.ok);
    assert_eq!(o.error.unwrap().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn text_only_results_are_still_parsed() {
    let mock = MockExecutor::with_config(MockConfig {
        text_only_results: true,
        ..Default::default()
    });
    let c = client_for(&mock, fast());
    let o = c
        .call_tool("audio_get_volume", json!({}), CallOptions::default())
        .await
        .unwrap();
    assert!(o.ok);
    assert_eq!(o.data["volume"], 50);
}

#[tokio::test]
async fn unknown_tool_is_rpc_error() {
    let mock = MockExecutor::new();
    let c = client_for(&mock, fast());
    let e = c
        .call_tool("does_not_exist", json!({}), CallOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(e, McpError::Rpc { code: -32602, .. }), "{e:?}");
}

#[tokio::test]
async fn slow_call_times_out_then_client_recovers() {
    let mut cfg = MockConfig::default();
    cfg.delays
        .insert("audio_get_volume".into(), Duration::from_millis(400));
    let mock = MockExecutor::with_config(cfg);
    let c = client_for(&mock, fast());
    let e = c
        .call_tool(
            "audio_get_volume",
            json!({}),
            CallOptions {
                timeout: Some(Duration::from_millis(60)),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(e, McpError::Timeout { .. }), "{e:?}");
    // A different call still works on the same connection.
    let o = c
        .call_tool("audio_mute", json!({"muted": true}), CallOptions::default())
        .await
        .unwrap();
    assert!(o.ok);
}

#[tokio::test]
async fn cancel_token_aborts_in_flight_call() {
    let mut cfg = MockConfig::default();
    cfg.delays.insert("app_open".into(), Duration::from_secs(5));
    let mock = MockExecutor::with_config(cfg);
    let c = Arc::new(client_for(&mock, fast()));
    let cancel = CancelToken::new();
    let c2 = c.clone();
    let cancel2 = cancel.clone();
    let h = tokio::spawn(async move {
        c2.call_tool(
            "app_open",
            json!({"app": "Notes"}),
            CallOptions {
                cancel: Some(cancel2),
                timeout: Some(Duration::from_secs(10)),
                ..Default::default()
            },
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    let t = std::time::Instant::now();
    cancel.cancel();
    let e = h.await.unwrap().unwrap_err();
    assert!(matches!(e, McpError::Cancelled), "{e:?}");
    assert!(t.elapsed() < Duration::from_millis(500));
}

#[tokio::test]
async fn crash_restarts_and_retries_idempotent_call() {
    let mock = MockExecutor::with_config(MockConfig {
        crash_on_call: Some(2),
        ..Default::default()
    });
    let c = client_for(&mock, fast());
    assert!(
        c.call_tool("audio_get_volume", json!({}), CallOptions::default())
            .await
            .unwrap()
            .ok
    );
    // The second call crashes the server; idempotent retry reconnects.
    let o = c
        .call_tool(
            "audio_set_volume",
            json!({"percent": 70}),
            CallOptions {
                retry_after_crash: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(o.ok);
    assert_eq!(mock.state().volume, 70);
    assert_eq!(c.start_count(), 2);
}

#[tokio::test]
async fn crash_without_retry_reports_disconnect_and_next_call_restarts() {
    let mock = MockExecutor::with_config(MockConfig {
        crash_on_call: Some(1),
        ..Default::default()
    });
    let c = client_for(&mock, fast());
    let e = c
        .call_tool(
            "audio_change_volume",
            json!({"delta": 5}),
            CallOptions::default(),
        )
        .await
        .unwrap_err();
    assert!(e.is_disconnect(), "{e:?}");
    // Not re-sent: the non-idempotent call must not have run twice.
    assert_eq!(mock.state().volume, 50);
    let o = c
        .call_tool(
            "audio_change_volume",
            json!({"delta": 5}),
            CallOptions::default(),
        )
        .await
        .unwrap();
    assert!(o.ok);
    assert_eq!(mock.state().volume, 55);
    assert_eq!(c.start_count(), 2);
}

#[tokio::test]
async fn restart_budget_is_enforced() {
    // Crash on every call: exhaust the budget (max_restarts = 2 => 3 starts).
    let mock = MockExecutor::with_config(MockConfig {
        crash_on_call: Some(1),
        ..Default::default()
    });
    let mut opts = fast();
    opts.max_restarts = 0;
    let c = client_for(&mock, opts);
    let _ = c
        .call_tool("audio_get_volume", json!({}), CallOptions::default())
        .await;
    let e = c
        .call_tool("audio_get_volume", json!({}), CallOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(e, McpError::RestartLimit(_)), "{e:?}");
}

#[tokio::test]
async fn spawn_failure_is_reported() {
    let c = McpClient::new(
        Box::new(nf_mcp::ProcessConnector::new(
            "/definitely/not/an/executor",
            vec![],
        )),
        fast(),
    );
    let e = c.start().await.unwrap_err();
    assert!(matches!(e, McpError::Spawn(_)), "{e:?}");
}

#[tokio::test]
async fn hidden_tools_show_up_as_missing() {
    let mock = MockExecutor::with_config(MockConfig {
        hide_tools: vec!["camera_open".into()],
        ..Default::default()
    });
    let c = client_for(&mock, fast());
    let report = validate_tool_list(
        &c.tools().await.unwrap(),
        &ToolCatalog::embedded(),
        test_platform(),
    );
    assert_eq!(report.missing, vec!["camera_open"]);
}

// ---- state-bound actions (spec 0.5.0) -------------------------------------------------------

fn binding_mock() -> MockExecutor {
    MockExecutor::with_config(MockConfig {
        state_binding: true,
        ..Default::default()
    })
}

fn sent_state_ids(mock: &MockExecutor) -> Vec<(String, Option<String>)> {
    mock.calls()
        .into_iter()
        .map(|c| {
            (
                c.name,
                c.arguments
                    .get("state_id")
                    .and_then(|v| v.as_str())
                    .map(String::from),
            )
        })
        .collect()
}

#[tokio::test]
async fn an_action_that_targets_a_place_carries_the_last_observation_and_a_stale_one_is_refused() {
    let mock = binding_mock();
    mock.with_state(|s| s.ui_tree = Some("e1 Button \"OK\" @0,0,10,10".into()));
    let c = client_for(&mock, fast());
    // nothing observed yet: nothing to bind (the executor still checks its own refs)
    c.call_tool("ui_click", json!({"x": 5, "y": 5}), CallOptions::default())
        .await
        .unwrap();
    assert_eq!(c.observed_state(), None);
    let tree = c
        .call_tool("ui_tree", json!({}), CallOptions::default())
        .await
        .unwrap();
    let id = tree
        .state_id()
        .expect("the mock gives a state_id")
        .to_string();
    assert_eq!(c.observed_state().as_deref(), Some(id.as_str()));
    let ok = c
        .call_tool("ui_click", json!({"ref": "e1"}), CallOptions::default())
        .await
        .unwrap();
    assert!(ok.ok, "{}", ok.summary);
    // the click made the observation stale: the same plan again is refused, not run
    let again = c
        .call_tool("ui_click", json!({"x": 5, "y": 5}), CallOptions::default())
        .await
        .unwrap();
    assert!(!again.ok);
    assert_eq!(again.stale_reason(), Some("epoch"));
    assert_eq!(again.error.as_ref().unwrap().code, ErrorCode::Failed);
    let sent = sent_state_ids(&mock);
    assert_eq!(sent[2], ("ui_click".into(), Some(id.clone())));
    assert_eq!(sent[3], ("ui_click".into(), Some(id)));
    // looking again binds the next action to the new observation
    c.call_tool("ui_tree", json!({}), CallOptions::default())
        .await
        .unwrap();
    let r = c
        .call_tool("ui_click", json!({"x": 5, "y": 5}), CallOptions::default())
        .await
        .unwrap();
    assert!(r.ok, "{}", r.summary);
}

#[tokio::test]
async fn fast_calls_that_name_no_place_stay_unbound_and_a_callers_own_id_wins() {
    let mock = binding_mock();
    mock.with_state(|s| s.ui_tree = Some("e1 Button \"OK\" @0,0,10,10".into()));
    let c = client_for(&mock, fast());
    c.call_tool("ui_tree", json!({}), CallOptions::default())
        .await
        .unwrap();
    for (name, args) in [
        ("ui_scroll", json!({"dy": 3})),
        ("ui_key", json!({"chord": "enter"})),
        ("ui_type", json!({"text": "hi"})),
    ] {
        let r = c
            .call_tool(name, args, CallOptions::default())
            .await
            .unwrap();
        assert!(r.ok, "{name}: {}", r.summary);
    }
    for (name, id) in sent_state_ids(&mock).into_iter().skip(1) {
        assert_eq!(id, None, "{name} must not be bound");
    }
    // a scroll that names a place is bound; an id the caller set is kept
    c.call_tool("ui_tree", json!({}), CallOptions::default())
        .await
        .unwrap();
    c.call_tool(
        "ui_scroll",
        json!({"x": 1, "y": 2, "dy": 3}),
        CallOptions::default(),
    )
    .await
    .unwrap();
    let last = sent_state_ids(&mock).pop().unwrap();
    assert_eq!(last.0, "ui_scroll");
    assert!(last.1.is_some());
    let own = c
        .call_tool(
            "ui_click",
            json!({"x": 1, "y": 2, "state_id": "mine"}),
            CallOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(own.stale_reason(), Some("epoch"));
    assert_eq!(
        sent_state_ids(&mock).pop().unwrap().1.as_deref(),
        Some("mine")
    );
}

#[tokio::test]
async fn an_executor_that_does_not_advertise_state_id_never_gets_one() {
    // an older executor validates arguments strictly: an unknown field would fail the call
    let mock = MockExecutor::new();
    let c = client_for(&mock, fast());
    c.call_tool("ui_tree", json!({}), CallOptions::default())
        .await
        .unwrap();
    mock.with_state(|s| s.ui_tree = Some("e1 Button \"OK\" @0,0,10,10".into()));
    c.call_tool("ui_click", json!({"x": 5, "y": 5}), CallOptions::default())
        .await
        .unwrap();
    assert_eq!(
        c.observed_state(),
        None,
        "this executor returns no state_id"
    );
    assert!(sent_state_ids(&mock).iter().all(|(_, id)| id.is_none()));
}

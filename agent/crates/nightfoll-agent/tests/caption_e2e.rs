//! The cursor caption through the whole agent, against the mock executor and the mock model:
//! it rides on messages that go out anyway, adds no message of its own per step, never calls a
//! model, and costs nothing measurable. Nothing here draws or touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_mcp::{CallOptions, Connection, FnConnector, CAPTION_META, CAPTION_NOTIFICATION};
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::{json, Value};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Instant;
use tokio::io::AsyncWrite;

/// Writes through to the mock and keeps a copy of every byte the agent sent.
struct Tap<W> {
    inner: W,
    log: Arc<Mutex<Vec<u8>>>,
}

impl<W: AsyncWrite + Unpin> AsyncWrite for Tap<W> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let r = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &r {
            self.log.lock().unwrap().extend_from_slice(&buf[..*n]);
        }
        r
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Everything the agent wrote to the executor, as JSON-RPC messages.
#[derive(Clone)]
struct Wire(Arc<Mutex<Vec<u8>>>);

impl Wire {
    fn messages(&self) -> Vec<Value> {
        let b = self.0.lock().unwrap().clone();
        String::from_utf8(b)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
    fn method(m: &Value) -> &str {
        m["method"].as_str().unwrap_or("")
    }
    /// Messages after the handshake and the first tools/list.
    fn tool_calls(&self) -> Vec<Value> {
        self.messages()
            .into_iter()
            .filter(|m| Self::method(m) == "tools/call")
            .collect()
    }
    fn captions(&self) -> Vec<String> {
        self.messages()
            .iter()
            .filter(|m| Self::method(m) == CAPTION_NOTIFICATION)
            .map(|m| m["params"]["text"].as_str().unwrap().to_string())
            .collect()
    }
    /// Without the question which apps are browsers: it is asked beside the request, at any moment.
    fn beside(m: &Value) -> bool {
        m["params"]["name"].as_str() == Some("browsers_here")
    }
    fn count(&self) -> usize {
        self.messages().iter().filter(|m| !Self::beside(m)).count()
    }
}

async fn agent(
    mock: MockExecutor,
    model: Option<&MockOpenAi>,
    answer: Answer,
    captions: bool,
) -> (Agent, Wire) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let tap = log.clone();
    let m = mock.clone();
    let connector = FnConnector(move || {
        let (r, w, task) = m.spawn_duplex();
        struct Abort(tokio::task::JoinHandle<()>);
        impl Drop for Abort {
            fn drop(&mut self) {
                self.0.abort();
            }
        }
        Ok(Connection {
            reader: Box::new(r),
            writer: Box::new(Tap {
                inner: w,
                log: tap.clone(),
            }),
            guard: Some(Box::new(Abort(task))),
        })
    });
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.cursor.caption = captions;
    if let Some(m) = model {
        cfg.planner.host.base_url = m.base_url();
    }
    let a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Connector(Box::new(connector)),
            confirmer: Arc::new(FixedConfirmer(answer)),
            installed_override: None,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    (a, Wire(log))
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn caption_of(call: &Value) -> Option<&str> {
    call["params"]["_meta"][CAPTION_META].as_str()
}

fn tool(call: &Value) -> &str {
    call["params"]["name"].as_str().unwrap()
}

#[tokio::test]
async fn captions_ride_on_the_calls_the_agent_sends_anyway() {
    let words = "open Notes and turn the volume up by 10";
    let (a, on) = agent(MockExecutor::new(), None, Answer::No, true).await;
    let r = say(&a, words).await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    let (b, off) = agent(MockExecutor::new(), None, Answer::No, false).await;
    let r2 = say(&b, words).await;
    assert_eq!(r2.route, Route::Fast);

    // The same tool calls in the same order, and exactly as many wire messages: the caption added none.
    let names = |w: &Wire| {
        w.tool_calls()
            .iter()
            .filter(|c| !Wire::beside(c))
            .map(|c| tool(c).to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&on), names(&off));
    assert_eq!(on.count(), off.count(), "a caption must not add a message");
    assert!(
        on.captions().is_empty(),
        "no caption-only message for a request that did its job"
    );

    // Acting calls carry a caption in `_meta`; reads carry none.
    let calls = on.tool_calls();
    let by = |n: &str| {
        calls
            .iter()
            .find(|c| tool(c) == n)
            .unwrap_or_else(|| panic!("no {n} in {:?}", names(&on)))
    };
    assert_eq!(caption_of(by("app_open")), Some("Opening Notes"));
    assert_eq!(caption_of(by("audio_change_volume")), Some("Volume up 10"));
    for c in &calls {
        if matches!(
            tool(c),
            "ui_tree" | "app_list_running" | "window_list" | "screen_capture"
        ) {
            assert_eq!(caption_of(c), None, "{}", tool(c));
        }
    }
    // With captions off nothing carries one, and the executor sees the same arguments.
    assert!(off.tool_calls().iter().all(|c| caption_of(c).is_none()));
    let args = |w: &Wire| {
        w.tool_calls()
            .iter()
            .filter(|c| !Wire::beside(c))
            .map(|c| c["params"]["arguments"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(args(&on), args(&off));
}

#[tokio::test]
async fn the_caption_never_asks_a_model() {
    let model = MockOpenAi::start().await;
    let (a, w) = agent(MockExecutor::new(), Some(&model), Answer::No, true).await;
    let r = say(&a, "turn the volume down 20%").await;
    assert_eq!(r.route, Route::Fast);
    assert!(model.requests().is_empty());
    assert!(w
        .tool_calls()
        .iter()
        .any(|c| caption_of(c) == Some("Volume down 20")));
}

#[tokio::test]
async fn a_short_reply_is_one_notification_with_no_extra_call() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("Which tab?".into()));
    let (a, w) = agent(MockExecutor::new(), Some(&model), Answer::No, true).await;
    let before = w.tool_calls().len();
    let r = say(&a, "get rid of that thing").await;
    assert_eq!(r.route, Route::Reply);
    assert_eq!(w.captions(), vec!["Which tab?".to_string()]);
    // the notification has no id: nobody waits for an answer
    let n = w
        .messages()
        .into_iter()
        .find(|m| Wire::method(m) == CAPTION_NOTIFICATION)
        .unwrap();
    assert!(n.get("id").is_none());
    // and no tool call was added for it (only the context read the request does anyway)
    let extra: Vec<_> = w.tool_calls()[before..]
        .iter()
        .map(|c| tool(c).to_string())
        .collect();
    // (which apps are browsers is asked once, by whichever test comes first)
    let reads = [
        "app_list_running",
        "window_list",
        "ui_tree",
        "browsers_here",
    ];
    assert!(
        extra.iter().all(|t| reads.contains(&t.as_str())),
        "{extra:?}"
    );

    // a longer question is shown as it is: it is answered from the pill
    let long = "Which of the three Safari windows do you mean exactly right now?";
    model.push(MockReply::Text(long.into()));
    say(&a, "get rid of that other thing").await;
    assert_eq!(w.captions().last().unwrap(), long);
}

#[tokio::test]
async fn replies_send_no_caption_when_captions_are_off() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("Which tab?".into()));
    let (a, w) = agent(MockExecutor::new(), Some(&model), Answer::No, false).await;
    say(&a, "get rid of that thing").await;
    assert!(w.captions().is_empty());
}

#[tokio::test]
async fn a_question_to_the_user_is_shown_as_it_is_asked() {
    let (a, w) = agent(MockExecutor::new(), None, Answer::No, true).await;
    let r = say(&a, "lock the screen").await;
    assert_eq!(r.route, Route::Refused);
    let caps = w.captions();
    assert!(caps.iter().any(|c| c.ends_with('?')), "{caps:?}");
    assert!(caps.iter().all(|c| c.chars().count() <= 32), "{caps:?}");
}

#[tokio::test]
async fn typed_text_never_reaches_the_caption() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "ui_type".into(),
        json!({"text": "my pin is 4821"}),
    )]));
    let (a, w) = agent(MockExecutor::new(), Some(&model), Answer::No, true).await;
    say(&a, "type my pin is 4821").await;
    let all = w
        .messages()
        .iter()
        .filter_map(|m| {
            m["params"]["_meta"][CAPTION_META]
                .as_str()
                .map(str::to_string)
        })
        .collect::<Vec<_>>();
    assert!(
        all.iter()
            .all(|c| !c.contains("4821") && !c.contains("my pin")),
        "{all:?}"
    );
}

#[tokio::test]
async fn a_caption_costs_nothing_measurable_per_step() {
    // 400 identical acting calls through the real client, captions on and then off, the two
    // runs interleaved so machine noise hits both alike.
    let mut on_ms = Vec::new();
    let mut off_ms = Vec::new();
    for captions in [true, false, true, false] {
        let (a, _w) = agent(MockExecutor::new(), None, Answer::No, captions).await;
        let t = Instant::now();
        for i in 0..100 {
            let o = a
                .mcp()
                .call_tool(
                    "audio_set_volume",
                    json!({"percent": 10 + i % 50}),
                    CallOptions::default(),
                )
                .await
                .unwrap();
            assert!(o.ok);
        }
        let per_step = t.elapsed().as_secs_f64() * 1000.0 / 100.0;
        if captions {
            on_ms.push(per_step);
        } else {
            off_ms.push(per_step);
        }
    }
    let on = on_ms.iter().sum::<f64>() / on_ms.len() as f64;
    let off = off_ms.iter().sum::<f64>() / off_ms.len() as f64;
    eprintln!(
        "per step: captions on {on:.3} ms, off {off:.3} ms, difference {:.3} ms",
        on - off
    );
    // within noise: well under a millisecond per step, on a debug build over in-memory pipes
    assert!(on - off < 1.0, "captions on {on:.3} ms vs off {off:.3} ms");
}

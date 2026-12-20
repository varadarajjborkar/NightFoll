//! `nightfoll-agent check`: probe the model hosts (and optionally the
//! executor) and report what is reachable.

use crate::Agent;
use nf_config::{Config, ModelHost};
use nf_planner::ChatClient;
use serde::Serialize;

/// Which role a probed host serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HostRole {
    /// Planner LLM.
    Planner,
    /// Vision grounder.
    Grounder,
}

impl HostRole {
    fn name(self) -> &'static str {
        match self {
            Self::Planner => "planner",
            Self::Grounder => "grounder",
        }
    }
}

/// Probe result of one model host.
#[derive(Debug, Clone, Serialize)]
pub struct HostStatus {
    /// Planner or grounder.
    pub role: HostRole,
    /// Resolved API base URL that was probed.
    pub url: String,
    /// Model id the agent will request.
    pub model: String,
    /// Whether `GET /models` answered.
    pub reachable: bool,
    /// Round trip of the probe in milliseconds, when reachable.
    pub latency_ms: Option<f64>,
    /// Model ids the host lists.
    pub listed_models: Vec<String>,
    /// Failure text, when not reachable.
    pub error: Option<String>,
    /// Non-fatal remarks (for example the configured model is not listed).
    pub notes: Vec<String>,
}

impl HostStatus {
    fn render(&self) -> String {
        let head = format!(
            "{} host {} (model {})",
            self.role.name(),
            self.url,
            self.model
        );
        if !self.reachable {
            return format!(
                "{head}: NOT reachable ({})\n",
                self.error.as_deref().unwrap_or("unknown error")
            );
        }
        let mut s = format!(
            "{head}: reachable in {:.0} ms\n",
            self.latency_ms.unwrap_or(0.0)
        );
        for n in &self.notes {
            s.push_str(&format!("  note: {n}\n"));
        }
        s
    }
}

/// Probe one host. Never panics; setup errors become an unreachable status.
pub async fn probe_host(role: HostRole, host: &ModelHost) -> HostStatus {
    let mut st = HostStatus {
        role,
        url: host.api_base(),
        model: host.model.clone(),
        reachable: false,
        latency_ms: None,
        listed_models: Vec::new(),
        error: None,
        notes: Vec::new(),
    };
    let client = match ChatClient::for_host(host) {
        Ok(c) => c,
        Err(e) => {
            st.error = Some(e.to_string());
            return st;
        }
    };
    match client.health().await {
        Ok(h) => {
            st.reachable = true;
            st.latency_ms = Some(h.latency.as_secs_f64() * 1000.0);
            if !h.models.is_empty() && !h.models.iter().any(|m| m == &host.model) {
                st.notes.push(format!(
                    "model {:?} is not in the host's list {:?}; fine for llama.cpp (it ignores the field), an error for vLLM",
                    host.model, h.models
                ));
            }
            st.listed_models = h.models;
        }
        Err(e) => st.error = Some(e.to_string()),
    }
    st
}

/// Everything `check` found.
#[derive(Debug, Clone, Serialize)]
pub struct CheckReport {
    /// Platform name, when an executor was started.
    pub platform: Option<String>,
    /// Number of tools the executor lists, when one was started.
    pub executor_tools: Option<usize>,
    /// Differences between the executor and the spec (empty when none).
    pub conformance: String,
    /// Planner and grounder probes.
    pub hosts: Vec<HostStatus>,
    /// Treat an unreachable grounder as a failure.
    pub require_grounder: bool,
    /// Executor permissions (Accessibility, Screen Recording) when it reports them.
    pub permissions: Option<Permissions>,
}

/// What the executor may do on this machine. Without Accessibility it cannot read windows or
/// click elements; without Screen Recording it cannot see the screen. The 2026-12-20 demo ran
/// with neither granted to Terminal and the agent was blind in WhatsApp without saying why.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Permissions {
    /// The process may read the accessibility tree and post input.
    pub accessibility: bool,
    /// The process may capture the screen.
    pub screen_recording: bool,
    /// Automation (Apple Events) state per installed browser: name and `granted`, `denied`,
    /// `not_asked` or `not_running`. Without it tabs are closed through Accessibility only.
    pub browsers: Vec<(String, String)>,
}

impl Permissions {
    /// Read the fields of a `perception_status` outcome.
    pub fn from_data(d: &serde_json::Map<String, serde_json::Value>) -> Option<Self> {
        Some(Self {
            accessibility: d.get("accessibility")?.as_bool()?,
            screen_recording: d.get("screen_recording")?.as_bool()?,
            browsers: d
                .get("browser_automation")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|b| {
                            Some((
                                b.get("name")?.as_str()?.to_string(),
                                b.get("state")?.as_str()?.to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Report lines; a missing permission names where to turn it on.
    pub fn render(&self) -> String {
        let mut s = String::new();
        let mark = |b: bool| if b { "on" } else { "OFF" };
        s.push_str(&format!(
            "permissions: accessibility {}, screen recording {}\n",
            mark(self.accessibility),
            mark(self.screen_recording)
        ));
        let mut missing = Vec::new();
        if !self.accessibility {
            missing.push("Accessibility (read windows, click elements)");
        }
        if !self.screen_recording {
            missing.push("Screen & System Audio Recording (see the screen)");
        }
        if !missing.is_empty() {
            s.push_str(&format!(
                "  WARNING: the app that started the agent (Terminal) lacks {}. Turn it on in System Settings > Privacy & Security, then quit and reopen Terminal.\n",
                missing.join(" and ")
            ));
        }
        if !self.browsers.is_empty() {
            let parts: Vec<String> = self
                .browsers
                .iter()
                .map(|(n, st)| {
                    let word = match st.as_str() {
                        "granted" => "granted",
                        "denied" => "DENIED",
                        "not_asked" => "NOT asked yet",
                        _ => "unknown (not running)",
                    };
                    format!("{n} {word}")
                })
                .collect();
            s.push_str(&format!("browser automation: {}\n", parts.join(", ")));
            let todo: Vec<&str> = self
                .browsers
                .iter()
                .filter(|(_, st)| st == "denied" || st == "not_asked")
                .map(|(n, _)| n.as_str())
                .collect();
            if !todo.is_empty() {
                s.push_str(&format!(
                    "  Optional: Automation for {} makes tab listing exact (with page addresses). Tab switching, closing and opening already work in every browser without it, through the keyboard and Accessibility. To grant it, start those browsers, then run: exec/mac/.build/release/nf-exec-mac --request-permissions (a denied one is turned on in System Settings > Privacy & Security > Automation). The agent never raises these prompts itself.\n",
                    todo.join(", ")
                ));
            }
        }
        s
    }
}

impl CheckReport {
    /// The planner must be reachable; the grounder only when required.
    pub fn ok(&self) -> bool {
        self.hosts
            .iter()
            .all(|h| h.reachable || (h.role == HostRole::Grounder && !self.require_grounder))
    }

    /// Human-readable report.
    pub fn render(&self) -> String {
        let mut s = String::new();
        if let Some(p) = &self.platform {
            s.push_str(&format!("platform: {p}\n"));
        }
        if let Some(n) = self.executor_tools {
            s.push_str(&format!("executor: ok, {n} tools listed\n"));
            s.push_str(&format!(
                "spec check: {}\n",
                if self.conformance.is_empty() {
                    "conformant".to_string()
                } else {
                    format!("\n{}", self.conformance)
                }
            ));
        }
        if let Some(p) = &self.permissions {
            s.push_str(&p.render());
        }
        for h in &self.hosts {
            s.push_str(&h.render());
        }
        s.push_str(if self.ok() {
            "result: ok\n"
        } else {
            "result: FAILED\n"
        });
        s
    }
}

/// Probe the planner and grounder hosts concurrently. Needs no executor.
pub async fn check_hosts(cfg: &Config, require_grounder: bool) -> CheckReport {
    let (p, g) = tokio::join!(
        probe_host(HostRole::Planner, &cfg.planner.host),
        probe_host(HostRole::Grounder, &cfg.grounder.host)
    );
    CheckReport {
        platform: None,
        executor_tools: None,
        conformance: String::new(),
        hosts: vec![p, g],
        require_grounder,
        permissions: None,
    }
}

/// Full check: executor tool list and spec conformance, then the hosts.
pub async fn check_agent(agent: &Agent, require_grounder: bool) -> anyhow::Result<CheckReport> {
    let mut r = check_hosts(agent.config(), require_grounder).await;
    r.platform = Some(agent.platform().to_string());
    r.executor_tools = Some(agent.mcp().tools().await?.len());
    r.conformance = agent.conformance_report().to_string();
    let listed = agent.mcp().tools().await?;
    if listed.iter().any(|t| t.name == "perception_status") {
        let opts = nf_mcp::CallOptions {
            timeout: Some(std::time::Duration::from_secs(5)),
            ..Default::default()
        };
        if let Ok(o) = agent
            .mcp()
            .call_tool("perception_status", serde_json::json!({}), opts)
            .await
        {
            r.permissions = Permissions::from_data(&o.data);
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_testkit::MockOpenAi;

    fn cfg(planner: &str, grounder: &str) -> Config {
        let mut c = Config::default();
        c.planner.host.base_url = planner.into();
        c.grounder.host.base_url = grounder.into();
        c.planner.host.connect_timeout_ms = 300;
        c.grounder.host.connect_timeout_ms = 300;
        c
    }

    #[test]
    fn missing_permissions_are_named() {
        let mut d = serde_json::Map::new();
        d.insert("accessibility".into(), false.into());
        d.insert("screen_recording".into(), true.into());
        let p = Permissions::from_data(&d).expect("fields");
        let r = p.render();
        assert!(r.contains("accessibility OFF, screen recording on"), "{r}");
        assert!(
            r.contains("WARNING") && r.contains("Accessibility (read windows"),
            "{r}"
        );
        let ok = Permissions {
            accessibility: true,
            screen_recording: true,
            browsers: Vec::new(),
        };
        assert!(!ok.render().contains("WARNING"));
        d.insert(
            "browser_automation".into(),
            serde_json::json!([
                {"name": "Safari", "bundle_id": "com.apple.Safari", "state": "granted"},
                {"name": "Comet", "bundle_id": "ai.perplexity.comet", "state": "not_asked"},
            ]),
        );
        let r = Permissions::from_data(&d).expect("fields").render();
        assert!(r.contains("Safari granted, Comet NOT asked yet"), "{r}");
        assert!(
            r.contains("--request-permissions") && r.contains("Automation for Comet makes"),
            "{r}"
        );
    }

    #[tokio::test]
    async fn both_hosts_reachable() {
        let (a, b) = (MockOpenAi::start().await, MockOpenAi::start().await);
        let r = check_hosts(&cfg(&a.base_url(), &b.base_url()), true).await;
        assert!(r.ok(), "{}", r.render());
        assert!(r.hosts.iter().all(|h| h.latency_ms.is_some()));
        assert!(r.render().contains("result: ok"));
    }

    #[tokio::test]
    async fn bare_origin_is_probed_under_v1() {
        let a = MockOpenAi::start().await;
        let origin = a.base_url().trim_end_matches("/v1").to_string();
        let r = check_hosts(&cfg(&origin, &a.base_url()), false).await;
        assert!(r.ok(), "{}", r.render());
        assert!(r.hosts[0].url.ends_with("/v1"));
    }

    #[tokio::test]
    async fn dead_grounder_fails_only_when_required() {
        let a = MockOpenAi::start().await;
        let dead = "http://127.0.0.1:1";
        let lenient = check_hosts(&cfg(&a.base_url(), dead), false).await;
        assert!(lenient.ok());
        assert!(lenient.render().contains("grounder host"));
        assert!(lenient.render().contains("NOT reachable"));
        let strict = check_hosts(&cfg(&a.base_url(), dead), true).await;
        assert!(!strict.ok());
    }

    #[tokio::test]
    async fn dead_planner_always_fails() {
        let a = MockOpenAi::start().await;
        let r = check_hosts(&cfg("http://127.0.0.1:1", &a.base_url()), false).await;
        assert!(!r.ok());
    }

    #[tokio::test]
    async fn unlisted_model_is_a_note_not_a_failure() {
        let a = MockOpenAi::start().await;
        let r = check_hosts(&cfg(&a.base_url(), &a.base_url()), true).await;
        assert!(r.ok());
        assert!(!r.hosts[0].notes.is_empty());
    }
}

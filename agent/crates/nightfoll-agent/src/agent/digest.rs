//! The screen digest and the tool subset in the planner prompt (workstream screen-digest).
//!
//! Off by default. `NIGHTFOLL_DIGEST` turns parts on: `digest` puts the digest in the context
//! block, `retrieval` offers only the tools the request and the screen make likely, `both` or `1`
//! does both. The planner (laptop v3 LoRA) was not trained with the digest, so this stays off
//! until the evals under `evals/digest/` prove it, and planner v4 is trained with it.

use super::*;
use nf_digest::{Digest, DigestInput, Digester, Fact, TabInfo, ToolRetriever};

/// Which parts are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DigestMode {
    /// Nothing changes.
    #[default]
    Off,
    /// The digest goes into the context block.
    Digest,
    /// Only the retrieved tools are offered.
    Retrieval,
    /// Both.
    Both,
}

impl DigestMode {
    /// Read `NIGHTFOLL_DIGEST` (`off`, `digest`, `retrieval`, `both`, `1`).
    pub(crate) fn from_env() -> Self {
        Self::parse(&std::env::var("NIGHTFOLL_DIGEST").unwrap_or_default())
    }

    /// `off`, `digest`, `retrieval`, `both` or `1`.
    pub(crate) fn parse(s: &str) -> Self {
        match Some(s) {
            Some("digest") => Self::Digest,
            Some("retrieval") => Self::Retrieval,
            Some("both") | Some("1") | Some("on") => Self::Both,
            _ => Self::Off,
        }
    }

    fn text(self) -> bool {
        matches!(self, Self::Digest | Self::Both)
    }

    fn tools(self) -> bool {
        matches!(self, Self::Retrieval | Self::Both)
    }
}

/// What lives between requests: the id memory and the tool index.
pub(crate) struct DigestState {
    pub(crate) mode: DigestMode,
    digester: Mutex<Digester>,
    retriever: std::sync::OnceLock<ToolRetriever>,
}

impl Default for DigestState {
    fn default() -> Self {
        Self::new(DigestMode::from_env())
    }
}

impl DigestState {
    /// Whether the digest text goes into the prompt on this platform (then it carries the screen
    /// and the tabs, and the other blocks that say the same are left out).
    pub(crate) fn in_prompt(&self, platform: Platform) -> bool {
        self.mode.text() && platform != Platform::Android
    }

    pub(crate) fn new(mode: DigestMode) -> Self {
        Self {
            mode,
            digester: Mutex::new({
                let mut d = Digester::new();
                // The laptop planner was not trained with the digest: tell it what the ids are.
                d.opts.legend = true;
                d
            }),
            retriever: std::sync::OnceLock::new(),
        }
    }
}

/// What the digest adds to one planner call.
pub(crate) struct DigestPlan {
    /// The digest, kept to turn its ids in the planner's calls into executor refs.
    pub(crate) digest: Digest,
    /// Text for the context block (when the mode puts the digest in the prompt).
    pub(crate) text: Option<String>,
    /// The tools to offer, core first (when the mode trims the catalogue).
    pub(crate) tools: Option<Vec<String>>,
}

impl Agent {
    /// The digest of the screen for this planner call. `None` when the mode is off, the platform
    /// has no cheap tree read (the phone's takes seconds) or nothing can be read.
    pub(super) async fn digest_plan(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        prior: &[PriorStep],
        snap: &ContextSnapshot,
    ) -> Option<DigestPlan> {
        let st = &self.digest;
        if st.mode == DigestMode::Off || self.platform == Platform::Android {
            return None;
        }
        let t0 = Instant::now();
        let els = self
            .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
            .await
            .unwrap_or_default();
        let tabs: Vec<TabInfo> = {
            let g = self.mlock();
            g.machine
                .as_ref()
                .and_then(|(m, _, _)| m.tabs.as_ref())
                .map(|t| {
                    t.tabs
                        .iter()
                        .map(|e| TabInfo {
                            index: e.index as usize,
                            title: e.title.clone(),
                            active: e.active,
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut facts: Vec<Fact> = self
            .context
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recent
            .iter()
            .map(|a| Fact {
                call: a.call.clone(),
                ok: a.ok,
                note: a.summary.clone(),
            })
            .collect();
        facts.extend(prior.iter().map(|p| Fact {
            call: p.call.brief(),
            ok: p.outcome.ok,
            note: p.outcome.summary.clone(),
        }));
        let (front, window) = self.px.front();
        let front = snap.frontmost_app.clone().unwrap_or(front);
        let window = snap.window_title.clone().unwrap_or(window);
        let input = DigestInput {
            tree: "",
            front_app: Some(&front),
            window_title: Some(&window),
            request: &tr.text,
            tabs: &tabs,
            recent: &facts,
            ..DigestInput::default()
        };
        let digest = st
            .digester
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .build_elements(els, &input);
        // Without a readable screen the retriever still trims by the words of the request alone.
        let tools = st
            .mode
            .tools()
            .then(|| {
                let r = st.retriever.get_or_init(|| {
                    ToolRetriever::with_descriptions(&self.planner.tools().descriptions())
                });
                r.select(&tr.text, digest.hints).tools
            })
            .flatten();
        if digest.text.is_empty() && tools.is_none() {
            return None;
        }
        tracing::info!(
            tokens = digest.tokens,
            build_us = digest.build_us,
            elements = digest.elements,
            tools = tools.as_ref().map_or(0, Vec::len),
            ms = t0.elapsed().as_millis() as u64,
            "screen digest"
        );
        Some(DigestPlan {
            text: (st.mode.text() && !digest.text.is_empty()).then(|| digest.text.clone()),
            tools,
            digest,
        })
    }
}

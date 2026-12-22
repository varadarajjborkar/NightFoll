//! The speech vocabulary of the moment: what a transcript may name right now. Built from the
//! screen in front (the controls of the front window, tab and window titles, menu items), the
//! things the last turns named, the running and installed apps and the well-known sites. The
//! screen part comes from the newest tree read, which [`Agent::refresh_vocab`] keeps current
//! while `listen` runs (one cheap poll of the change stream; a tree walk only after a change),
//! so the first request after the screen changed is already corrected against it. Ranking and
//! caps are `nf_digest::screen_vocabulary`'s.

use super::*;
use nf_digest::{screen_vocabulary, VocabInput, VocabOpts};
use nf_vocab::{Source, Vocabulary};

/// A screen read older than this no longer says what is visible, unless the change stream has
/// reported nothing since.
const LABEL_MAX_AGE: Duration = Duration::from_secs(45);
/// How long a read stays the screen while the stream reports no change.
const LABEL_STREAM_MAX_AGE: Duration = Duration::from_secs(600);

impl Agent {
    /// The vocabulary for an utterance that starts now.
    pub fn vocab_snapshot(&self) -> Vocabulary {
        let snap = self.context_snapshot();
        let mut windows: Vec<String> = Vec::new();
        let mut tabs: Vec<String> = Vec::new();
        let mut running: Vec<String> = Vec::new();
        windows.extend(snap.window_title.iter().cloned());
        tabs.extend(snap.tab_title.iter().cloned());
        running.extend(snap.frontmost_app.iter().cloned());
        {
            let g = self.mlock();
            if let Some((m, at, _)) = &g.machine {
                if at.elapsed() <= Duration::from_secs(120) {
                    for a in &m.apps {
                        running.push(a.name.clone());
                        windows.extend(
                            a.windows
                                .iter()
                                .filter(|w| !w.minimized)
                                .map(|w| w.title.clone()),
                        );
                    }
                    if let Some(t) = &m.tabs {
                        tabs.extend(t.tabs.iter().map(|tab| tab.title.clone()));
                    }
                }
            }
        }
        running.extend(
            self.running_sig
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .cloned(),
        );
        let els = self
            .px
            .current_elements(LABEL_MAX_AGE, LABEL_STREAM_MAX_AGE);
        let named = self.sal.named();
        let mut v = screen_vocabulary(
            &VocabInput {
                elements: &els,
                window_titles: &windows,
                tab_titles: &tabs,
                running: &running,
                installed: &self.installed,
                conversation: &named,
            },
            &VocabOpts::default(),
        );
        // The front app is on screen right now.
        if let Some(f) = &snap.frontmost_app {
            v.add(f, Source::Visible);
        }
        v
    }

    /// Read apps, windows and tabs now (a read younger than the context max age is reused),
    /// so the next [`Agent::vocab_snapshot`] is current. Cheap enough to call every second:
    /// with the executor's change stream the tree is walked only after something changed.
    pub async fn refresh_vocab(&self) {
        let cancel = CancelToken::default();
        if let Some(front) = self.refresh_front(&cancel).await {
            if self.cfg.context.rich {
                self.refresh_rich(&cancel, &front).await;
            }
        }
        if self.cfg.context.machine {
            self.read_machine(&cancel, None).await;
        }
        if self.cfg.perception.enabled && self.px.has_stream() && self.platform != Platform::Android
        {
            let mut rep = RequestReport::new("vocab".into(), String::new());
            self.px_poll(&cancel, None).await;
            // Names only, nothing is clicked from this: a quiet screen is not walked again,
            // whatever requests are allowed to reuse.
            if !self.elements_current(std::time::Duration::MAX) {
                let _ = self.px_elements(&cancel, &mut rep, None).await;
            }
        }
    }
}

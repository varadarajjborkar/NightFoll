//! The speech vocabulary of the moment: what a transcript may name right now. Read from the
//! caches the request pipeline already keeps (installed and running apps, window and tab
//! titles, the labels of the last screen read), so building it never calls the executor.
//! [`Agent::refresh_vocab`] refreshes those caches about once a second while `listen` runs.

use super::*;
use nf_vocab::{Source, Vocabulary};

/// Labels longer than this are sentences, not names.
const MAX_LABEL_CHARS: usize = 32;
/// Most screen labels taken from one read.
const MAX_LABELS: usize = 120;
/// A screen read older than this no longer says what is visible.
const LABEL_MAX_AGE: Duration = Duration::from_secs(45);

impl Agent {
    /// The vocabulary for an utterance that starts now.
    pub fn vocab_snapshot(&self) -> Vocabulary {
        let mut v = Vocabulary::new();
        // Visible first: the order of insertion does not matter, the source rank does.
        let snap = self.context_snapshot();
        for t in [&snap.window_title, &snap.tab_title].into_iter().flatten() {
            v.add_title(t, Source::Visible);
        }
        if let Some(f) = &snap.frontmost_app {
            v.add(f, Source::Visible);
        }
        {
            let g = self.mlock();
            if let Some((m, at, _)) = &g.machine {
                if at.elapsed() <= Duration::from_secs(120) {
                    for a in &m.apps {
                        v.add(&a.name, Source::Running);
                        for w in &a.windows {
                            if !w.minimized {
                                v.add_title(&w.title, Source::Visible);
                            }
                        }
                    }
                    if let Some(t) = &m.tabs {
                        for tab in &t.tabs {
                            v.add_title(&tab.title, Source::Visible);
                        }
                    }
                }
            }
        }
        let mut taken = 0;
        for l in self.px.labels(LABEL_MAX_AGE) {
            let l = l.trim();
            if l.is_empty() || l.chars().count() > MAX_LABEL_CHARS {
                continue;
            }
            v.add_title(l, Source::Visible);
            taken += 1;
            if taken >= MAX_LABELS {
                break;
            }
        }
        for n in self
            .running_sig
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            v.add(n, Source::Running);
        }
        v.extend(&self.installed, Source::Installed);
        v.add_sites();
        v
    }

    /// Read apps, windows and tabs now (a read younger than the context max age is reused),
    /// so the next [`Agent::vocab_snapshot`] is current. Cheap enough to call every second.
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
    }
}

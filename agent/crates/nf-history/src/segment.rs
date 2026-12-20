//! Rule-based episode segmentation: which events belong to the task the user is in, when a task
//! is set aside, and when an old task is picked up again.
//!
//! The affinity of an event to an episode comes from structure: the same document or file (3), the
//! same site (2), the same app (1), plus shared title words. A browser or document window that
//! carries a different site or document than the episode has is a topic change even in the same
//! app. An idle gap, a topic change or a new document ends an episode; the old one is suspended
//! and kept on a stack. A later event that shares a document or site with a suspended episode
//! resumes it (the baton). A short visit elsewhere that returns within `detour_secs` is folded
//! back in. Episodes are soft: a mistaken split costs one extra card, never a wrong action.

use crate::clean::tokens;
use crate::types::{Episode, Kind};

/// An event after cleaning, as the segmenter sees it.
#[derive(Debug, Clone, Default)]
pub struct Ev {
    /// Unix seconds.
    pub ts: i64,
    /// Kind.
    pub kind: Kind,
    /// Raw app name.
    pub app: String,
    /// Canonical app name.
    pub canon: String,
    /// Cleaned title.
    pub title: String,
    /// URL host.
    pub host: String,
    /// URL path.
    pub path: String,
    /// Document names found in the title or the file name.
    pub docs: Vec<String>,
    /// File path as stored.
    pub file: String,
    /// Cleaned request.
    pub request: String,
    /// Outcome words.
    pub outcome: String,
}

impl Ev {
    /// Whether the event describes a window (as opposed to a request or an action).
    pub fn is_window(&self) -> bool {
        !self.canon.is_empty() && !matches!(self.kind, Kind::Request | Kind::Idle)
    }
}

/// How strongly an event belongs to an episode, 0 (not at all) to 3 (same document).
pub fn affinity(ep: &Episode, ev: &Ev) -> u8 {
    if !ev.is_window() {
        return 1;
    }
    // An episode that so far holds only requests adopts the first window that follows.
    if ep.apps.is_empty() && ep.entities.is_empty() {
        return 1;
    }
    let has = |kind: &str, name: &str| {
        !name.is_empty() && ep.entities.iter().any(|e| e.kind == kind && e.name == name)
    };
    let ep_has_kind = |kind: &str| ep.entities.iter().any(|e| e.kind == kind);
    if ev.docs.iter().any(|d| has("doc", d)) || (!ev.file.is_empty() && ev.file == ep.resume_file) {
        return 3;
    }
    let overlap = {
        let t = tokens(&ev.title);
        let hay = tokens(&ep.text);
        t.iter().filter(|w| hay.contains(w)).count() >= 2
    };
    let mut conflict = false;
    if !ev.host.is_empty() {
        if has("site", &ev.host) {
            return 2;
        }
        conflict |= ep_has_kind("site");
    }
    if !ev.docs.is_empty() && ep_has_kind("doc") {
        conflict = true;
    }
    if overlap {
        return 1;
    }
    if conflict {
        return 0;
    }
    u8::from(
        ep.apps
            .iter()
            .any(|a| crate::clean::canon_app(a) == ev.canon),
    )
}

/// The words of a request that say the user will come back to it.
const LATER: &[&str] = &[
    " later ",
    " i'll ",
    " i will ",
    " i need to ",
    " remind me ",
    " come back ",
    " after this ",
    " after that ",
    " tomorrow ",
    " tonight ",
    " don't forget ",
    " save it for ",
];

/// Whether a request says the work is not finished.
pub fn is_pending(request: &str) -> bool {
    let l = format!(" {} ", request.to_lowercase());
    LATER.iter().any(|p| l.contains(p))
}

/// Whether a request says the task is finished.
pub fn is_done(request: &str) -> bool {
    let l = format!(" {} ", request.to_lowercase().replace(['.', ',', '!'], " "));
    [
        " i'm done ",
        " i am done ",
        " i'm finished ",
        " i am finished ",
        " that's all ",
        " that is all ",
        " all done ",
        " done with ",
        " finished with ",
        " mark it done ",
        " mark that done ",
    ]
    .iter()
    .any(|p| l.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Entity;

    fn ep(sites: &[&str], docs: &[&str], apps: &[&str]) -> Episode {
        let mut e = Episode {
            apps: apps.iter().map(|s| s.to_string()).collect(),
            text: "kv cache paging arxiv".into(),
            ..Episode::default()
        };
        for s in sites {
            e.entities.push(Entity {
                kind: "site".into(),
                name: s.to_string(),
            });
        }
        for d in docs {
            e.entities.push(Entity {
                kind: "doc".into(),
                name: d.to_string(),
            });
        }
        e
    }

    fn win(app: &str, host: &str, docs: &[&str], title: &str) -> Ev {
        Ev {
            kind: Kind::Focus,
            app: app.into(),
            canon: crate::clean::canon_app(app),
            host: host.into(),
            docs: docs.iter().map(|s| s.to_string()).collect(),
            title: title.into(),
            ..Ev::default()
        }
    }

    #[test]
    fn same_document_site_and_app_rank_in_that_order() {
        let e = ep(
            &["arxiv.org"],
            &["lease.pdf"],
            &["Google Chrome", "Preview"],
        );
        assert_eq!(affinity(&e, &win("Preview", "", &["lease.pdf"], "x")), 3);
        assert_eq!(
            affinity(&e, &win("Google Chrome", "arxiv.org", &[], "x")),
            2
        );
        let notes = ep(&[], &[], &["Notes"]);
        assert_eq!(affinity(&notes, &win("Notes", "", &[], "todo")), 1);
        assert_eq!(affinity(&notes, &win("Slack", "", &[], "general")), 0);
    }

    #[test]
    fn a_different_site_or_document_in_the_same_app_is_a_topic_change() {
        let e = ep(&["arxiv.org"], &[], &["Google Chrome"]);
        assert_eq!(
            affinity(&e, &win("Google Chrome", "amazon.com", &[], "Headphones")),
            0
        );
        let d = ep(&[], &["lease.pdf"], &["Preview"]);
        assert_eq!(
            affinity(&d, &win("Preview", "", &["invoice.pdf"], "invoice.pdf")),
            0
        );
        // shared title words pull it back
        assert_eq!(
            affinity(
                &e,
                &win(
                    "Google Chrome",
                    "scholar.google.com",
                    &[],
                    "KV cache paging results"
                )
            ),
            1
        );
    }

    #[test]
    fn later_and_done_cues() {
        assert!(is_pending("I'll sign this later"));
        assert!(is_pending("remind me about this"));
        assert!(!is_pending("open Notes"));
        assert!(is_done("ok I'm done with this"));
        assert!(is_done("that's all"));
        assert!(!is_done("open the done folder"));
    }
}

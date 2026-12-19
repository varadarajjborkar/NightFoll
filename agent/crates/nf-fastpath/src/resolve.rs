//! One place that turns a spoken name into something the fast path may act on.
//!
//! Tiers, in order: installed or aliased apps, near-miss snapping onto them,
//! spoken or written web addresses validated against the Public Suffix List,
//! the service table and the offline top-sites list, and a one-edit fuzzy
//! match on long site names. Nothing here touches the network.

use crate::apps::{AppHit, AppIndex, AppTier};
use crate::bookmarks::Bookmarks;
use crate::sites::{self, SiteTier};
use crate::{psl, spoken};

/// One resolution step, recorded so the evals can report hit and false-match
/// rates per tier and the UI can say what was understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// Tier name: `app_installed`, `app_alias`, `app_snapped`, `site_spoken`,
    /// `site_bookmark`, `site_brand`, `site_exact`, `site_fuzzy`, `site_search`, `ref_front`,
    /// `ref_last`.
    pub tier: &'static str,
    /// What the user said.
    pub input: String,
    /// What it became.
    pub output: String,
}

/// App and site resolver.
#[derive(Debug, Clone)]
pub struct Resolver {
    apps: AppIndex,
    bookmarks: Bookmarks,
}

impl Default for Resolver {
    fn default() -> Self {
        Self::new(AppIndex::default())
    }
}

/// Words that point at something instead of naming it.
pub(crate) const REF_WORDS: &[&str] = &[
    "it",
    "that",
    "this",
    "these",
    "those",
    "them",
    "current",
    "front",
    "frontmost",
    "active",
    "last",
    "other",
    "same",
    "previous",
    "there",
    "here",
    "one",
    "ones",
];

/// Whether `spoken` contains a reference word ("it", "this app", "the last one").
pub(crate) fn has_reference(spoken: &str) -> bool {
    spoken
        .split_whitespace()
        .any(|w| REF_WORDS.contains(&w.to_ascii_lowercase().as_str()))
}

impl Resolver {
    /// Resolver over `apps`. Builds the vendored indexes now.
    pub fn new(apps: AppIndex) -> Self {
        sites::warm();
        let _ = psl::registrable("example.com");
        Self {
            apps,
            bookmarks: Bookmarks::default(),
        }
    }

    /// Add the user's bookmarks as a site source (after spoken addresses,
    /// before the vendored lists; never ahead of an installed app).
    pub fn with_bookmarks(mut self, bookmarks: Bookmarks) -> Self {
        self.bookmarks = bookmarks;
        self
    }

    /// The bookmarks in use.
    pub fn bookmarks(&self) -> &Bookmarks {
        &self.bookmarks
    }

    /// The app index.
    pub fn apps(&self) -> &AppIndex {
        &self.apps
    }

    /// Resolve an app name. Reference words never resolve here.
    pub fn app(&self, spoken: &str) -> Option<(AppHit, Resolution)> {
        if has_reference(spoken) {
            return None;
        }
        let hit = self.apps.resolve(spoken, true)?;
        let tier = match hit.tier {
            AppTier::Installed => "app_installed",
            AppTier::Alias => "app_alias",
            AppTier::Snapped => "app_snapped",
        };
        let r = Resolution {
            tier,
            input: spoken.to_string(),
            output: hit.name.clone(),
        };
        Some((hit, r))
    }

    /// Whether `spoken` is exactly an installed, running or aliased app
    /// (no snapping). Used to decide between an app and a site of that name.
    pub fn is_app_exactly(&self, spoken: &str) -> bool {
        !has_reference(spoken) && self.apps.resolve(spoken, false).is_some()
    }

    /// Resolve a web address or site name to a URL.
    pub fn site(&self, spoken_text: &str, fuzzy: bool) -> Option<(String, Resolution)> {
        let first = spoken_text
            .split_whitespace()
            .next()
            .map(str::to_ascii_lowercase);
        if matches!(first.as_deref(), Some("my" | "our" | "your")) {
            return None; // "my notes" is the user's thing, not a site
        }
        let text = strip_site_words(spoken_text);
        if text.is_empty() || has_reference(&text) {
            return None;
        }
        if let Some(u) = spoken::parse(&text) {
            let r = Resolution {
                tier: "site_spoken",
                input: spoken_text.to_string(),
                output: u.url.clone(),
            };
            return Some((u.url, r));
        }
        if let Some(url) = self.bookmarks.find(&text) {
            let r = Resolution {
                tier: "site_bookmark",
                input: spoken_text.to_string(),
                output: url.to_string(),
            };
            return Some((url.to_string(), r));
        }
        let hit = sites::lookup(&text, fuzzy)?;
        let tier = match hit.tier {
            SiteTier::Brand => "site_brand",
            SiteTier::Exact => "site_exact",
            SiteTier::Fuzzy => "site_fuzzy",
        };
        let url = format!("https://{}", hit.domain);
        let r = Resolution {
            tier,
            input: spoken_text.to_string(),
            output: url.clone(),
        };
        Some((url, r))
    }
}

/// Drop a leading article and trailing "website", "site", "web page", "page".
fn strip_site_words(s: &str) -> String {
    let mut words: Vec<&str> = s.split_whitespace().collect();
    while words.first().is_some_and(|w| w.eq_ignore_ascii_case("the")) {
        words.remove(0);
    }
    loop {
        let n = words.len();
        if n >= 2 {
            let last = words[n - 1].to_ascii_lowercase();
            let prev = words[n - 2].to_ascii_lowercase();
            if (prev == "web" && matches!(last.as_str(), "page" | "site"))
                || (prev == "home" && last == "page")
            {
                words.truncate(n - 2);
                continue;
            }
        }
        if n >= 2
            && matches!(
                words[n - 1].to_ascii_lowercase().as_str(),
                "website" | "site" | "webpage" | "page"
            )
        {
            words.pop();
            continue;
        }
        break;
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r() -> Resolver {
        Resolver::new(AppIndex::new(["Safari", "Notes"]))
    }

    #[test]
    fn sites_by_tier() {
        let r = r();
        let (u, x) = r.site("youtube dot com", false).unwrap();
        assert_eq!((u.as_str(), x.tier), ("https://youtube.com", "site_spoken"));
        let (u, x) = r.site("flipkart", false).unwrap();
        assert_eq!((u.as_str(), x.tier), ("https://flipkart.com", "site_exact"));
        let (u, x) = r.site("the google calendar website", false).unwrap();
        assert_eq!(
            (u.as_str(), x.tier),
            ("https://calendar.google.com", "site_brand")
        );
        assert!(r.site("the door", true).is_none());
        assert!(r.site("this site", true).is_none());
    }

    #[test]
    fn references_never_resolve_as_apps() {
        let r = r();
        for w in [
            "it",
            "that",
            "this app",
            "the current app",
            "the last one",
            "current",
        ] {
            assert!(r.app(w).is_none(), "{w}");
        }
        assert!(r.app("safari").is_some());
    }
}

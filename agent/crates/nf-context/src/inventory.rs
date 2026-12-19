//! Installed-app inventory: a persisted list of app names and the diff
//! against the previous scan.
//!
//! The list comes from the same read-only folder scan the fast path uses.
//! It is stored as JSON in the NightFoll data folder (local only). Each
//! refresh compares the new list with the stored one and reports which apps
//! are new and which are gone, so the planner can say "Zoom was uninstalled"
//! instead of guessing.

use crate::machine::InventorySummary;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

/// Most names listed in a summary (the rest are counted).
pub const MAX_LISTED: usize = 8;

/// The stored inventory.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Inventory {
    /// Installed app names, sorted.
    pub names: BTreeSet<String>,
    /// Unix seconds of the scan.
    pub scanned_at: u64,
    /// Names removed by the last diff with the unix time they vanished, so a
    /// later "open zoom" can say when it was uninstalled. Capped.
    #[serde(default)]
    pub gone: Vec<(String, u64)>,
}

/// Result of comparing a fresh scan with the stored inventory.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InventoryDiff {
    /// Installed since the stored scan.
    pub added: Vec<String>,
    /// Gone since the stored scan.
    pub removed: Vec<String>,
    /// There was no stored scan.
    pub first_scan: bool,
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Inventory {
    /// Build from a scan.
    pub fn from_names<S: AsRef<str>>(names: impl IntoIterator<Item = S>, now: u64) -> Self {
        Self {
            names: names
                .into_iter()
                .map(|n| n.as_ref().trim().to_string())
                .filter(|n| !n.is_empty())
                .collect(),
            scanned_at: now,
            gone: Vec::new(),
        }
    }

    /// Whether `name` is installed (case, spaces and punctuation ignored).
    pub fn contains(&self, name: &str) -> bool {
        let k = norm(name);
        !k.is_empty() && self.names.iter().any(|n| norm(n) == k)
    }

    /// When `name` was seen to vanish, if it did.
    pub fn gone_since(&self, name: &str) -> Option<u64> {
        let k = norm(name);
        self.gone
            .iter()
            .find(|(n, _)| norm(n) == k)
            .map(|(_, t)| *t)
    }

    /// Compare `self` (the stored scan) with `fresh` and return the fresh
    /// inventory with its `gone` history carried over, plus the diff.
    pub fn diff_with(&self, fresh: Inventory, first_scan: bool) -> (Inventory, InventoryDiff) {
        if first_scan {
            return (
                fresh,
                InventoryDiff {
                    first_scan: true,
                    ..Default::default()
                },
            );
        }
        let old_keys: std::collections::HashSet<String> =
            self.names.iter().map(|n| norm(n)).collect();
        let new_keys: std::collections::HashSet<String> =
            fresh.names.iter().map(|n| norm(n)).collect();
        let added: Vec<String> = fresh
            .names
            .iter()
            .filter(|n| !old_keys.contains(&norm(n)))
            .cloned()
            .collect();
        let removed: Vec<String> = self
            .names
            .iter()
            .filter(|n| !new_keys.contains(&norm(n)))
            .cloned()
            .collect();
        let mut next = fresh;
        let mut gone: Vec<(String, u64)> = self
            .gone
            .iter()
            .filter(|(n, _)| !new_keys.contains(&norm(n)))
            .cloned()
            .collect();
        for r in &removed {
            gone.push((r.clone(), next.scanned_at));
        }
        let skip = gone.len().saturating_sub(64);
        next.gone = gone.split_off(skip);
        (
            next,
            InventoryDiff {
                added,
                removed,
                first_scan: false,
            },
        )
    }

    /// Load from `path`. A missing or unreadable file is `None` (the next
    /// scan then counts as the first).
    pub fn load(path: &Path) -> Option<Inventory> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Write atomically (temp file in the same folder, then rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)
    }
}

impl InventoryDiff {
    /// The summary the planner block uses.
    pub fn summary(&self, count: usize) -> InventorySummary {
        InventorySummary {
            count,
            added: self.added.iter().take(MAX_LISTED).cloned().collect(),
            removed: self.removed.iter().take(MAX_LISTED).cloned().collect(),
            first_scan: self.first_scan,
        }
    }
}

impl Inventory {
    /// Summary for the prompt: the diff plus apps seen to vanish within the
    /// last `days` days (so "open Zoom" still knows Zoom was uninstalled
    /// after the next scan has an empty diff).
    pub fn summary(&self, diff: &InventoryDiff, now: u64, days: u64) -> InventorySummary {
        let mut s = diff.summary(self.names.len());
        let cutoff = now.saturating_sub(days * 86_400);
        for (n, t) in &self.gone {
            if *t >= cutoff && !s.removed.contains(n) && s.removed.len() < MAX_LISTED {
                s.removed.push(n.clone());
            }
        }
        s
    }
}

/// Scan, diff and persist in one step. `scan` returns the current names.
/// `path` of `None` keeps nothing on disk (the diff is then against `prev`).
pub fn refresh(
    prev: Option<&Inventory>,
    fresh_names: Vec<String>,
    now: u64,
    path: Option<&Path>,
) -> (Inventory, InventoryDiff) {
    let fresh = Inventory::from_names(fresh_names, now);
    let (next, diff) = match prev {
        Some(p) => p.diff_with(fresh, false),
        None => Inventory::default().diff_with(fresh, true),
    };
    if let Some(p) = path {
        if diff.first_scan || !diff.added.is_empty() || !diff.removed.is_empty() {
            let _ = next.save(p);
        }
    }
    (next, diff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_scan_has_no_diff() {
        let (inv, d) = refresh(None, vec!["Notes".into(), "Zoom".into()], 10, None);
        assert!(d.first_scan && d.added.is_empty() && d.removed.is_empty());
        assert!(inv.contains("zoom") && inv.contains("Notes"));
    }

    #[test]
    fn diff_reports_new_and_gone_and_remembers_when() {
        let (a, _) = refresh(None, vec!["Notes".into(), "Zoom".into()], 10, None);
        let (b, d) = refresh(Some(&a), vec!["Notes".into(), "Figma".into()], 20, None);
        assert_eq!(d.added, vec!["Figma"]);
        assert_eq!(d.removed, vec!["Zoom"]);
        assert_eq!(b.gone_since("zoom"), Some(20));
        // reinstalled: no longer gone
        let (c, d2) = refresh(Some(&b), vec!["Notes".into(), "Zoom".into()], 30, None);
        assert_eq!(d2.added, vec!["Zoom"]);
        assert_eq!(c.gone_since("Zoom"), None);
    }

    #[test]
    fn spelling_variants_do_not_count_as_changes() {
        let (a, _) = refresh(None, vec!["Google Chrome".into()], 1, None);
        let (_, d) = refresh(Some(&a), vec!["google-chrome".into()], 2, None);
        assert!(d.added.is_empty() && d.removed.is_empty());
    }

    #[test]
    fn persists_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("ctx").join("inventory.json");
        let (a, _) = refresh(None, vec!["Notes".into()], 5, Some(&p));
        assert_eq!(Inventory::load(&p), Some(a.clone()));
        let (_, d) = refresh(
            Inventory::load(&p).as_ref(),
            vec!["Notes".into(), "X".into()],
            6,
            Some(&p),
        );
        assert_eq!(d.added, vec!["X"]);
        assert!(Inventory::load(&p).unwrap().contains("x"));
        assert_eq!(Inventory::load(&dir.path().join("nope.json")), None);
    }

    #[test]
    fn summary_caps_the_listed_names() {
        let d = InventoryDiff {
            added: (0..20).map(|i| format!("A{i}")).collect(),
            ..Default::default()
        };
        assert_eq!(d.summary(300).added.len(), MAX_LISTED);
    }
}

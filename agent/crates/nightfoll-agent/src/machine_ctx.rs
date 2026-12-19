//! Host side of the machine context: the cached buckets, the installed-app
//! inventory, the session memory, and the small helpers of missing-app
//! recovery. All of it is read-only with respect to the machine.

use nf_config::Config;
use nf_context::{
    Inventory, InventoryDiff, Machine, Memory, MemoryConfig, Offer, RecentFile, Wants,
};
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch.
pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Everything the provider keeps between requests.
pub(crate) struct MachineState {
    /// Last machine read and when it was taken.
    pub machine: Option<(Machine, Instant, Wants)>,
    /// Installed apps now, with the apps seen to vanish.
    pub inventory: Inventory,
    /// Change at the last scan.
    pub diff: InventoryDiff,
    /// Session memory.
    pub memory: Memory,
    /// Inventory file, when the inventory is persisted.
    pub inventory_path: Option<PathBuf>,
    /// Memory file, when the compacted layer is persisted.
    pub memory_path: Option<PathBuf>,
}

/// Memory settings from the config.
pub(crate) fn memory_config(cfg: &Config) -> MemoryConfig {
    let m = &cfg.context.memory;
    MemoryConfig {
        enabled: m.enabled,
        keep_turns: m.keep_turns,
        turn_ttl_s: m.turn_ttl_min * 60,
        entity_ttl_s: m.entity_ttl_min * 60,
        ..MemoryConfig::default()
    }
}

impl MachineState {
    /// Load the saved inventory, scan, diff and (optionally) save.
    /// `previous` seeds the earlier inventory (tests and trials).
    pub fn new(
        cfg: &Config,
        names: Vec<String>,
        previous: Option<Vec<String>>,
        persist_inventory: bool,
        now: u64,
    ) -> Self {
        let inventory_path = persist_inventory.then(|| cfg.inventory_file());
        let prev = match (&previous, &inventory_path) {
            (Some(p), _) => Some(Inventory::from_names(p.clone(), now.saturating_sub(1))),
            (None, Some(path)) => Inventory::load(path),
            _ => None,
        };
        let (inventory, diff) =
            nf_context::refresh_inventory(prev.as_ref(), names, now, inventory_path.as_deref());
        let memory_path = cfg.context.memory.persist.then(|| cfg.memory_file());
        let mcfg = memory_config(cfg);
        let memory = match &memory_path {
            Some(p) => Memory::load(mcfg, p),
            None => Memory::new(mcfg),
        };
        Self {
            machine: None,
            inventory,
            diff,
            memory,
            inventory_path,
            memory_path,
        }
    }

    /// Scan again; the diff is against the previous scan.
    pub fn rescan(&mut self, names: Vec<String>, now: u64) {
        let (inv, diff) = nf_context::refresh_inventory(
            Some(&self.inventory),
            names,
            now,
            self.inventory_path.as_deref(),
        );
        // A scan with no change keeps the last change visible for a while.
        if !(diff.added.is_empty() && diff.removed.is_empty()) {
            self.diff = diff;
        }
        self.inventory = inv;
    }

    /// Save the compacted memory when persistence is on.
    pub fn save_memory(&self) {
        if let Some(p) = &self.memory_path {
            let _ = self.memory.save(p);
        }
    }
}

/// Whether a cached read with `have` serves a request needing `need`.
pub(crate) fn covers(have: &Wants, need: &Wants) -> bool {
    (!need.apps || have.apps) && (!need.tabs || have.tabs) && (!need.files || have.files)
}

/// Names (never contents) of the newest files in Downloads, Desktop and
/// Documents, changed within a week, newest first.
pub(crate) fn recent_files(now: u64) -> Vec<RecentFile> {
    let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for folder in ["Downloads", "Desktop", "Documents"] {
        let Ok(rd) = std::fs::read_dir(PathBuf::from(&home).join(folder)) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            if !md.is_file() {
                continue;
            }
            let Some(m) = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            else {
                continue;
            };
            let age = now.saturating_sub(m.as_secs());
            if age <= 7 * 86_400 {
                out.push(RecentFile {
                    name,
                    folder: folder.to_string(),
                    age_s: age,
                });
            }
        }
    }
    out.sort_by_key(|f| f.age_s);
    out.truncate(6);
    out
}

/// Plus-encode a name for a search address.
pub(crate) fn plus_encode(s: &str) -> String {
    let mut out = String::new();
    for w in s.split_whitespace() {
        if !out.is_empty() {
            out.push('+');
        }
        for b in w.bytes() {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// The offer for a missing app. `site` is a domain when one is known.
pub(crate) fn make_offer(app: &str, site: Option<&str>, now: u64) -> Offer {
    let q = plus_encode(app);
    Offer {
        app: app.to_string(),
        site_url: match site {
            Some(d) => format!("https://{d}"),
            None => format!("https://duckduckgo.com/?q=%5C{q}"),
        },
        install_url: format!("https://duckduckgo.com/?q={q}+download"),
        at: now,
    }
}

/// `2026-12-18` from Unix seconds.
pub(crate) fn date_of(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// What the user said to a standing offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OfferAnswer {
    /// Open the website.
    Site,
    /// Look for the download.
    Install,
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `text` is a short answer to an offer.
pub(crate) fn offer_answer(text: &str) -> Option<OfferAnswer> {
    match norm(text).as_str() {
        "yes"
        | "yeah"
        | "yep"
        | "sure"
        | "ok"
        | "okay"
        | "yes please"
        | "please do"
        | "do it"
        | "the website"
        | "website"
        | "the site"
        | "open the website"
        | "open the site"
        | "open its website"
        | "open its site"
        | "show me the website" => Some(OfferAnswer::Site),
        "install it"
        | "download it"
        | "the download"
        | "download"
        | "install"
        | "yes install it"
        | "look for the download"
        | "find the download"
        | "get it" => Some(OfferAnswer::Install),
        _ => None,
    }
}

/// Whether `text` asks to clear the memory.
pub(crate) fn is_forget(text: &str) -> bool {
    matches!(
        norm(text).as_str(),
        "forget that"
            | "forget it"
            | "forget everything"
            | "forget what i said"
            | "clear your memory"
            | "clear the memory"
            | "forget the last request"
            | "forget my requests"
    )
}

/// Capitalise each word (the user said "zoom").
pub(crate) fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The user-facing line when the app is missing.
pub(crate) fn missing_message(app: &str, gone_on: Option<u64>) -> String {
    match gone_on {
        Some(t) => format!(
            "{app} is not installed (I saw it removed on {}). I can open its website or look for the download. Say yes for the website, or install it for the download.",
            date_of(t)
        ),
        None => format!(
            "{app} is not installed. I can open its website or look for the download. Say yes for the website, or install it for the download."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_encoding() {
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(date_of(1_797_000_000), "2026-12-11");
        assert_eq!(plus_encode("Visual Studio Code"), "Visual+Studio+Code");
        assert_eq!(plus_encode("a&b c"), "a%26b+c");
    }

    #[test]
    fn offer_has_site_and_download_links() {
        let o = make_offer("Zoom", Some("zoom.us"), 5);
        assert_eq!(o.site_url, "https://zoom.us");
        assert_eq!(o.install_url, "https://duckduckgo.com/?q=Zoom+download");
        let o = make_offer("Obscure App", None, 5);
        assert_eq!(o.site_url, "https://duckduckgo.com/?q=%5CObscure+App");
    }

    #[test]
    fn answers_and_forget_phrases() {
        assert_eq!(offer_answer("Yes."), Some(OfferAnswer::Site));
        assert_eq!(offer_answer("the website"), Some(OfferAnswer::Site));
        assert_eq!(offer_answer("Install it!"), Some(OfferAnswer::Install));
        assert_eq!(offer_answer("open safari"), None);
        assert!(is_forget("Forget that."));
        assert!(!is_forget("forget the volume"));
    }

    #[test]
    fn message_mentions_the_removal_date_when_known() {
        assert!(missing_message("Zoom", Some(1_797_000_000)).contains("removed on 2026-12-11"));
        assert!(!missing_message("Zoom", None).contains("removed"));
    }
}

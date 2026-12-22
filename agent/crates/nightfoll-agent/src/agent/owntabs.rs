//! Which tab a close means, when the words name it by history.
//!
//! "Close the previous tab" and "the tab you opened" are about the agent's own tabs, and a tab the
//! user opened is never closed on a guess. The agent keeps the tabs it opened; a close that asks
//! by history runs on the newest of those still open, and anything unsure is a question. A tab
//! position the user never said (the planner's `index: -1`) is not used, and "I asked you to
//! close ..." right after a close does not take a second tab.

use nf_context::TabEntry;
use nf_core_types::ToolCall;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How many opened tabs are kept.
const KEEP: usize = 8;
/// How long a close counts as "the one just done".
const JUST: Duration = Duration::from_secs(90);

#[derive(Default)]
pub(crate) struct OwnTabs {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    opened: Vec<Opened>,
    closed: Option<(Instant, String)>,
}

#[derive(Clone, Debug)]
struct Opened {
    title: String,
    host: String,
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// A title without the unread count and the decoration some browsers append.
fn plain(title: &str) -> String {
    let t = nf_screen::strip_decoration(title);
    let t = t.trim();
    match t.strip_prefix('(').and_then(|r| r.split_once(") ")) {
        Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit() || c == '+') => rest.to_lowercase(),
        _ => t.to_lowercase(),
    }
}

fn host_of(url: &str) -> String {
    let u = url.split_once("//").map_or(url, |x| x.1);
    u.split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_lowercase()
}

/// Whether the words name a tab by what happened to it: "previous", "the one you opened".
fn by_history(w: &[String]) -> bool {
    let has = |x: &str| w.iter().any(|y| y == x);
    has("previous")
        || has("previously")
        || has("earlier")
        || has("opened")
        || (has("before") && has("tab"))
}

/// Whether the words say a position or a number.
fn says_position(w: &[String]) -> bool {
    const PLACE: &[&str] = &[
        "last",
        "first",
        "second",
        "third",
        "fourth",
        "fifth",
        "sixth",
        "seventh",
        "eighth",
        "ninth",
        "rightmost",
        "leftmost",
        "end",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "right",
        "left",
        "next",
        "other",
    ];
    w.iter()
        .any(|x| PLACE.contains(&x.as_str()) || x.chars().any(|c| c.is_ascii_digit()))
}

/// The user says again what they had asked for: the thing just done was not it.
fn reasserts(w: &[String]) -> bool {
    w.windows(2)
        .any(|p| p[0] == "i" && matches!(p[1].as_str(), "asked" | "said" | "told" | "meant"))
}

fn choices(tabs: &[TabEntry]) -> String {
    let t: Vec<String> = tabs
        .iter()
        .rev()
        .take(3)
        .map(|t| format!("\"{}\"", nf_screen::strip_decoration(&t.title)))
        .collect();
    t.join(" or ")
}

impl OwnTabs {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The agent opened a tab: `active` is the selected tab after it, `url` what was asked for.
    pub(crate) fn note_opened(&self, active: Option<&TabEntry>, url: &str) {
        let mut g = self.lock();
        let host = active
            .map(|t| host_of(&t.url))
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| host_of(url));
        let title = active.map(|t| plain(&t.title)).unwrap_or_default();
        g.opened.push(Opened { title, host });
        if g.opened.len() > KEEP {
            g.opened.remove(0);
        }
    }

    /// A tab was closed.
    pub(crate) fn note_closed(&self, summary: &str) {
        let mut g = self.lock();
        g.closed = Some((Instant::now(), summary.to_string()));
        let s = summary.to_lowercase();
        if let Some(i) = g
            .opened
            .iter()
            .rposition(|o| !o.title.is_empty() && s.contains(&o.title))
        {
            g.opened.remove(i);
        }
    }

    /// The open tab of the agent's newest one that is still there: by title, else the only tab of
    /// its site. `Err` when two tabs could be it.
    fn newest_open(&self, tabs: &[TabEntry]) -> Result<Option<u32>, ()> {
        let g = self.lock();
        for o in g.opened.iter().rev() {
            let by_title: Vec<&TabEntry> = tabs
                .iter()
                .filter(|t| !o.title.is_empty() && plain(&t.title) == o.title)
                .collect();
            let site = o.host.split('.').next().unwrap_or("").to_string();
            let hits = if by_title.is_empty() {
                tabs.iter()
                    .filter(|t| {
                        (!o.host.is_empty() && host_of(&t.url) == o.host)
                            || (site.len() > 2 && plain(&t.title).contains(&site))
                    })
                    .collect()
            } else {
                by_title
            };
            match hits.as_slice() {
                [] => continue,
                [t] => return Ok(Some(t.index)),
                // Tabs that read the same: the one opened last sits furthest along.
                [first, rest @ ..]
                    if rest.iter().all(|t| plain(&t.title) == plain(&first.title)) =>
                {
                    return Ok(hits.iter().map(|t| t.index).max())
                }
                _ => return Err(()),
            }
        }
        Ok(None)
    }

    /// Whether a close in `calls` needs the open tabs to be judged.
    /// An index from a rule or from memory came from the words; only the planner's is doubted.
    pub(crate) fn needs(&self, calls: &[ToolCall], request: &str, planned: bool) -> bool {
        let w = words(request);
        calls.iter().any(|c| {
            c.name == "browser_tab_close"
                && c.arguments.get("match").is_none()
                && (by_history(&w)
                    || (planned && c.arguments.get("index").is_some() && !says_position(&w))
                    || (reasserts(&w) && self.just_closed().is_some()))
        })
    }

    fn just_closed(&self) -> Option<String> {
        self.lock()
            .closed
            .as_ref()
            .filter(|(at, _)| at.elapsed() < JUST)
            .map(|(_, s)| s.clone())
    }

    /// Point each close at the tab the words mean, or say what to ask. `Err` is the question.
    pub(crate) fn resolve(
        &self,
        calls: &mut [ToolCall],
        request: &str,
        tabs: &[TabEntry],
    ) -> Result<(), String> {
        let w = words(request);
        let ask = |lead: &str| {
            if tabs.is_empty() {
                format!("{lead} Which tab do you mean?")
            } else {
                format!("{lead} Which tab do you mean: {}?", choices(tabs))
            }
        };
        let current = w.iter().any(|x| matches!(x.as_str(), "this" | "current"));
        for c in calls.iter_mut() {
            if c.name != "browser_tab_close" || c.arguments.get("match").is_some() {
                continue;
            }
            if reasserts(&w) && !current && self.just_closed().is_some() {
                return Err(ask("I closed one just before, so I did not close another."));
            }
            if by_history(&w) && !current {
                match self.newest_open(tabs) {
                    Ok(Some(i)) => {
                        if let Some(o) = c.arguments.as_object_mut() {
                            o.insert("index".into(), json!(i));
                        }
                    }
                    Ok(None) => {
                        return Err(ask("I do not have a tab of my own to close."));
                    }
                    Err(()) => {
                        return Err(ask("I am not sure which tab I opened."));
                    }
                }
            } else if c.arguments.get("index").and_then(Value::as_i64).is_some()
                && !says_position(&w)
            {
                if current {
                    if let Some(o) = c.arguments.as_object_mut() {
                        o.remove("index");
                    }
                } else {
                    return Err(ask("I did not close anything."));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(index: u32, title: &str, active: bool) -> TabEntry {
        TabEntry {
            index,
            title: title.into(),
            url: String::new(),
            active,
        }
    }

    fn close(args: Value) -> Vec<ToolCall> {
        vec![ToolCall::new("browser_tab_close", args)]
    }

    #[test]
    fn a_close_by_history_takes_the_agents_own_tab() {
        let own = OwnTabs::default();
        let tabs = vec![
            tab(1, "Course portal", false),
            tab(2, "(3) Wikipedia", true),
            tab(3, "Inbox - Mail", false),
        ];
        own.note_opened(Some(&tabs[1]), "https://wikipedia.org");
        for said in [
            "close the previous tab",
            "shut the tab you opened",
            "get rid of the tab you opened earlier",
        ] {
            let mut c = close(json!({"index": -1}));
            assert!(own.needs(&c, said, true), "{said}");
            own.resolve(&mut c, said, &tabs).unwrap();
            assert_eq!(c[0].arguments["index"], 2, "{said}");
        }
    }

    #[test]
    fn with_no_tab_of_its_own_it_asks() {
        let own = OwnTabs::default();
        let tabs = vec![tab(1, "Course portal", true), tab(2, "Docs", false)];
        let mut c = close(json!({"index": -1}));
        let q = own
            .resolve(&mut c, "close the previous tab", &tabs)
            .unwrap_err();
        assert!(q.contains("Which tab") && q.contains("Docs"), "{q}");
        // a position nobody said
        let mut c = close(json!({"index": -1}));
        assert!(own.resolve(&mut c, "close that tab", &tabs).is_err());
        // one that was said stays
        let mut c = close(json!({"index": -1}));
        assert!(own.resolve(&mut c, "close the last tab", &tabs).is_ok());
        assert_eq!(c[0].arguments["index"], -1);
    }

    #[test]
    fn saying_it_again_never_takes_another_tab() {
        let own = OwnTabs::default();
        let tabs = vec![tab(1, "Course portal", true)];
        own.note_closed("Closed 1 tab(s): News.");
        for said in [
            "I asked you to close the tab you had opened",
            "no, I said close that tab",
        ] {
            let mut c = close(json!({}));
            assert!(own.needs(&c, said, true), "{said}");
            assert!(own.resolve(&mut c, said, &tabs).is_err(), "{said}");
        }
        // the tab in front, named, is fine
        let mut c = close(json!({}));
        assert!(own.resolve(&mut c, "I said close this tab", &tabs).is_ok());
    }

    #[test]
    fn two_tabs_of_the_site_are_a_question_and_a_closed_one_is_forgotten() {
        let own = OwnTabs::default();
        own.note_opened(None, "https://www.reddit.com/r/rust");
        let two = vec![tab(1, "reddit: rust", true), tab(2, "reddit: go", false)];
        let mut c = close(json!({}));
        assert!(own
            .resolve(&mut c, "close the tab you opened", &two)
            .is_err());
        let own = OwnTabs::default();
        own.note_opened(Some(&two[0]), "https://reddit.com");
        own.note_closed("Closed 1 tab(s): reddit: rust.");
        let mut c = close(json!({}));
        assert!(own
            .resolve(&mut c, "close the tab you opened", &two[1..])
            .is_err());
    }
}

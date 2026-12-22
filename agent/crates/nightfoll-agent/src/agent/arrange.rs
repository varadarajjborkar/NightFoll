//! Several windows in view at once, in any wording. The fast path knows the usual phrasings; "I
//! want to see Notes and Mail at the same time" or "add Safari too, all three next to each other"
//! only opened the apps. Two or more named apps and words for being in view together make a layout.

use super::*;
use nf_fastpath::AppIndex;

/// How long the last layout is what "swap them" and "add X too" are about.
const TTL: Duration = Duration::from_secs(300);

/// The last layout made: when, the apps in order, the direction.
pub(super) type Last = Option<(Instant, Vec<String>, String)>;

const ROWS: &[&str] = &[
    "on top of",
    "one above the other",
    "one under the other",
    "above each other",
    "underneath",
    "stacked",
    "stack ",
];
const COLUMNS: &[&str] = &[
    "side by side",
    "next to each other",
    "next to one another",
    "beside each other",
    "on the left",
    "on the right",
    "split the screen",
    "split screen",
];
const TOGETHER: &[&str] = &[
    "at the same time",
    "at once",
    "together",
    "both on the screen",
    "both on screen",
    "both visible",
    "see both",
    "all visible",
];

const SWAPS: &[&str] = &[
    " swap them",
    " swap those",
    " switch them around",
    " other way round",
    " other way around",
];

fn low(text: &str) -> String {
    format!(
        " {} ",
        text.to_lowercase()
            .split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    )
}

/// The apps a sentence names, in the order said, with where each stands in the words.
fn named(text: &str, apps: &AppIndex) -> Vec<(usize, String)> {
    let raw: Vec<&str> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect();
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let hit = (1..=3usize.min(raw.len() - i)).rev().find_map(|n| {
            let cand = raw[i..i + n].join(" ");
            // A name is written as one: "see" and "top" are words, not apps.
            if !cand.starts_with(char::is_uppercase) {
                return None;
            }
            apps.resolve(&cand, false).map(|h| (n, h.name.clone()))
        });
        match hit {
            Some((n, name)) => {
                if !out.iter().any(|(_, a)| *a == name) {
                    out.push((i, name));
                }
                i += n;
            }
            None => i += 1,
        }
    }
    out
}

/// The layout the words ask for: apps in order and direction.
fn layout(
    text: &str,
    apps: &AppIndex,
    last: Option<(&[String], &str)>,
) -> Option<(Vec<String>, String)> {
    let t = low(text);
    let has = |l: &[&str]| l.iter().any(|p| t.contains(p));
    let found = named(text, apps);
    let names: Vec<String> = found.iter().map(|(_, n)| n.clone()).collect();
    let dir = if has(ROWS) {
        "rows"
    } else if has(COLUMNS) || has(TOGETHER) {
        "columns"
    } else {
        ""
    };
    if let Some((was, how)) = last {
        if SWAPS.iter().any(|p| t.contains(p)) {
            return Some((was.iter().rev().cloned().collect(), how.to_string()));
        }
        // "Add Safari too, all three next to each other": one more beside those in view.
        if names.len() == 1 && was.len() < 4 && !was.contains(&names[0]) && t.contains(" add ") {
            let mut all = was.to_vec();
            all.push(names[0].clone());
            return Some((
                all,
                if dir.is_empty() {
                    how.into()
                } else {
                    dir.into()
                },
            ));
        }
    }
    if names.len() < 2 || names.len() > 4 || dir.is_empty() {
        return None;
    }
    let mut names = names;
    // "Mail on the right and Notes on the left": the sides said, not the order.
    if names.len() == 2 {
        let after = low(&text
            .split_whitespace()
            .skip(found[0].0)
            .collect::<Vec<_>>()
            .join(" "));
        let first_side = [" right ", " bottom ", " underneath ", " below "]
            .iter()
            .filter_map(|p| after.find(p))
            .min();
        let other_side = [" left ", " top ", " above "]
            .iter()
            .filter_map(|p| after.find(p))
            .min();
        if let (Some(r), Some(l)) = (first_side, other_side) {
            if r < l && !t.contains(" on top of ") {
                names.reverse();
            }
        }
    }
    Some((names, dir.to_string()))
}

impl Agent {
    /// The call for a layout said in words the fast path has no rule for.
    pub(super) async fn arrange_said(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        if self.platform != Platform::MacOs || !self.finish_requests {
            return None;
        }
        let t = low(&tr.text);
        // "Make it fill that screen", "bigger, like the whole screen": one window, all of it.
        let whole = [
            " whole screen ",
            " entire screen ",
            " fill the screen ",
            " fill that screen ",
            " fill this screen ",
            " fill my screen ",
        ]
        .iter()
        .any(|p| t.contains(p));
        if whole
            && ["window", "it", "this"]
                .iter()
                .any(|w| t.contains(&format!(" {w} ")))
            && [" make ", " bigger ", " fill ", " take ", " expand "]
                .iter()
                .any(|v| t.contains(v))
            && !t.contains(" video ")
        {
            rep.rules.push("arrange_said".into());
            return Some(vec![ToolCall::new("window_maximize", json!({}))]);
        }
        if ![ROWS, COLUMNS, TOGETHER, SWAPS]
            .iter()
            .any(|l| l.iter().any(|p| t.contains(p)))
        {
            return None;
        }
        // The apps that run now can be named.
        self.refresh_front(cancel).await;
        let last = self.arranged.lock().unwrap_or_else(|e| e.into_inner());
        let last = last
            .as_ref()
            .filter(|(at, _, _)| at.elapsed() < TTL)
            .map(|(_, a, d)| (a.as_slice(), d.as_str()));
        let apps = self.fast.resolver().apps().clone();
        let (names, dir) = layout(&tr.text, &apps, last)?;
        rep.rules.push("arrange_said".into());
        let windows: Vec<Value> = names.iter().map(|n| json!({ "app": n })).collect();
        Some(vec![ToolCall::new(
            "window_arrange",
            json!({ "windows": windows, "direction": dir }),
        )])
    }

    /// Keep the layout that was made, for "swap them".
    pub(super) fn note_arranged(&self, steps: &[PriorStep]) {
        for s in steps
            .iter()
            .filter(|s| s.outcome.ok && s.call.name == "window_arrange")
        {
            let names: Vec<String> = s
                .call
                .arguments
                .get("windows")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|w| w.get("app").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            if names.len() > 1 {
                let dir = s
                    .call
                    .arguments
                    .get("direction")
                    .and_then(Value::as_str)
                    .unwrap_or("columns");
                *self.arranged.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((Instant::now(), names, dir.to_string()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_arranged_in_any_wording() {
        let apps = AppIndex::new(["Mosaic Notes", "Tidewriter", "Quillpad"]);
        let l = |t: &str, last: Option<(&[String], &str)>| layout(t, &apps, last);
        let two = vec!["Mosaic Notes".to_string(), "Tidewriter".to_string()];
        assert_eq!(
            l(
                "I want to see Mosaic Notes and Tidewriter at the same time, you know.",
                None
            ),
            Some((two.clone(), "columns".into()))
        );
        assert_eq!(
            l(
                "Stack Mosaic Notes on top and Quillpad underneath, one above the other.",
                None
            )
            .unwrap()
            .1,
            "rows"
        );
        assert_eq!(
            l(
                "Tidewriter on the right and Mosaic Notes on the left please",
                None
            )
            .unwrap()
            .0,
            two
        );
        assert_eq!(
            l(
                "And um, add Quillpad too, all three next to each other.",
                Some((&two, "columns"))
            )
            .unwrap()
            .0
            .len(),
            3
        );
        assert_eq!(
            l(
                "Hmm. No wait, swap them, I want Tidewriter on the left.",
                Some((&two, "columns"))
            )
            .unwrap()
            .0,
            ["Tidewriter", "Mosaic Notes"]
        );
        assert_eq!(l("Open Mosaic Notes and Tidewriter", None), None);
        assert_eq!(l("I saw them both at the same time", None), None);
    }
}

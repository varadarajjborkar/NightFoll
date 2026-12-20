//! Read candidates from a results screen or a tool result, and drop ads by structure.

use super::adapters::{Adapter, TitleFmt};
use super::{Candidate, Kind, Open};
use nf_core_types::ToolOutcome;
use nf_screen::Element;
use serde_json::Value;

/// Labels that mark an element as an ad when they are the whole label of a nearby element.
const AD_EXACT: &[&str] = &[
    "ad",
    "ads",
    "sponsored",
    "promoted",
    "advertisement",
    "sponsored result",
    "paid",
    "sponsored ad",
];

fn tidy(s: &str) -> String {
    s.trim()
        .trim_matches(|c: char| c == '\u{b7}' || c == '|' || c.is_whitespace())
        .to_lowercase()
}

fn is_ad_label(l: &str) -> bool {
    AD_EXACT.contains(&tidy(l).as_str())
}

/// The label itself says it is an ad: "Sponsored ...", "Ad \u{b7} ...", "... Promoted".
fn labelled_ad(l: &str) -> bool {
    let t = l.trim().to_lowercase();
    t.starts_with("sponsored")
        || t.starts_with("ad \u{b7}")
        || t.starts_with("ad:")
        || t.starts_with("ad -")
        || t.starts_with("promoted")
        || t.starts_with("advertisement")
        || t.contains(" sponsored ")
        || t.ends_with(" sponsored")
        || t.contains("sponsored result")
        || t.ends_with(" promoted")
        || t.contains("\u{b7} sponsored")
}

fn subtree_end(els: &[Element], i: usize) -> usize {
    let d = els[i].depth;
    let mut j = i + 1;
    while j < els.len() && els[j].depth > d {
        j += 1;
    }
    j
}

fn parent_of(els: &[Element], i: usize) -> Option<usize> {
    let d = els[i].depth;
    (0..i).rev().find(|&j| els[j].depth < d)
}

/// Split a row label into (title, source) by the adapter's format.
fn split_label(label: &str, fmt: TitleFmt) -> (String, String, String) {
    let l = label.trim();
    match fmt {
        TitleFmt::Plain => {
            let mut it = l.splitn(2, " | ");
            let t = it.next().unwrap_or("").trim().to_string();
            let s = it.next().unwrap_or("").trim().to_string();
            (t, s, String::new())
        }
        TitleFmt::SenderFirst => {
            let parts: Vec<&str> = l.split(" | ").map(str::trim).collect();
            match parts.as_slice() {
                [only] => ((*only).to_string(), String::new(), String::new()),
                [sender, subject, rest @ ..] => (
                    (*subject).to_string(),
                    (*sender).to_string(),
                    rest.join(" "),
                ),
                [] => (String::new(), String::new(), String::new()),
            }
        }
        TitleFmt::ByChannel => {
            let Some(at) = l.rfind(" by ") else {
                return (l.to_string(), String::new(), String::new());
            };
            let mut title = l[..at].trim().to_string();
            // Drop a trailing duration: "12 minutes, 3 seconds" or "1 hour, 2 minutes".
            let tw: Vec<&str> = title.split_whitespace().collect();
            let unit = |w: &str| {
                matches!(
                    w.trim_end_matches(','),
                    "second" | "seconds" | "minute" | "minutes" | "hour" | "hours"
                )
            };
            let mut cut = tw.len();
            let mut k = tw.len();
            while k >= 2
                && unit(tw[k - 1])
                && tw[k - 2]
                    .trim_end_matches(',')
                    .chars()
                    .all(|c| c.is_ascii_digit())
            {
                cut = k - 2;
                k -= 2;
            }
            if cut < tw.len() {
                title = tw[..cut].join(" ");
            }
            // The channel runs up to the view count ("3.2M views").
            let rest: Vec<&str> = l[at + 4..].split_whitespace().collect();
            let mut ch = Vec::new();
            for (n, w) in rest.iter().enumerate() {
                let numeric = w.chars().next().is_some_and(|c| c.is_ascii_digit())
                    && w.chars().all(|c| {
                        c.is_ascii_digit() || matches!(c, '.' | ',' | 'K' | 'M' | 'B' | 'k' | 'm')
                    });
                let then_views = rest
                    .get(n + 1)
                    .is_some_and(|x| matches!(*x, "views" | "view" | "watching" | "subscribers"));
                if numeric && then_views {
                    break;
                }
                ch.push(*w);
            }
            (title, ch.join(" "), String::new())
        }
    }
}

/// Candidates on a results screen, in page order, without ads.
pub fn read_elements(els: &[Element], a: &Adapter) -> Vec<Candidate> {
    let rd = &a.reader;
    let skip = |label: &str| {
        let l = label.trim().to_lowercase();
        rd.skip.iter().any(|s| {
            l == *s || l.starts_with(&format!("{s} ")) && l.split_whitespace().count() <= 2
        })
    };
    // Rows: matching role, enough words, not furniture.
    let mut rows: Vec<usize> = Vec::new();
    for (i, e) in els.iter().enumerate() {
        if !e.enabled || !rd.roles.contains(&e.role.as_str()) || e.label.trim().is_empty() {
            continue;
        }
        if skip(&e.label) || is_ad_label(&e.label) {
            continue;
        }
        let (title, _, _) = split_label(&e.label, rd.fmt);
        if title.split_whitespace().count() < rd.min_words {
            continue;
        }
        // A wrapper whose child row has the same title is not a row of its own.
        let end = subtree_end(els, i);
        if els[i + 1..end]
            .iter()
            .any(|c| rd.roles.contains(&c.role.as_str()) && c.label.trim() == e.label.trim())
        {
            continue;
        }
        rows.push(i);
    }
    let mut out: Vec<Candidate> = Vec::new();
    for (pos, &i) in rows.iter().enumerate() {
        let e = &els[i];
        let end = subtree_end(els, i);
        let mut ad = labelled_ad(&e.label) || els[i + 1..end].iter().any(|c| is_ad_label(&c.label));
        // The marker sits just before the row, at the same level ("Sponsored" then the link).
        if !ad {
            let mut j = i;
            while j > 0 {
                j -= 1;
                if rows.contains(&j) || els[j].depth < e.depth {
                    break;
                }
                if els[j].depth == e.depth && is_ad_label(&els[j].label) {
                    ad = true;
                    break;
                }
            }
        }
        // The row's own container holds only this row and carries the marker.
        if !ad {
            if let Some(p) = parent_of(els, i) {
                let pend = subtree_end(els, p);
                let rows_inside = rows.iter().filter(|&&r| r > p && r < pend).count();
                if rows_inside == 1 && els[p + 1..pend].iter().any(|c| is_ad_label(&c.label)) {
                    ad = true;
                }
            }
        }
        if ad {
            continue;
        }
        let (title, source, extra) = split_label(&e.label, rd.fmt);
        if out.iter().any(|c| c.title.eq_ignore_ascii_case(&title)) {
            continue;
        }
        let open = if e.value.starts_with("http") {
            Open::Url(e.value.clone())
        } else {
            Open::Click(e.r#ref.clone())
        };
        out.push(Candidate {
            title,
            source,
            kind: a.kind,
            open,
            position: pos,
            extra,
            age_days: None,
        });
    }
    // Positions count shown results only.
    for (n, c) in out.iter_mut().enumerate() {
        c.position = n;
    }
    out
}

/// Candidates from a `file_search` result (`data.results[]` with `path`, `name`, `modified`).
/// `now_unix` turns the ISO modified time into an age.
pub fn read_files(o: &ToolOutcome, now_unix: i64) -> Vec<Candidate> {
    let Some(list) = o.data.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .enumerate()
        .filter_map(|(n, r)| {
            let path = r.get("path").and_then(Value::as_str)?.to_string();
            let name = r
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&path)
                .to_string();
            let folder = path
                .rsplit_once('/')
                .map(|(d, _)| d.rsplit('/').next().unwrap_or("").to_string())
                .unwrap_or_default();
            let age = r
                .get("modified")
                .and_then(Value::as_str)
                .and_then(iso_to_unix)
                .map(|t| ((now_unix - t) as f64 / 86_400.0).max(0.0));
            let kind = if matches!(
                name.rsplit('.').next().map(str::to_lowercase).as_deref(),
                Some("png" | "jpg" | "jpeg" | "heic" | "gif")
            ) {
                Kind::Photo
            } else {
                Kind::File
            };
            Some(Candidate {
                title: name,
                source: folder,
                kind,
                open: Open::Path(path.clone()),
                position: n,
                extra: path,
                age_days: age,
            })
        })
        .collect()
}

/// Unix seconds of an ISO 8601 UTC time (`2026-12-20T10:00:00Z`), without a date crate.
fn iso_to_unix(s: &str) -> Option<i64> {
    let (d, t) = s.split_once('T')?;
    let mut dp = d.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (dp.next()??, dp.next()??, dp.next()??);
    let t = t.trim_end_matches('Z');
    let t = t.split(['+', '.']).next()?;
    let mut tp = t.split(':').map(|x| x.parse::<i64>().ok());
    let (hh, mm, ss) = (
        tp.next()??,
        tp.next().flatten().unwrap_or(0),
        tp.next().flatten().unwrap_or(0),
    );
    // Days from civil (Howard Hinnant).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::adapters::TABLE;
    use nf_screen::parse_tree;

    fn ad(id: &str) -> &'static Adapter {
        TABLE.iter().find(|a| a.id == id).unwrap()
    }

    #[test]
    fn youtube_rows_split_title_and_channel_and_skip_furniture() {
        let t = "e1 Window\n e2 Link \"Home\" @0,0,5,5\n e3 Link \"Speed hits 1 million subscribers 12 minutes, 3 seconds by Speed 3.2M views 1 month ago\" @0,0,5,5\n e4 Link \"Rain sounds for sleeping 10 hours by Calm Rain 100K views 2 years ago\" @0,0,5,5";
        let c = read_elements(&parse_tree(t), ad("youtube"));
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].title, "Speed hits 1 million subscribers");
        assert_eq!(c[0].source, "Speed");
        assert_eq!(c[1].source, "Calm Rain");
        assert_eq!(c[1].position, 1);
    }

    #[test]
    fn ads_go_by_label_by_child_by_sibling_and_by_container() {
        let t = "e1 Window\n e2 Link \"Sponsored Buy the fastest charger now today\" @0,0,5,5\n e3 Link \"Anker 20W USB C charger fast\" @0,0,5,5\n  e4 StaticText \"Sponsored\"\n e5 StaticText \"Ad\"\n e6 Link \"Belkin 30W wall charger white\" @0,0,5,5\n e7 Group\n  e8 StaticText \"Sponsored\"\n  e9 Link \"Mi 33W charger with cable\" @0,0,5,5\n e10 Link \"Ugreen 45W GaN charger small\" @0,0,5,5";
        let c = read_elements(&parse_tree(t), ad("amazon"));
        let titles: Vec<_> = c.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Ugreen 45W GaN charger small"]);
    }

    #[test]
    fn a_container_with_many_results_and_one_ad_keeps_the_organic_ones() {
        let t = "e1 Group\n e2 StaticText \"Sponsored\"\n e3 Link \"Promoted charger deal of the day\" @0,0,5,5\n e4 Link \"Anker 20W USB C charger fast\" @0,0,5,5\n e5 Link \"Belkin 30W wall charger white\" @0,0,5,5";
        let c = read_elements(&parse_tree(t), ad("amazon"));
        let titles: Vec<_> = c.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Anker 20W USB C charger fast",
                "Belkin 30W wall charger white"
            ]
        );
    }

    #[test]
    fn mail_rows_are_sender_subject_preview() {
        let t = "e1 Window\n e2 Row \"Prof Rao | Assignment deadline moved | Hi all, the deadline\" @0,0,5,5\n e3 Row \"Store | Sale | 50 percent\" @0,0,5,5";
        let c = read_elements(&parse_tree(t), ad("mail"));
        assert_eq!(c[0].title, "Assignment deadline moved");
        assert_eq!(c[0].source, "Prof Rao");
        assert!(c[0].extra.contains("deadline"));
        assert_eq!(c[0].open, Open::Click("e2".into()));
    }

    #[test]
    fn files_come_from_the_tool_result_with_an_age() {
        let mut o = ToolOutcome::success("2 results");
        o.data.insert(
            "results".into(),
            serde_json::json!([
                {"path":"/Users/a/Downloads/invoice.pdf","name":"invoice.pdf","modified":"2026-12-20T10:00:00Z"},
                {"path":"/Users/a/Pictures/x.png","name":"x.png"}
            ]),
        );
        let now = iso_to_unix("2026-12-21T10:00:00Z").unwrap();
        let c = read_files(&o, now);
        assert_eq!(c.len(), 2);
        assert!((c[0].age_days.unwrap() - 1.0).abs() < 0.01);
        assert_eq!(c[0].source, "Downloads");
        assert_eq!(c[1].kind, Kind::Photo);
        assert_eq!(c[1].age_days, None);
    }
}

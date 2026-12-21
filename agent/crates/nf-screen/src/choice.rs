//! "Select the other network in known networks": a choice among the rows of a list on the screen,
//! resolved from the accessibility tree. The words say which one ("the other one", "the second",
//! a name); the tree says which rows exist and which is current.

use crate::tree::Element;
use regex::Regex;
use std::sync::OnceLock;

/// Which row the user means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    /// "the other one", "another one": any row that is not the current one.
    Other,
    /// "the second one", "the first network".
    Nth(usize),
    /// The last row.
    Last,
    /// A name ("select HomeWiFi in known networks").
    Named(Vec<String>),
}

/// A parsed "select ..." request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceRequest {
    /// Which row.
    pub which: Which,
    /// Lower case words of the section the rows are in ("known networks"), when said.
    pub section: Vec<String>,
}

const ORD: &[(&str, usize)] = &[
    ("first", 1),
    ("second", 2),
    ("third", 3),
    ("fourth", 4),
    ("fifth", 5),
    ("sixth", 6),
];

fn norm(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "uh" | "um" | "please" | "could" | "you" | "can" | "would" | "just" | "kindly"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parses "select the other network in known networks", "could you select the second one", "pick
/// HomeNet in known networks". `None` for anything else.
pub fn parse_choice(text: &str) -> Option<ChoiceRequest> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"^(?:(?:and|then|now|so|yeah|ok|okay|well|no)\s+)*(?:select|choose|pick|click(?: on)?|tap|press|open|connect to|switch to|go to)\s+(?:on\s+)?(?:the\s+)?(?P<w>[a-z0-9][a-z0-9 ]{0,40}?)(?:\s+(?:in|on|from|under|of|at|within)\s+(?:the\s+)?(?P<s>[a-z][a-z ]{2,30}))?$",
        )
        .expect("choice pattern")
    });
    let t = norm(text);
    let c = re.captures(&t)?;
    let mut words: Vec<String> = c["w"].split_whitespace().map(str::to_string).collect();
    // trailing nouns: "the other network", "the second one"
    const NOUNS: &[&str] = &[
        "one", "ones", "network", "networks", "item", "items", "option", "options", "row", "entry",
        "device", "result", "choice",
    ];
    while words.last().is_some_and(|w| NOUNS.contains(&w.as_str())) && words.len() > 1 {
        words.pop();
    }
    let section: Vec<String> = c
        .name("s")
        .map(|m| m.as_str().split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();
    // A stutter in front ("the ne th the other network") is dropped when the choice word ends the phrase.
    if words.len() > 1 && words.len() <= 5 {
        let last = words[words.len() - 1].as_str();
        if last == "other"
            || last == "another"
            || last == "last"
            || ORD.iter().any(|(o, _)| *o == last)
        {
            words = vec![last.to_string()];
        }
    }
    let which = match words.as_slice() {
        [w] if w == "other" || w == "another" => Which::Other,
        [w] if w == "last" => Which::Last,
        [w] if ORD.iter().any(|(o, _)| o == w) => Which::Nth(ORD.iter().find(|(o, _)| o == w)?.1),
        [w] if NOUNS.contains(&w.as_str()) => return None,
        _ => {
            // A name needs a section, so "select the volume slider" stays out of this.
            if section.is_empty()
                || words.iter().any(|w| {
                    matches!(
                        w.as_str(),
                        "it" | "this" | "that" | "them" | "all" | "everything"
                    )
                })
            {
                return None;
            }
            Which::Named(words)
        }
    };
    Some(ChoiceRequest { which, section })
}

/// A row of a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Ref to click.
    pub r#ref: String,
    /// Row text.
    pub label: String,
    /// Marked as the current or connected one.
    pub current: bool,
}

/// What the tree gave.
#[derive(Debug, Clone, PartialEq)]
pub enum RowPick {
    /// The row to click.
    Ref {
        /// Ref to click.
        r#ref: String,
        /// Row text.
        label: String,
    },
    /// Several rows fit: ask which, with these labels.
    Ask(Vec<String>),
    /// The tree holds no list this request can be about.
    NoRows,
}

fn singular(w: &str) -> &str {
    w.strip_suffix('s').filter(|s| s.len() >= 3).unwrap_or(w)
}

fn words_of(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| singular(w).to_string())
        .collect()
}

const ROW_ROLES: &[&str] = &["Row", "Cell", "OutlineRow", "ListItem"];
const MARKS: &[&str] = &[
    "connected",
    "current",
    "checkmark",
    "in use",
    "selected",
    "active",
];

/// The rows of the list `section` names (all rows of the window when no section is named, left sidebar
/// excluded), in reading order, with their labels and whether each is the current one.
pub fn rows_of(els: &[Element], section: &[String]) -> Vec<Row> {
    let want: Vec<String> = section.iter().map(|w| singular(w).to_string()).collect();
    let mut start = 0;
    let mut min_y = i64::MIN;
    let mut heading_depth = None;
    let mut heading_x = None;
    if !want.is_empty() {
        let h = els.iter().position(|e| {
            !ROW_ROLES.contains(&e.role.as_str())
                && !matches!(e.role.as_str(), "Window" | "Application" | "Sheet")
                && {
                    let have = words_of(e.lead());
                    !have.is_empty() && want.iter().all(|w| have.contains(w))
                }
        });
        let Some(h) = h else { return Vec::new() };
        start = h + 1;
        min_y = els[h].frame.map_or(i64::MIN, |f| f.1);
        heading_depth = Some(els[h].depth);
        heading_x = els[h].frame.map(|f| f.0);
    }
    let mut rows: Vec<(usize, &Element)> = Vec::new();
    for (i, e) in els.iter().enumerate().skip(start) {
        if let Some(d) = heading_depth {
            if e.depth < d {
                break;
            }
        }
        // The next heading of the same level ends the list ("Other Networks" after "Known Networks").
        if let Some(d) = heading_depth {
            if e.depth <= d && !ROW_ROLES.contains(&e.role.as_str()) && !rows.is_empty() {
                break;
            }
        }
        if !ROW_ROLES.contains(&e.role.as_str()) || !e.enabled {
            continue;
        }
        if let Some(f) = e.frame {
            if f.1 < min_y || f.2 <= 0 || f.3 <= 0 {
                continue;
            }
            if let Some(hx) = heading_x {
                if f.0 + 4 < hx {
                    continue;
                }
            }
        }
        rows.push((i, e));
    }
    // No section: leave out the sidebar, the leftmost column of rows, when another column exists.
    if want.is_empty() {
        let xs: Vec<i64> = rows
            .iter()
            .filter_map(|(_, e)| e.frame.map(|f| f.0))
            .collect();
        if let (Some(&min), Some(&max)) = (xs.iter().min(), xs.iter().max()) {
            if max - min > 120 {
                rows.retain(|(_, e)| e.frame.is_none_or(|f| f.0 > min + 120));
            }
        }
    }
    rows.into_iter()
        .filter_map(|(i, e)| {
            let kids = els[i + 1..].iter().take_while(|k| k.depth > e.depth);
            let mut label = e.lead().to_string();
            let mut current = e.selected || e.checked;
            let mut seen = Vec::new();
            for k in kids {
                if label.is_empty() && k.role == "StaticText" && !k.lead().is_empty() {
                    label = k.lead().to_string();
                }
                seen.push(format!("{} {}", k.label, k.value).to_lowercase());
                current |= k.selected || k.checked;
            }
            let hay = format!("{} {} {}", e.label, e.value, seen.join(" ")).to_lowercase();
            current |=
                MARKS.iter().any(|m| hay.contains(m)) && e.lead().to_lowercase() != *"connected";
            (!label.is_empty()).then(|| Row {
                r#ref: e.r#ref.clone(),
                label,
                current,
            })
        })
        .collect()
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Which row the request means among `rows`.
pub fn pick_row(req: &ChoiceRequest, rows: &[Row]) -> RowPick {
    let pick = |r: &Row| RowPick::Ref {
        r#ref: r.r#ref.clone(),
        label: r.label.clone(),
    };
    if rows.is_empty() {
        return RowPick::NoRows;
    }
    match &req.which {
        Which::Nth(n) => rows.get(n - 1).map_or(
            RowPick::Ask(rows.iter().map(|r| r.label.clone()).collect()),
            pick,
        ),
        Which::Last => pick(&rows[rows.len() - 1]),
        Which::Other => {
            let others: Vec<&Row> = rows.iter().filter(|r| !r.current).collect();
            match (rows.len(), others.as_slice()) {
                (1, _) => RowPick::NoRows,
                (_, [one]) => pick(one),
                (2, _) => RowPick::Ask(rows.iter().map(|r| r.label.clone()).collect()),
                (_, many) => RowPick::Ask(many.iter().map(|r| r.label.clone()).collect()),
            }
        }
        Which::Named(words) => {
            let q = squash(&words.join(""));
            let hits: Vec<&Row> = rows
                .iter()
                .filter(|r| {
                    squash(&r.label).contains(&q) || (q.len() >= 4 && q.contains(&squash(&r.label)))
                })
                .collect();
            match hits.as_slice() {
                [one] => pick(one),
                [] => RowPick::NoRows,
                many => RowPick::Ask(many.iter().map(|r| r.label.clone()).collect()),
            }
        }
    }
}

/// The question for an ambiguous pick, as a specific choice.
pub fn question(labels: &[String]) -> String {
    match labels {
        [] => "Which one?".into(),
        [a] => format!("Do you mean {a}?"),
        [a, b] => format!("Which one, {a} or {b}?"),
        _ => format!("Which one: {}?", labels.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    /// A System Settings Wi-Fi pane: a sidebar, then "Known Networks" with two networks, one connected.
    const WIFI: &str = r#"e1 Window "Wi-Fi" @100,50,900,700
 e2 List "Sidebar" @100,80,230,600
  e3 Row "Wi-Fi" @110,100,210,30
  e4 Row "Bluetooth" @110,130,210,30
  e5 Row "Network" @110,160,210,30
 e6 ScrollArea "" @340,80,650,660
  e7 StaticText "Wi-Fi" @360,90,100,30
  e8 StaticText "Known Networks" @360,300,200,20
  e9 Row "HomeNet" @360,330,610,40
   e10 StaticText "HomeNet" @380,335,100,20
   e11 Image "checkmark" @940,335,20,20
  e12 Row "OfficeWiFi" @360,372,610,40
   e13 StaticText "OfficeWiFi" @380,377,100,20
  e14 StaticText "Other Networks" @360,430,200,20
  e15 Row "CafeGuest" @360,460,610,40
"#;

    fn els() -> Vec<Element> {
        parse_tree(WIFI)
    }

    fn pick(text: &str) -> RowPick {
        let req = parse_choice(text).unwrap_or_else(|| panic!("no choice in {text}"));
        pick_row(&req, &rows_of(&els(), &req.section))
    }

    #[test]
    fn the_demo_phrases_parse() {
        let r = parse_choice("Could you select the other network on known networks?").unwrap();
        assert_eq!(r.which, Which::Other);
        assert_eq!(r.section, ["known", "networks"]);
        let r = parse_choice(
            "Uh could you please select the ne th the other network in known networks?",
        )
        .unwrap();
        assert_eq!(
            r.which,
            Which::Other,
            "a stutter in front of the choice word is dropped"
        );
        assert_eq!(
            parse_choice("select the second one").unwrap().which,
            Which::Nth(2)
        );
        assert_eq!(
            parse_choice("click the last network in known networks")
                .unwrap()
                .which,
            Which::Last
        );
        assert_eq!(
            parse_choice("pick HomeNet in known networks")
                .unwrap()
                .which,
            Which::Named(vec!["homenet".into()])
        );
    }

    #[test]
    fn not_choices() {
        for s in [
            "select it",
            "select the volume slider",
            "open Safari",
            "click the button",
            "select all",
        ] {
            assert_eq!(parse_choice(s), None, "{s}");
        }
    }

    #[test]
    fn the_other_of_two_known_networks_is_the_one_that_is_not_connected() {
        assert_eq!(
            pick("select the other network in known networks"),
            RowPick::Ref {
                r#ref: "e12".into(),
                label: "OfficeWiFi".into()
            }
        );
        assert_eq!(
            pick("select another one in known networks"),
            RowPick::Ref {
                r#ref: "e12".into(),
                label: "OfficeWiFi".into()
            }
        );
    }

    #[test]
    fn rows_stop_at_their_list_and_skip_the_sidebar() {
        let r = rows_of(&els(), &["known".into(), "networks".into()]);
        assert_eq!(
            r.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            ["HomeNet", "OfficeWiFi"]
        );
        assert!(r[0].current && !r[1].current);
        let all = rows_of(&els(), &[]);
        assert!(all.iter().all(|r| r.label != "Bluetooth"), "{all:?}");
    }

    #[test]
    fn ordinals_and_names() {
        assert_eq!(
            pick("select the second network in known networks"),
            RowPick::Ref {
                r#ref: "e12".into(),
                label: "OfficeWiFi".into()
            }
        );
        assert_eq!(
            pick("select the first one in known networks"),
            RowPick::Ref {
                r#ref: "e9".into(),
                label: "HomeNet".into()
            }
        );
        assert_eq!(
            pick("select office wifi in known networks"),
            RowPick::Ref {
                r#ref: "e12".into(),
                label: "OfficeWiFi".into()
            }
        );
        assert_eq!(pick("select zzz in known networks"), RowPick::NoRows);
    }

    #[test]
    fn a_true_ambiguity_is_a_specific_choice() {
        let rows = vec![
            Row {
                r#ref: "e1".into(),
                label: "A".into(),
                current: false,
            },
            Row {
                r#ref: "e2".into(),
                label: "B".into(),
                current: false,
            },
            Row {
                r#ref: "e3".into(),
                label: "C".into(),
                current: true,
            },
        ];
        let req = parse_choice("select the other one").unwrap();
        assert_eq!(
            pick_row(&req, &rows),
            RowPick::Ask(vec!["A".into(), "B".into()])
        );
        assert_eq!(question(&["A".into(), "B".into()]), "Which one, A or B?");
    }

    #[test]
    fn no_section_in_the_tree_is_no_rows() {
        let req = parse_choice("select the other network in preferred networks").unwrap();
        assert_eq!(
            pick_row(&req, &rows_of(&els(), &req.section)),
            RowPick::NoRows
        );
    }
}

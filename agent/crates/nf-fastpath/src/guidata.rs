//! The macOS GUI knowledge file (`spec/os_terms/macos_gui.json`): settings panes, menu bar
//! status items, Control Center tiles and menu titles, with spoken names and mishearings.
//!
//! It is data, shared with the planner data builder (`ml/data/macos_gui`). Matching uses the
//! shared sound-alike matcher of `nf-fuzzy`, with the same contract as the rest of the fast
//! path: an exact name, or one close sound-alike of exactly one entry; a tie is no answer.

use nf_fuzzy::{score, score_phrase, Phrase};
use serde_json::Value;
use std::sync::OnceLock;

const RAW: &str = include_str!("../../../../spec/os_terms/macos_gui.json");

/// Lowest fuzzy score acted on: the same sound, joined letters, or one letter off.
const ACT: u32 = score::EDIT - 3;

/// One named thing: a pane, status item or tile.
pub(crate) struct Named {
    pub id: String,
    pub strong: bool,
    names: Vec<Phrase>,
    heard: Vec<Phrase>,
}

pub(crate) struct GuiData {
    pub panes: Vec<Named>,
    pub extras: Vec<Named>,
    pub tiles: Vec<Named>,
    pub menus: Vec<String>,
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn named(list: &Value) -> Vec<Named> {
    list.as_array()
        .map(|a| {
            a.iter()
                .map(|e| Named {
                    id: e["id"].as_str().unwrap_or_default().to_string(),
                    strong: e["strong"].as_bool().unwrap_or(false),
                    names: strings(e, "names").iter().map(|s| Phrase::new(s)).collect(),
                    heard: strings(e, "heard").iter().map(|s| Phrase::new(s)).collect(),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn data() -> &'static GuiData {
    static D: OnceLock<GuiData> = OnceLock::new();
    D.get_or_init(|| {
        let v: Value =
            serde_json::from_str(RAW).expect("spec/os_terms/macos_gui.json is valid JSON");
        GuiData {
            panes: named(&v["panes"]),
            extras: named(&v["extras"]),
            tiles: named(&v["tiles"]),
            menus: v["menus"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
        }
    })
}

/// How a spoken text fits an entry: the best score over its names and its mishearings.
fn fit(spoken: &Phrase, e: &Named) -> Option<u32> {
    let names = e.names.iter().filter_map(|n| score_phrase(spoken, n));
    // a recorded mishearing counts as an exact name
    let heard = e
        .heard
        .iter()
        .filter(|h| h.words == spoken.words)
        .map(|_| score::EXACT);
    names.chain(heard).max()
}

/// The id of the entry the spoken text names, or `None` when nothing fits well enough or two
/// entries fit equally well. `exact_only` skips sound-alikes; `min_letters` is the shortest
/// spoken text allowed to match fuzzily.
pub(crate) fn lookup<'a>(
    list: &'a [Named],
    spoken: &str,
    exact_only: bool,
    min_letters: usize,
    strong_only: bool,
) -> Option<&'a str> {
    let p = Phrase::new(spoken);
    if p.words.is_empty() {
        return None;
    }
    let mut hits: Vec<(u32, &Named)> = list
        .iter()
        .filter(|e| !strong_only || e.strong)
        .filter_map(|e| fit(&p, e).map(|s| (s, e)))
        .filter(|(s, _)| {
            *s >= score::JOINED
                || (!exact_only && *s >= ACT && p.squash.chars().count() >= min_letters)
        })
        .collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let top = hits.first()?;
    if hits
        .iter()
        .skip(1)
        .any(|(s, e)| top.0 - s < 8 && e.id != top.1.id)
    {
        return None;
    }
    Some(top.1.id.as_str())
}

pub(crate) fn pane(spoken: &str, strong_only: bool) -> Option<&'static str> {
    let d = data();
    // letters needed before a sound-alike is trusted: "blutooth" yes, "mous" no
    lookup(
        &d.panes,
        spoken,
        false,
        if strong_only { 6 } else { 4 },
        strong_only,
    )
}

pub(crate) fn extra(spoken: &str) -> Option<&'static str> {
    lookup(&data().extras, spoken, false, 4, false)
}

pub(crate) fn tile(spoken: &str) -> Option<&'static str> {
    lookup(&data().tiles, spoken, false, 4, false)
}

/// Whether the spoken text names `name` (a known tile or switch name) exactly or by sound.
pub(crate) fn lookup_name_is(name: &str, spoken: &str) -> bool {
    let (a, b) = (Phrase::new(name), Phrase::new(spoken));
    score_phrase(&b, &a).is_some_and(|s| s >= ACT)
}

/// A menu bar title as the user says it ("file", "the edit"), capitalised for the executor.
pub(crate) fn menu_title(spoken: &str) -> Option<String> {
    let s = spoken.trim().to_lowercase();
    data().menus.iter().find(|m| **m == s).map(|m| {
        m.split(' ')
            .map(|w| {
                let mut c = w.chars();
                c.next().map_or(String::new(), |f| {
                    f.to_uppercase().collect::<String>() + c.as_str()
                })
            })
            .collect::<Vec<_>>()
            .join(" ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_parses_and_has_every_part() {
        let d = data();
        assert!(d.panes.len() > 80);
        assert!(d.extras.iter().any(|e| e.id == "control_center"));
        assert!(d.tiles.iter().any(|e| e.id == "airdrop"));
        assert!(d.menus.contains(&"file".to_string()));
    }

    #[test]
    fn names_never_collide_between_panes() {
        let d = data();
        for (i, a) in d.panes.iter().enumerate() {
            for b in &d.panes[i + 1..] {
                for n in a.names.iter().chain(&a.heard) {
                    for m in b.names.iter().chain(&b.heard) {
                        assert!(
                            n.words != m.words,
                            "'{}' names both {} and {}",
                            n.words.join(" "),
                            a.id,
                            b.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn panes_by_name_mishearing_and_sound() {
        assert_eq!(pane("wifi", false), Some("wifi"));
        assert_eq!(pane("vifi", false), Some("wifi"));
        assert_eq!(pane("blutooth", false), Some("bluetooth"));
        assert_eq!(pane("notifikations", false), Some("notifications"));
        assert_eq!(pane("baterry", false), Some("battery"));
        assert_eq!(
            pane("screen recording permission", false),
            Some("privacy_screen_recording")
        );
        assert_eq!(
            pane("privacy screen recording", false),
            Some("privacy_screen_recording")
        );
        assert_eq!(pane("reduce motion", false), Some("accessibility_display"));
        assert_eq!(pane("quantum entanglement", false), None);
        // a non-strong name is not a pane for a bare "open X"
        assert_eq!(pane("dock", true), None);
        assert_eq!(pane("bluetoth", true), Some("bluetooth"));
    }

    #[test]
    fn status_items_and_tiles() {
        assert_eq!(extra("control center"), Some("control_center"));
        assert_eq!(extra("control centre"), Some("control_center"));
        assert_eq!(extra("command center"), Some("control_center"));
        assert_eq!(extra("controll center"), Some("control_center"));
        assert_eq!(extra("battery"), Some("battery"));
        assert_eq!(tile("air drop"), Some("airdrop"));
        assert_eq!(tile("stage manger"), Some("stage_manager"));
        assert_eq!(tile("banana"), None);
    }

    #[test]
    fn menu_titles() {
        assert_eq!(menu_title("file").as_deref(), Some("File"));
        assert_eq!(menu_title(" Edit ").as_deref(), Some("Edit"));
        assert_eq!(menu_title("slide show").as_deref(), Some("Slide Show"));
        assert_eq!(menu_title("banana"), None);
    }
}

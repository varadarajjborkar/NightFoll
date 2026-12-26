//! Pages that list things as cards: a title, who it is by, how many saw it, when. The name on a card
//! is a link of its own, to the person. "The video by Asha" is the title on her card, not her name.

use crate::page::headlines_in_view;
use crate::Element;

/// What stands on cards and can be asked for by who made it.
const KINDS: &[&str] = &[
    "video", "videos", "short", "shorts", "reel", "clip", "song", "track", "album", "playlist",
    "podcast", "episode", "post", "posts", "article", "story", "blog", "tweet", "thread", "photo",
    "picture", "recipe", "book", "course", "product", "result", "one",
];
/// What may stand between the thing and "by".
const BETWEEN: &[&str] = &[
    "which",
    "that",
    "that's",
    "is",
    "was",
    "it's",
    "made",
    "posted",
    "uploaded",
    "written",
    "published",
    "created",
    "sung",
    "just",
    "the",
    "uh",
    "um",
    "here",
    "there",
];
const POLITE: &[&str] = &[
    "please", "for", "me", "now", "there", "here", "uh", "um", "okay", "yeah",
];

/// Who made the thing that is asked for: "the video which is by Asha Rao" gives "Asha Rao", and so
/// does "Asha Rao's video".
pub fn made_by(request: &str) -> Option<String> {
    let raw: Vec<&str> = request
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}')))
        .filter(|w| !w.is_empty())
        .collect();
    let low: Vec<String> = raw
        .iter()
        .map(|w| w.to_lowercase().replace('\u{2019}', "'"))
        .collect();
    let kind = |w: &str| KINDS.contains(&w);
    // "... video (which is) by|from NAME"
    for (i, w) in low.iter().enumerate() {
        if !matches!(w.as_str(), "by" | "from") {
            continue;
        }
        let thing = low[..i]
            .iter()
            .rev()
            .find(|x| !BETWEEN.contains(&x.as_str()));
        if !thing.is_some_and(|x| kind(x)) {
            continue;
        }
        let mut to = raw.len();
        while to > i + 1 && POLITE.contains(&low[to - 1].as_str()) {
            to -= 1;
        }
        let name = &raw[i + 1..to];
        // "the video from yesterday", "by the way": no name of anybody.
        let none = [
            "the",
            "a",
            "my",
            "yesterday",
            "today",
            "before",
            "earlier",
            "last",
            "this",
            "that",
        ];
        if name.is_empty() || name.len() > 5 || none.contains(&low[i + 1].as_str()) {
            return None;
        }
        return Some(name.join(" "));
    }
    // "NAME's video"
    let i = low.iter().position(|w| w.ends_with("'s") && w.len() > 3)?;
    if !low.get(i + 1..)?.iter().take(3).any(|w| kind(w))
        || matches!(
            low[i].as_str(),
            "let's" | "that's" | "it's" | "what's" | "there's" | "here's"
        )
    {
        return None;
    }
    // The name goes back to the verb: "click on Asha Rao's video".
    let from = low[..i]
        .iter()
        .rposition(|w| {
            matches!(
                w.as_str(),
                "on" | "open"
                    | "click"
                    | "play"
                    | "select"
                    | "watch"
                    | "to"
                    | "the"
                    | "press"
                    | "tap"
                    | "see"
                    | "show"
                    | "me"
            )
        })
        .map_or(0, |p| p + 1);
    let mut name: Vec<String> = raw[from..=i].iter().map(|w| (*w).to_string()).collect();
    let last = name.last_mut()?;
    last.truncate(
        last.len()
            - if last.ends_with('s') && last.contains('\u{2019}') {
                4
            } else {
                2
            },
    );
    (name.len() <= 4).then(|| name.join(" "))
}

/// The titles of the cards that carry this name, in reading order. `alike` says how well a label
/// is the name (0 to 100).
pub fn titles_by(els: &[Element], alike: impl Fn(&str) -> u32) -> Vec<Element> {
    let titles = in_reading_order(headlines_in_view(els));
    let mut out: Vec<Element> = Vec::new();
    let name = |e: &Element| {
        matches!(e.role.as_str(), "Link" | "StaticText" | "Button" | "Group")
            .then(|| alike(e.label.split(" | ").next().unwrap_or("").trim()))
            .unwrap_or(0)
    };
    // Names are misheard: the nearest one on the page counts, when it is near at all.
    let best = els.iter().map(name).max().unwrap_or(0);
    if best < 70 {
        return out;
    }
    let names = els.iter().filter(|e| name(e) == best);
    for n in names.filter_map(|e| e.frame) {
        // The nearest title in the same column; a name stands under its title or right over it.
        let near = titles
            .iter()
            .filter_map(|t| {
                let f = t.frame?;
                let beside = n.0 < f.0 + f.2 && f.0 < n.0 + n.2.max(40) + 60;
                let gap = if n.1 >= f.1 {
                    (n.1 - (f.1 + f.3)).max(0)
                } else {
                    // Over it counts a little farther.
                    f.1 - (n.1 + n.3) + 20
                };
                (beside && (0..=70).contains(&gap)).then_some((gap, t))
            })
            .min_by_key(|(gap, _)| *gap);
        if let Some((_, t)) = near {
            if !out.iter().any(|o| o.r#ref == t.r#ref) && alike(t.label.trim()) < best {
                out.push(t.clone());
            }
        }
    }
    in_reading_order(out)
}

/// Titles counted across a page that is scrolled: those of `now` that come after the last one
/// already counted are added to `seen`. With none of the old ones in view all of them are new.
pub fn count_on(seen: &mut Vec<String>, now: &[Element]) {
    let from = now
        .iter()
        .rposition(|e| seen.contains(&e.label))
        .map_or(0, |i| i + 1);
    let new: Vec<String> = now[from..].iter().map(|e| e.label.clone()).collect();
    seen.extend(new);
}

/// Row by row, each from the left; cards of one row may start some points apart.
pub fn in_reading_order(mut v: Vec<Element>) -> Vec<Element> {
    v.sort_by_key(|e| e.frame.map_or((0, 0), |f| (f.1, f.0)));
    let mut out: Vec<Element> = Vec::with_capacity(v.len());
    let mut row: Vec<Element> = Vec::new();
    for e in v {
        let y = |e: &Element| e.frame.map_or(0, |f| f.1);
        if row.first().is_some_and(|r| y(&e) - y(r) > 24) {
            row.sort_by_key(|e| e.frame.map_or(0, |f| f.0));
            out.append(&mut row);
        }
        row.push(e);
    }
    row.sort_by_key(|e| e.frame.map_or(0, |f| f.0));
    out.append(&mut row);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::headline_links;
    use crate::parse_tree;

    fn page() -> Vec<Element> {
        parse_tree(
            "e1 WebArea \"Clips\" @0,100,1440,700\n\
             \x20 e2 Link \"Asha Rao\" @20,300,180,40\n\
             \x20 e10 Heading \"How kilns work 8 minutes\" @312,262,327,44\n\
             \x20 e11 Link \"How kilns work 8 minutes\" @312,262,327,44\n\
             \x20 e12 Link \"Otto Lind\" @312,309,60,17\n\
             \x20 e20 Heading \"A walrus sings\" @699,264,278,22\n\
             \x20 e21 Link \"A walrus sings\" @699,264,278,22\n\
             \x20 e22 Link \"Asha Rao\" @699,287,83,17\n\
             \x20 e30 Heading \"Glaze tests\" @1085,262,320,22\n\
             \x20 e31 Link \"Glaze tests\" @1085,262,320,22\n\
             \x20 e32 Link \"Mira Holm\" @1085,287,103,17\n\
             \x20 e40 Heading \"Firing day\" @312,584,327,22\n\
             \x20 e41 Link \"Firing day\" @312,584,327,22\n\
             \x20 e42 Link \"Mira Holm\" @312,609,103,17\n",
        )
    }

    fn by(name: &str) -> Vec<String> {
        titles_by(
            &page(),
            |l| if l.eq_ignore_ascii_case(name) { 100 } else { 0 },
        )
        .into_iter()
        .map(|e| e.r#ref)
        .collect()
    }

    #[test]
    fn a_name_leads_to_the_title_on_its_card() {
        assert_eq!(
            by("asha rao"),
            ["e21"],
            "not her name, nor the one in the sidebar"
        );
        assert_eq!(by("Otto Lind"), ["e11"]);
        assert_eq!(by("Mira Holm"), ["e31", "e41"]);
        assert!(by("Nobody").is_empty());
        // "Asher Row" was heard: hers is the nearest name.
        let near = |l: &str| match l {
            "Asha Rao" => 78,
            "Otto Lind" => 71,
            _ => 0,
        };
        let t: Vec<String> = titles_by(&page(), near)
            .into_iter()
            .map(|e| e.r#ref)
            .collect();
        assert_eq!(t, ["e21"]);
    }

    #[test]
    fn one_card_in_view_is_enough_for_a_name() {
        let one: Vec<Element> = page()
            .into_iter()
            .filter(|e| ["e1", "e20", "e21", "e22"].contains(&e.r#ref.as_str()))
            .collect();
        let t = titles_by(&one, |l| if l == "Asha Rao" { 100 } else { 0 });
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].r#ref, "e21");
    }

    #[test]
    fn cards_are_read_row_by_row() {
        let t: Vec<String> = in_reading_order(headline_links(&page()))
            .into_iter()
            .map(|e| e.r#ref)
            .collect();
        assert_eq!(
            t,
            ["e11", "e21", "e31", "e41"],
            "two points lower is the same row"
        );
    }

    #[test]
    fn titles_are_counted_on_when_the_page_moves() {
        let all = in_reading_order(headline_links(&page()));
        let mut seen: Vec<String> = all[..2].iter().map(|e| e.label.clone()).collect();
        count_on(&mut seen, &all[1..]);
        assert_eq!(
            seen,
            [
                "How kilns work 8 minutes",
                "A walrus sings",
                "Glaze tests",
                "Firing day"
            ]
        );
        count_on(&mut seen, &all);
        assert_eq!(seen.len(), 4, "nothing is counted twice");
    }

    #[test]
    fn who_it_is_by_is_read() {
        for (t, who) in [
            ("click on the video which is by Asha Rao.", "Asha Rao"),
            (
                "Could you please click on the video by Asha Rao?",
                "Asha Rao",
            ),
            ("open the post from Otto please", "Otto"),
            ("play the song sung by Mira Holm now", "Mira Holm"),
            ("click on Asha Rao's video", "Asha Rao"),
            ("open Asha\u{2019}s latest video", "Asha"),
        ] {
            assert_eq!(made_by(t).as_deref(), Some(who), "{t}");
        }
        for t in [
            "click on Asha Rao",
            "open the video from yesterday",
            "click the third video",
            "let's watch a video",
            "that's the video",
            "by the way open Mail",
            "move the video by ten seconds and then some more of it please",
            "delete the file from the folder",
        ] {
            assert_eq!(made_by(t), None, "{t}");
        }
    }
}

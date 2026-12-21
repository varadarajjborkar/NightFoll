//! Which clause of a spoken request names the thing to point at.
//!
//! The grounder and the row matcher used to read the whole sentence as a label, so "Click on
//! chat rather. I mean if you can see chat at above, please click on that." became one long
//! label with the hedges inside it. [`scope`] cuts the request to the clause that holds the
//! pointing verb, drops hedges ("rather", "I mean", "if you can see"), borrows the thing from the
//! "if you can see X" clause when the verb only says "that", and turns "at the top" into a
//! [`Place`]. A clause that is negated ("don't click it") names nothing to point at.
//!
//! Pure; knows no app and no site.

/// Where on the screen the speaker said the thing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// "at the top", "above".
    Top,
    /// "at the bottom", "below".
    Bottom,
    /// "on the left".
    Left,
    /// "on the right".
    Right,
}

/// The clause that names the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scoped {
    /// The clause, hedges and place words removed ("click on chat").
    pub text: String,
    /// A place the speaker gave.
    pub place: Option<Place>,
}

const POINTING: &[&str] = &[
    "click", "press", "tap", "hit", "select", "choose", "pick", "open", "double", "hover", "drag",
    "go", "switch", "change", "scroll", "swipe", "move",
];
const HEDGES: &[&str] = &[
    "rather", "instead", "actually", "sorry", "please", "kindly", "just", "uh", "um", "uhh", "umm",
];
const PRONOUN_OBJECT: &[&str] = &[
    "that", "it", "this", "there", "one", "them", "those", "these",
];
const LEAD_WORDS: &[&str] = &[
    "okay", "ok", "so", "well", "and", "then", "now", "yeah", "also", "but", "hey", "alright",
    "can", "could", "would", "you", "i", "want", "wanna", "need", "to", "let's", "lets",
];

fn norm(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '#'))
        .to_lowercase()
}

fn words_of(clause: &str) -> Vec<String> {
    clause
        .split_whitespace()
        .map(norm)
        .filter(|w| !w.is_empty())
        .collect()
}

fn clauses(request: &str) -> Vec<Vec<String>> {
    request
        .replace(['\u{2019}', '\u{2018}'], "'")
        .split(['.', '?', '!', ';', ',', '\n'])
        .map(words_of)
        .filter(|w| !w.is_empty())
        .collect()
}

fn pointing_at(ws: &[String]) -> Option<usize> {
    ws.iter()
        .take(8)
        .position(|w| POINTING.contains(&w.as_str()))
}

fn negated(ws: &[String]) -> bool {
    let mut i = 0;
    while i < ws.len() && (LEAD_WORDS.contains(&ws[i].as_str()) || HEDGES.contains(&ws[i].as_str()))
    {
        i += 1;
    }
    matches!(
        ws.get(i).map(String::as_str),
        Some("don't" | "dont" | "never" | "stop")
    ) || (ws.get(i).map(String::as_str) == Some("do")
        && ws.get(i + 1).map(String::as_str) == Some("not"))
}

/// The thing a "if you can see X" clause names, without its place words.
fn seen_thing(ws: &[String]) -> Option<Vec<String>> {
    if let Some(t) = ws.iter().position(|w| w == "there" || w == "there's") {
        let skip = if ws[t] == "there's" { 1 } else { 2 };
        if matches!(ws.get(t + 1).map(String::as_str), Some("is" | "are")) || skip == 1 {
            let rest = ws.get(t + skip..)?.to_vec();
            return (!rest.is_empty()).then_some(rest);
        }
    }
    let at = ws
        .iter()
        .position(|w| matches!(w.as_str(), "see" | "find" | "spot"))?;
    let seen = ws.get(..at)?;
    let conditional = seen.iter().any(|w| {
        matches!(
            w.as_str(),
            "if" | "can" | "could" | "you" | "when" | "whether"
        )
    }) || at == 0;
    conditional
        .then(|| ws[at + 1..].to_vec())
        .filter(|r| !r.is_empty())
}

fn split_place(ws: Vec<String>) -> (Vec<String>, Option<Place>) {
    let mut out = Vec::new();
    let mut place = None;
    let mut i = 0;
    while i < ws.len() {
        let w = ws[i].as_str();
        let nx = ws.get(i + 1).map(String::as_str);
        let nx2 = ws.get(i + 2).map(String::as_str);
        let (p, len) = match (w, nx, nx2) {
            ("at" | "on" | "in", Some("the"), Some("top"))
            | ("at" | "on" | "in", Some("top"), _) => {
                (Some(Place::Top), if nx == Some("the") { 3 } else { 2 })
            }
            ("at" | "on" | "in", Some("the"), Some("bottom"))
            | ("at" | "on" | "in", Some("bottom"), _) => {
                (Some(Place::Bottom), if nx == Some("the") { 3 } else { 2 })
            }
            ("at" | "on" | "in", Some("the"), Some("left")) | ("at" | "on", Some("left"), _) => {
                (Some(Place::Left), if nx == Some("the") { 3 } else { 2 })
            }
            ("at" | "on" | "in", Some("the"), Some("right")) | ("at" | "on", Some("right"), _) => {
                (Some(Place::Right), if nx == Some("the") { 3 } else { 2 })
            }
            ("at" | "on", Some("above"), _) => (Some(Place::Top), 2),
            ("at" | "on", Some("below"), _) => (Some(Place::Bottom), 2),
            ("above", _, _) => (Some(Place::Top), 1),
            ("below", _, _) => (Some(Place::Bottom), 1),
            _ => (None, 0),
        };
        if let Some(p) = p {
            place = place.or(Some(p));
            i += len;
            // "at the top left", "at the top right corner"
            while matches!(
                ws.get(i).map(String::as_str),
                Some("left" | "right" | "corner")
            ) {
                i += 1;
            }
            // "at the top of the screen"
            if matches!(ws.get(i).map(String::as_str), Some("of"))
                && matches!(ws.get(i + 1).map(String::as_str), Some("the" | "this"))
            {
                i += 2;
                if matches!(
                    ws.get(i).map(String::as_str),
                    Some("screen" | "page" | "window" | "list")
                ) {
                    i += 1;
                }
            }
            continue;
        }
        out.push(ws[i].clone());
        i += 1;
    }
    (out, place)
}

/// What [`scope`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// The clause that names the target.
    Clause(Scoped),
    /// The clause with the pointing verb is negated: there is nothing to point at.
    Negated,
    /// No pointing verb: read the request as it is.
    Whole,
}

/// Words that open a reason clause: what follows says why, not what to point at.
const REASONS: &[&str] = &["because", "since", "cause", "coz", "cuz", "cos"];
/// Subjects after "as" or "so" that make it a reason clause ("as I don't want those").
const SUBJECTS: &[&str] = &[
    "i", "we", "you", "they", "he", "she", "it", "i'm", "i'd", "it's",
];

fn is_reason_start(words: &[&str], i: usize) -> bool {
    let w = words[i]
        .trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
        .to_lowercase();
    let next = words
        .get(i + 1)
        .map(|n| {
            n.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
                .to_lowercase()
        })
        .unwrap_or_default();
    REASONS.contains(&w.as_str())
        || (w == "as" && SUBJECTS.contains(&next.as_str()))
        || (w == "so" && (next == "that" || SUBJECTS.contains(&next.as_str())))
}

/// Split at sentence ends: a `.`, `?` or `!` that is followed by a space or ends the text, so
/// "example.com" and "v1.2" stay whole. Pieces keep their end mark.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let b: Vec<(usize, char)> = text.char_indices().collect();
    for (k, &(i, c)) in b.iter().enumerate() {
        // A letter spelled out ("s. h. o. r. t. s.") is not a sentence.
        let spelled = c == '.'
            && k >= 1
            && b[k - 1].1.is_alphabetic()
            && (k < 2 || !b[k - 2].1.is_alphanumeric());
        if matches!(c, '.' | '?' | '!')
            && !spelled
            && b.get(k + 1).is_none_or(|&(_, n)| n.is_whitespace())
        {
            out.push(&text[start..i + c.len_utf8()]);
            start = i + c.len_utf8();
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out.into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// `text` with every reason clause cut off ("hit clear in the recent posts because I don't want
/// those" is "hit clear in the recent posts"). A sentence that starts with the reason word is
/// kept, so nothing is cut to nothing.
pub fn cut_reasons(text: &str) -> String {
    let parts: Vec<String> = sentences(text)
        .into_iter()
        .map(|s| {
            let ws: Vec<&str> = s.split_whitespace().collect();
            match (1..ws.len()).find(|&i| is_reason_start(&ws, i)) {
                Some(i) => ws[..i]
                    .join(" ")
                    .trim_end_matches([',', ';', ':'])
                    .to_string(),
                None => s.to_string(),
            }
        })
        .collect();
    parts.join(" ")
}

/// A label the planner or the request gave, cut to the thing named: it ends at the first
/// sentence end and before a reason clause. "show more? I want it expanded. Yeah" is "show more".
pub fn trim_label(label: &str) -> String {
    let first = sentences(label).into_iter().next().unwrap_or("");
    let cut = cut_reasons(first);
    cut.trim_end_matches(['.', '?', '!', ',', ';', ':'])
        .trim()
        .to_string()
}

/// The sentence of `request` that holds its first pointing verb, reasons cut: the request as the
/// label source when [`scope`] has found a single pointing clause. A later sentence is another
/// request and is not part of the label.
pub fn lead_request(request: &str) -> String {
    let cleaned = cut_reasons(request);
    let all = sentences(&cleaned);
    let pick = all
        .iter()
        .find(|s| pointing_at(&words_of(s)).is_some())
        .or(all.first());
    pick.map_or_else(|| cleaned.clone(), |s| (*s).to_string())
}

/// The clause of `request` that holds the pointing verb.
pub fn scope(request: &str) -> Scope {
    let request = cut_reasons(request);
    let request = request.as_str();
    let cl = clauses(request);
    let pointing: Vec<usize> = (0..cl.len())
        .filter(|&i| pointing_at(&cl[i]).is_some())
        .collect();
    if pointing.is_empty() {
        return Scope::Whole;
    }
    let corrected = cl.iter().any(|c| {
        c.iter().any(|w| matches!(w.as_str(), "rather" | "instead"))
            || c.windows(2)
                .any(|p| p[0] == "i" && matches!(p[1].as_str(), "mean" | "meant"))
    });
    let conditional = cl.iter().any(|c| seen_thing(c).is_some());
    // The later pointing clause corrects or completes the earlier one; with neither, the first.
    let chosen = if corrected || conditional {
        pointing[pointing.len() - 1]
    } else {
        pointing[0]
    };
    let ws = &cl[chosen];
    if negated(ws) {
        return Scope::Negated;
    }
    // One pointing clause and no hedge: the request is read as it is.
    if pointing.len() == 1 && !corrected && !conditional {
        return Scope::Whole;
    }
    let Some(at) = pointing_at(ws) else {
        return Scope::Whole;
    };
    let mut body: Vec<String> = ws[at..]
        .iter()
        .filter(|w| !HEDGES.contains(&w.as_str()))
        .cloned()
        .collect();
    // "click on that": the thing is in the "if you can see X" clause, or in the clause this one
    // corrects.
    let object: Vec<&String> = body
        .iter()
        .skip(1)
        .filter(|w| !matches!(w.as_str(), "on" | "to" | "over" | "at" | "the" | "a" | "an"))
        .collect();
    if object.iter().all(|w| PRONOUN_OBJECT.contains(&w.as_str())) {
        let borrowed = cl
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != chosen)
            .find_map(|(_, c)| seen_thing(c))
            .or_else(|| {
                // "click on chat rather. I mean click on that": the earlier clause names it.
                cl.iter()
                    .enumerate()
                    .filter(|(i, _)| *i != chosen)
                    .filter_map(|(_, c)| {
                        let k = pointing_at(c)?;
                        let o: Vec<String> = c[k + 1..]
                            .iter()
                            .filter(|w| {
                                !HEDGES.contains(&w.as_str())
                                    && !matches!(w.as_str(), "on" | "to" | "over" | "at")
                            })
                            .cloned()
                            .collect();
                        (!o.is_empty() && !o.iter().all(|w| PRONOUN_OBJECT.contains(&w.as_str())))
                            .then_some(o)
                    })
                    .next()
            });
        if let Some(b) = borrowed {
            body = vec![body[0].clone()];
            body.extend(b);
        }
    }
    let (body, place) = split_place(body);
    // Case and spelling are kept for the grounder.
    let mut raw: std::collections::HashMap<String, &str> = std::collections::HashMap::new();
    for w in request.split_whitespace() {
        let n = norm(w);
        if !n.is_empty() {
            raw.entry(n).or_insert_with(|| {
                w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '#'))
            });
        }
    }
    let text = body
        .iter()
        .map(|w| raw.get(w).copied().unwrap_or(w.as_str()))
        .collect::<Vec<_>>()
        .join(" ");
    Scope::Clause(Scoped { text, place })
}

/// The named option of "change it to chat from work version", "switch to the account called
/// Personal": the name that tells one option from its siblings, without the kind words around it.
pub fn named_option(request: &str) -> Option<String> {
    const KINDS: &[&str] = &[
        "chat",
        "conversation",
        "tab",
        "account",
        "workspace",
        "profile",
        "option",
        "mode",
        "project",
        "folder",
        "version",
        "view",
        "space",
        "team",
        "model",
        "channel",
        "button",
    ];
    const TAIL: &[&str] = &[
        "version",
        "option",
        "mode",
        "workspace",
        "account",
        "tab",
        "one",
        "please",
        "now",
        "again",
        "button",
        "view",
    ];
    let raw: Vec<&str> = request.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|w| norm(w)).collect();
    for i in 1..low.len() {
        if !matches!(
            low[i].as_str(),
            "from" | "named" | "called" | "labelled" | "labeled" | "titled"
        ) {
            continue;
        }
        if !KINDS.contains(&low[i - 1].as_str()) {
            continue;
        }
        let name: Vec<&str> = (i + 1..low.len())
            .take_while(|&j| !raw[j - 1].ends_with(['.', '?', '!', ',']) || j == i + 1)
            .filter(|&j| !matches!(low[j].as_str(), "uh" | "um" | "the" | "a" | "an" | "my"))
            .take_while(|&j| !TAIL.contains(&low[j].as_str()))
            .take(3)
            .map(|j| raw[j].trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'')))
            .filter(|w| !w.is_empty())
            .collect();
        if !name.is_empty() {
            return Some(name.join(" "));
        }
    }
    None
}

/// `request` without place words ("at the top", "on the left"), lower case, and the place.
pub fn strip_place(request: &str) -> (String, Option<Place>) {
    let (w, p) = split_place(words_of(request));
    (w.join(" "), p)
}

/// The place the request gives, if any.
pub fn place_of(request: &str) -> Option<Place> {
    match scope(request) {
        Scope::Clause(s) => s.place,
        Scope::Whole => split_place(words_of(request)).1,
        Scope::Negated => None,
    }
}

impl Place {
    /// Words for the grounder ("at the top").
    pub fn phrase(self) -> &'static str {
        match self {
            Place::Top => "at the top",
            Place::Bottom => "at the bottom",
            Place::Left => "on the left",
            Place::Right => "on the right",
        }
    }
}

/// Of several candidate refs, the one furthest toward `place`, when that is clear (the others
/// are not at the same spot). `None` when frames are missing or two sit at the same extreme.
pub fn by_place(els: &[crate::tree::Element], refs: &[String], place: Place) -> Option<String> {
    let c: Vec<&crate::tree::Element> = els.iter().filter(|e| refs.contains(&e.r#ref)).collect();
    if c.len() != refs.len() {
        return None;
    }
    by_place_among(&c, place)
}

/// [`by_place`] over elements already chosen.
pub fn by_place_among(els: &[&crate::tree::Element], place: Place) -> Option<String> {
    type Framed<'a> = (&'a crate::tree::Element, (i64, i64, i64, i64));
    let mut c: Vec<Framed<'_>> = els
        .iter()
        .filter_map(|e| e.frame.map(|f| (*e, f)))
        .collect();
    if c.len() < 2 || c.len() != els.len() {
        return None;
    }
    let key = |f: &(i64, i64, i64, i64)| match place {
        Place::Top => f.1,
        Place::Bottom => -(f.1 + f.3),
        Place::Left => f.0,
        Place::Right => -(f.0 + f.2),
    };
    c.sort_by_key(|(_, f)| key(f));
    (key(&c[0].1) < key(&c[1].1)).then(|| c[0].0.r#ref.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(r: &str) -> String {
        match scope(r) {
            Scope::Clause(s) => s.text,
            _ => "<none>".into(),
        }
    }

    fn clause(r: &str) -> Scoped {
        match scope(r) {
            Scope::Clause(s) => s,
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn the_demo_sentence_names_chat_at_the_top() {
        let s = clause(
            "Click on chat rather. I mean if you can see chat at above, please click on that.",
        );
        assert_eq!(s.text, "Click chat");
        assert_eq!(s.place, Some(Place::Top));
    }

    #[test]
    fn a_plain_request_is_its_own_clause() {
        // one pointing clause and no hedge: read as it is
        assert_eq!(
            scope("Could you please click on subscribe button?"),
            Scope::Whole
        );
        assert_eq!(scope("tap the search icon"), Scope::Whole);
    }

    #[test]
    fn paraphrases_in_other_apps() {
        let s = clause(
            "press Compose instead, I mean if there is a compose button at the top left, tap that",
        );
        assert!(
            s.text.to_lowercase().ends_with("compose button"),
            "{}",
            s.text
        );
        assert!(s.place.is_some());
        assert_eq!(
            place_of("select the Downloads folder on the left"),
            Some(Place::Left)
        );
        let s = clause("if you see the play button at the bottom, click on it");
        assert!(s.text.contains("play button"), "{}", s.text);
        assert_eq!(s.place, Some(Place::Bottom));
    }

    #[test]
    fn two_matches_are_told_apart_by_place() {
        let els = crate::tree::parse_tree(
            "e1 Button \"Chat\" @10,500,60,30\n e2 Button \"Chat\" @10,20,60,30",
        );
        let refs = vec!["e1".to_string(), "e2".to_string()];
        assert_eq!(by_place(&els, &refs, Place::Top).as_deref(), Some("e2"));
        assert_eq!(by_place(&els, &refs, Place::Bottom).as_deref(), Some("e1"));
        assert_eq!(by_place(&els, &refs, Place::Left), None);
        assert_eq!(
            place_of("click on the inbox at the top of the screen"),
            Some(Place::Top)
        );
    }

    #[test]
    fn a_named_option_keeps_the_distinguishing_word() {
        for (said, want) in [
            ("Well uh now can uh now c uh change it to chat uh to fr uh change it to chat from work version.", "work"),
            ("switch to the account called Personal", "Personal"),
            ("please select the workspace named Design Team", "Design Team"),
            ("change the model from fast mode", "fast"),
        ] {
            assert_eq!(named_option(said).as_deref(), Some(want), "{said}");
        }
        assert_eq!(named_option("click the chat button"), None);
        assert_eq!(
            named_option("open the chat from yesterday"),
            Some("yesterday".into())
        );
    }

    #[test]
    fn a_negated_clause_names_nothing() {
        assert_eq!(text("don't click on send"), "<none>");
        assert_eq!(text("please do not press the delete button"), "<none>");
    }

    #[test]
    fn no_pointing_verb_means_no_scope() {
        assert_eq!(scope("what is the weather"), Scope::Whole);
        assert_eq!(scope("don't click on send"), Scope::Negated);
    }

    #[test]
    fn a_label_ends_at_the_sentence_and_before_the_reason() {
        assert_eq!(
            trim_label("show more? I want to ex I want it expanded. Yeah"),
            "show more"
        );
        assert_eq!(
            trim_label("clear in the recent posts because I don't want those"),
            "clear in the recent posts"
        );
        assert_eq!(
            trim_label("open example.com since it is fast"),
            "open example.com"
        );
        assert_eq!(trim_label("Save as"), "Save as");
        assert_eq!(trim_label("release v1.2 notes"), "release v1.2 notes");
    }

    #[test]
    fn only_the_request_sentence_names_the_target() {
        let lead = |r: &str| lead_request(r);
        assert_eq!(
            lead("Could you please open the inbox. I want to see the new mail. Thanks"),
            "Could you please open the inbox."
        );
        assert_eq!(
            lead("hit archive because I don't want those"),
            "hit archive"
        );
        assert_eq!(
            lead("Well that was slow. Tap the search icon, thanks"),
            "Tap the search icon, thanks"
        );
        // and the targets read from them carry no reason or second request
        assert_eq!(
            crate::route::parse_target(
                "hit clear in the recent posts because I don't want those",
                false
            )
            .map(|t| t.name.join(" ")),
            Some("clear recent posts".to_string())
        );
    }
}

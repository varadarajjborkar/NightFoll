//! Window layouts the fast path answers without the planner (macOS): split the screen between two to
//! four apps, ratios ("seventy thirty", "two thirds one third"), a window on one side, bigger and
//! smaller, a grid or one big window with the others beside it. Every rule ends in `window_arrange`,
//! which moves windows through Accessibility and brings nothing to the front.
//!
//! Anything vaguer than these phrasings goes to the planner or is skipped, never guessed: a ratio list
//! that does not fit the windows named, an app that does not resolve, a single bare percent.

use crate::resolve::Resolution;
use crate::rules::{
    app_slot_group, app_slot_text, call, rule, valid_app_name, Built, Env, Refs, Rule, View,
};
use nf_core_types::Platform;
use regex::Captures;
use serde_json::{json, Value};

/// Up to four ratio numbers ("70 30", "70 percent 30 percent", "50 25 25"), a fraction ("2 thirds"),
/// or "half and half" / "equal". One number needs "percent".
const RATIO: &str = r"(?P<r>[0-9]{1,3}(?: percent)?(?:(?: (?:to|and|by|against|versus|vs))? [0-9]{1,3}(?: percent)?){1,3}|[0-9]{1,3} percent|[0-9] (?:thirds|quarters|fifths)(?: (?:and )?[0-9] (?:thirds?|quarters?|fifths?|3|4|5))?|half and half|equal|equally|even|evenly)";
/// "in a ratio of 70 30", "at 70 30", "seventy thirty".
fn ratio_tail() -> String {
    format!(r"(?: (?:(?:at|in|with|by|as|to|using|on|into) )?(?:a )?(?:ratio of )?{RATIO})?")
}
const KIND_WORDS: &str = r"side by side|next to each other|next to one another|in columns|in a row|in rows|in a column|stacked up|stacked|on top of each other|(?:one|1) above the other|(?:one|1) on top of the other|top and bottom|in a grid|in grid|as a grid|in quarters|in four corners|in the corners|in a 2 by 2|2 by 2|in thirds|in halves";
const LIST: &str = r"[a-z0-9][a-z0-9 .+#_]{2,80}?";
const ONE: &str = r"[a-z0-9][a-z0-9 .+#_]{0,38}?";

fn kind_of(k: &str) -> Option<&'static str> {
    let k = k.to_lowercase();
    if k.contains("grid") || k.contains("quarter") || k.contains("corner") || k.contains("2 by 2") {
        Some("grid")
    } else if k.contains("in a column")
        || k.contains("stack")
        || k.contains("top of")
        || k.contains("above")
        || k.contains("top and bottom")
        || k.contains("in rows")
    {
        Some("rows")
    } else if k.contains("side by side")
        || k.contains("next to")
        || k.contains("in a row")
        || k.contains("columns")
        || k.contains("thirds")
        || k.contains("halves")
    {
        Some("columns")
    } else {
        None
    }
}

/// Numbers of a ratio phrase (already digits). `Some(vec![])` means equal.
fn parse_ratio(s: &str) -> Option<Vec<f64>> {
    let l = s.to_lowercase();
    if ["half and half", "equal", "equally", "even", "evenly"]
        .iter()
        .any(|w| l.split_whitespace().collect::<Vec<_>>().join(" ") == *w)
    {
        return Some(vec![]);
    }
    let nums: Vec<f64> = l
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    let den = if l.contains("thirds") {
        Some(3.0)
    } else if l.contains("quarters") {
        Some(4.0)
    } else if l.contains("fifths") {
        Some(5.0)
    } else {
        None
    };
    if let Some(d) = den {
        let n = *nums.first()?;
        return (n >= 1.0 && n < d).then(|| vec![n, d - n]);
    }
    if nums.is_empty() || nums.iter().any(|n| *n <= 0.0 || *n > 1000.0) {
        return None;
    }
    if nums.len() == 1 && nums[0] >= 100.0 {
        return None;
    }
    Some(nums)
}

fn windows_json(names: &[String]) -> Value {
    Value::Array(names.iter().map(|n| json!({"app": n})).collect())
}

/// Splits "comet and whatsapp" or "comet whatsapp notes" into resolved apps (2 to 4 of them).
fn app_list(text: &str, e: &Env<'_>) -> Option<(Vec<String>, Vec<Resolution>)> {
    let mut names: Vec<String> = Vec::new();
    let mut res = Vec::new();
    let mut push = |n: String, r: Vec<Resolution>, names: &mut Vec<String>| {
        if names.contains(&n) {
            return false;
        }
        names.push(n);
        res.extend(r);
        true
    };
    for piece in text.split(" and ") {
        let piece = piece.trim();
        if piece.is_empty() {
            return None;
        }
        let words: Vec<&str> = piece.split_whitespace().collect();
        let single = words.len() == 1 || e.res.is_app_exactly(piece);
        if single {
            let (n, r) = app_slot_text(piece, e, Refs::FrontAndLast).ok()?;
            if !push(n, r, &mut names) {
                return None;
            }
            continue;
        }
        // several names run together: longest known app first
        let mut i = 0;
        let mut found: Vec<(String, Vec<Resolution>)> = Vec::new();
        while i < words.len() {
            let mut hit = None;
            for len in (1..=3.min(words.len() - i)).rev() {
                let cand = words[i..i + len].join(" ");
                if valid_app_name(&cand) && e.res.is_app_exactly(&cand) {
                    if let Ok((n, r)) = app_slot_text(&cand, e, Refs::None) {
                        hit = Some((len, n, r));
                        break;
                    }
                }
            }
            let (len, n, r) = hit?;
            found.push((n, r));
            i += len;
        }
        if found.is_empty() {
            return None;
        }
        for (n, r) in found {
            if !push(n, r, &mut names) {
                return None;
            }
        }
    }
    (2..=4).contains(&names.len()).then_some((names, res))
}

/// Ratios checked against the layout so the executor never gets a list that cannot fit.
fn ratios_fit(kind: &str, n: usize, r: &[f64]) -> bool {
    if r.is_empty() {
        return true;
    }
    match kind {
        "columns" | "rows" => r.len() == n || (n == 2 && r.len() == 1),
        _ => r.len() == 2 || (r.len() == 1 && n >= 2),
    }
}

fn mac(e: &Env<'_>) -> bool {
    e.platform == Platform::MacOs
}

fn arrange(args: Value, res: Vec<Resolution>) -> Built {
    Built::Rich(vec![call("window_arrange", args)], res, None)
}

fn ratio_of(c: &Captures<'_>) -> Result<Option<Vec<f64>>, ()> {
    match c.name("r") {
        None => Ok(None),
        Some(m) => parse_ratio(m.as_str()).map(Some).ok_or(()),
    }
}

fn side_name(s: &str) -> Option<&'static str> {
    match s.trim().to_lowercase().as_str() {
        "left" => Some("left"),
        "right" => Some("right"),
        "top" => Some("top"),
        "bottom" => Some("bottom"),
        _ => None,
    }
}

fn amount(a: Option<&str>) -> i64 {
    match a.map(str::to_lowercase).as_deref() {
        Some("a bit" | "a little bit" | "a little" | "slightly" | "somewhat") => 5,
        Some("a lot" | "much" | "way" | "far" | "quite a bit" | "even") => 20,
        _ => 10,
    }
}

pub(crate) fn layout(r: &mut Vec<Rule>) {
    // ---- split the screen between named apps
    let tile = format!(
        r"(?P<v>split|share|divide|tile|arrange|organi[sz]e|lay out|line up|put|place|show|set up|set|snap|display|have|stack|pull up|bring up)(?: up)?(?: (?:the|my|all|both))*(?: (?P<w>windows?|screen|display|desktop|space|monitor)(?: space)?(?: (?:between|among|of|with|for|into|to))?)? (?P<list>{LIST})(?: (?P<k>{KIND_WORDS}))?{}(?: (?P<k2>{KIND_WORDS}))?",
        ratio_tail()
    );
    r.push(rule("layout.tile", 0, View::Numeric, &tile, |c, e| {
        if !mac(e) {
            return Built::Skip;
        }
        let strong = matches!(
            c["v"].to_lowercase().as_str(),
            "split" | "share" | "divide" | "tile" | "stack"
        );
        let kw = c.name("k").or_else(|| c.name("k2")).map(|m| m.as_str());
        if !(strong || kw.is_some() || c.name("w").is_some()) {
            return Built::Skip;
        }
        let Some((names, res)) = app_list(&c["list"], e) else {
            return Built::Skip;
        };
        let Ok(ratios) = ratio_of(c) else {
            return Built::Skip;
        };
        let kind = kw
            .and_then(kind_of)
            .or((c["v"].eq_ignore_ascii_case("stack")).then_some("rows"))
            .unwrap_or(if names.len() == 4 { "grid" } else { "columns" });
        let ratios = ratios.unwrap_or_default();
        if !ratios_fit(kind, names.len(), &ratios) {
            return Built::Skip;
        }
        let mut args = json!({"windows": windows_json(&names)});
        if kind != "columns" {
            args["direction"] = json!(kind);
        }
        if !ratios.is_empty() {
            args["ratios"] = json!(ratios);
        }
        arrange(args, res)
    }));

    // ---- "Comet on the left and WhatsApp on the right", "Comet on the left and Notes Terminal on the right"
    let sides = format!(
        r"(?:(?:put|place|have|show|set|snap|keep|move|make)(?: (?:the|my))* )?(?P<a>{ONE}) (?:on|at|to|in) the (?P<s1>left|right|top|bottom)(?: side| half| part)?(?:,? and| then)? (?P<list>{LIST}) (?:on|at|to|in) the (?P<s2>left|right|top|bottom)(?: side| half| part)?{}",
        ratio_tail()
    );
    r.push(rule("layout.sides", 0, View::Numeric, &sides, |c, e| {
        if !mac(e) {
            return Built::Skip;
        }
        let (Some(s1), Some(s2)) = (side_name(&c["s1"]), side_name(&c["s2"])) else {
            return Built::Skip;
        };
        let horizontal = |s: &str| s == "left" || s == "right";
        let opposite = matches!(
            (s1, s2),
            ("left", "right") | ("right", "left") | ("top", "bottom") | ("bottom", "top")
        );
        if !opposite {
            return Built::Skip;
        }
        let (a, mut res) = match app_slot_group(c, e, Refs::None, "a") {
            Ok(x) => x,
            Err(b) => return b,
        };
        let Some((rest, r2)) = app_list_any(&c["list"], e) else {
            return Built::Skip;
        };
        res.extend(r2);
        if rest.contains(&a) || rest.len() > 3 {
            return Built::Skip;
        }
        let Ok(ratios) = ratio_of(c) else {
            return Built::Skip;
        };
        let ratios = ratios.unwrap_or_default();
        let (names, kind, ratios) = if rest.len() == 1 {
            // two windows: in the order they sit, first is left or top
            let first_is_a = s1 == "left" || s1 == "top";
            let names = if first_is_a {
                vec![a, rest[0].clone()]
            } else {
                vec![rest[0].clone(), a]
            };
            (
                names,
                if horizontal(s1) { "columns" } else { "rows" },
                ratios,
            )
        } else {
            // one big window on s1, the others stacked on the other side; ratios are spoken left to right
            let kind = match s1 {
                "left" => "main_left",
                "right" => "main_right",
                "top" => "main_top",
                _ => "main_bottom",
            };
            let mut ratios = ratios;
            if (s1 == "right" || s1 == "bottom") && ratios.len() == 2 {
                ratios.reverse();
            }
            let mut names = vec![a];
            names.extend(rest);
            (names, kind, ratios)
        };
        if !ratios_fit(kind, names.len(), &ratios) {
            return Built::Skip;
        }
        let mut args = json!({"windows": windows_json(&names)});
        if kind != "columns" {
            args["direction"] = json!(kind);
        }
        if !ratios.is_empty() {
            args["ratios"] = json!(ratios);
        }
        arrange(args, res)
    }));

    // ---- ratios of the last split: "make the split seventy thirty", "make it 60 40"
    let ratio = format!(
        r"(?:make|change|set|adjust|resize|put|switch|turn|do|use|go|split|divide)(?: (?:the|this|that|it|them|both|up|my))*(?: (?P<noun>split|ratio|layout|windows|screen|division|display))?(?: (?:to|at|into|as|by|in))?(?: (?:a )?(?:ratio of )?){RATIO}"
    );
    r.push(rule("layout.ratio", 0, View::Numeric, &ratio, |c, e| {
        if !mac(e) {
            return Built::Skip;
        }
        let Ok(Some(ratios)) = ratio_of(c) else {
            return Built::Skip;
        };
        let named = c.name("noun").is_some_and(|m| {
            matches!(
                m.as_str().to_lowercase().as_str(),
                "split" | "ratio" | "layout" | "division"
            )
        });
        // "make it 70 percent" is a volume or brightness request: a lone percent needs the word split
        if ratios.len() < 2 && !named {
            return Built::Skip;
        }
        if ratios.is_empty() && !named && c.name("noun").is_none() {
            return Built::Skip;
        }
        let mut args = json!({});
        if !ratios.is_empty() {
            args["ratios"] = json!(ratios);
        } else {
            args["ratios"] = json!([1, 1]);
        }
        arrange(args, Vec::new())
    }));

    // ---- a layout of the last arrangement: "put them in a grid", "stack them", "side by side"
    let kinds = format!(
        r"(?:(?:put|arrange|lay out|line up|organi[sz]e|snap|set|make|turn|switch|change|rearrange|re arrange|tile)(?: (?:them|these|those|the|all|my|windows|everything|it|this|up|out))*(?: (?:in|into|to|as|like))?(?: a)? (?P<k>{KIND_WORDS}|grid|quarters|four corners)|(?P<s>stack)(?: (?:them|the windows|all windows|these|those|everything))?)"
    );
    r.push(rule("layout.kind", 0, View::Numeric, &kinds, |c, e| {
        if !mac(e) {
            return Built::Skip;
        }
        let kind = if c.name("s").is_some() {
            Some("rows")
        } else {
            c.name("k").and_then(|m| kind_of(m.as_str()))
        };
        match kind {
            Some(k) => arrange(json!({"direction": k}), Vec::new()),
            None => Built::Skip,
        }
    }));

    // ---- bigger and smaller
    let amt =
        r"(?:a bit|a little bit|a little|slightly|somewhat|a lot|much|way|far|quite a bit|even)";
    let make = format!(
        r"(?:make|get|let|keep)(?: (?:the|my))* (?P<a>{ONE})(?: (?:window|app|one|1|side))?(?: (?P<amt>{amt}))? (?P<w>bigger|larger|wider|taller|smaller|narrower|shorter|tinier|more narrow)"
    );
    r.push(rule("layout.resize", 0, View::Numeric, &make, |c, e| {
        resize(c, e, c["w"].to_lowercase().as_str())
    }));
    let verb = format!(
        r"(?P<w>enlarge|widen|expand|shrink|narrow)(?: (?:the|my))* (?P<a>{ONE})(?: (?:window|app|one|1|side))?(?: (?P<amt>{amt}))?"
    );
    r.push(rule(
        "layout.resize_verb",
        0,
        View::Numeric,
        &verb,
        |c, e| resize(c, e, c["w"].to_lowercase().as_str()),
    ));
    let give = format!(
        r"give(?: (?:the|my))* (?P<a>{ONE})(?: (?:window|app|one|1|side))?(?: (?P<amt>{amt}))? (?P<w>more|less) (?:room|space)"
    );
    r.push(rule(
        "layout.resize_give",
        0,
        View::Numeric,
        &give,
        |c, e| resize(c, e, c["w"].to_lowercase().as_str()),
    ));

    // ---- "make Comet 60 percent", "make the left one seventy percent of the screen"
    let pct = format!(
        r"(?:(?P<v>make|let)|(?P<v2>set))(?: (?:the|my))* (?P<a>{ONE})(?: (?:window|app|one|1|side))? (?:(?:to|be|take up|use|fill|at|as) )?(?P<p>[0-9]{{1,2}}) percent(?P<tail>(?: of the (?:screen|display|width|height)| wide| tall| width| height)?)"
    );
    r.push(rule("layout.percent", 0, View::Numeric, &pct, |c, e| {
        if !mac(e) {
            return Built::Skip;
        }
        // "set Spotify to 50 percent" may be a volume request: only "make" is bare
        if c.name("v").is_none() && c["tail"].is_empty() {
            return Built::Skip;
        }
        let Ok(p) = c["p"].parse::<f64>() else {
            return Built::Skip;
        };
        if !(1.0..100.0).contains(&p) {
            return Built::Skip;
        }
        match target(c, e) {
            Ok((mut args, res)) => {
                args["percent"] = json!(p);
                arrange(args, res)
            }
            Err(b) => b,
        }
    }));
}

/// A list of one to three names ("notes and terminal", "notes terminal").
fn app_list_any(text: &str, e: &Env<'_>) -> Option<(Vec<String>, Vec<Resolution>)> {
    if let Some(x) = app_list(text, e) {
        return Some(x);
    }
    // a single app is not a list for `app_list` (it needs two): resolve it alone
    let (n, r) = app_slot_text(text, e, Refs::None).ok()?;
    Some((vec![n], r))
}

/// The window a resize means: a side ("the left one"), else the app named or the front window.
fn target(c: &Captures<'_>, e: &Env<'_>) -> Result<(Value, Vec<Resolution>), Built> {
    if let Some(side) = c.name("a").and_then(|m| side_name(m.as_str())) {
        return Ok((json!({"which": side}), Vec::new()));
    }
    let (name, res) = app_slot_group(c, e, Refs::FrontAndLast, "a")?;
    Ok((json!({"windows": [{"app": name}]}), res))
}

fn resize(c: &Captures<'_>, e: &Env<'_>, word: &str) -> Built {
    if !mac(e) {
        return Built::Skip;
    }
    let bigger = matches!(
        word,
        "bigger" | "larger" | "wider" | "taller" | "enlarge" | "widen" | "expand" | "more"
    );
    match target(c, e) {
        Ok((mut args, res)) => {
            args["adjust"] = json!(if bigger { "bigger" } else { "smaller" });
            let step = amount(c.name("amt").map(|m| m.as_str()));
            if step != 10 {
                args["step"] = json!(step);
            }
            arrange(args, res)
        }
        Err(b) => b,
    }
}

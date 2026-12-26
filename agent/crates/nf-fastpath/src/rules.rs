//! The rule table. Every rule is an anchored, case-insensitive regex over a
//! normalised view of the transcript plus a builder that turns captures into
//! tool calls (or defers).

use crate::engine::{DeferReason, FastContext};
use crate::panes::{pane_for, strong_pane_for};
use crate::resolve::{has_reference, Resolution, Resolver};
use nf_core_types::{Platform, TargetKind, ToolCall};
use regex::{Captures, Regex};
use serde_json::{json, Value};

/// Which normalised text a rule runs on.
#[derive(Clone, Copy)]
pub(crate) enum View {
    /// Case-preserved text, number words untouched (for app names).
    Plain,
    /// Number words and ordinals converted to digits.
    Numeric,
}

/// What a rule decided.
pub(crate) enum Built {
    /// Exact calls.
    Calls(Vec<ToolCall>),
    /// Recognised but must not be run by the fast path.
    Defer(DeferReason),
    /// The text looked similar but is not this rule's command.
    Skip,
    /// Exact calls plus how names were resolved and, for a web search the
    /// user did not name an address for, the query.
    Rich(Vec<ToolCall>, Vec<Resolution>, Option<String>),
}

/// Environment passed to builders.
pub(crate) struct Env<'a> {
    pub step: i64,
    pub ctx: &'a FastContext,
    pub res: &'a Resolver,
    pub platform: Platform,
    /// The clause as the user said it, before normalisation.
    pub raw: &'a str,
    /// True when the clause is the whole request, false for one part of a
    /// compound request (whose text has already been normalised).
    pub whole: bool,
}

type Build = Box<dyn Fn(&Captures<'_>, &Env<'_>) -> Built + Send + Sync>;

/// One compiled rule.
pub(crate) struct Rule {
    pub name: &'static str,
    pub tier: u8,
    pub view: View,
    pub re: Regex,
    pub build: Build,
}

const V: &str = r"(?:the |my |our )?(?:(?:system|computer|mac|laptop|master|speaker|speakers|main) )?(?:volume|sound|audio)(?: level)?";
const B: &str =
    r"(?:the |my |our )?(?:(?:screen|display|monitor|laptop|mac) )?brightness(?: level)?";
const UP: &str =
    r"(?:increase|raise|turn up|bump up|crank up|boost|pump up|put up|bring up|step up|up)";
const DOWN: &str = r"(?:decrease|reduce|lower|turn down|bring down|drop|cut|dial down|put down|step down|dial back|down)";
const FEAT: &str = r"(?P<f>wifi|bluetooth|do not disturb|dnd|airplane mode|flight mode)";
const SET_VERBS: &str = r"(?:set|put|make|change|adjust|turn|bring|take|move|get|keep)";
const MOVE_VERBS: &str = r"(?:turn|bring|put|take|dial|set|make|move|get)";
pub(crate) const NAME: &str = r"[A-Za-z0-9][A-Za-z0-9 .+#_]{0,38}?";

/// Replace each `{N}` with a uniquely named number group (`n`, `n2`, ...)
/// because the regex engine forbids duplicate group names.
fn number_groups(p: &str) -> String {
    let mut out = String::with_capacity(p.len() + 32);
    let mut rest = p;
    let mut i = 0;
    while let Some(pos) = rest.find("{N}") {
        out.push_str(&rest[..pos]);
        i += 1;
        let name = if i == 1 {
            "n".to_string()
        } else {
            format!("n{i}")
        };
        out.push_str(&format!("(?P<{name}>[0-9]{{1,4}})"));
        rest = &rest[pos + 3..];
    }
    out.push_str(rest);
    out
}

fn expand(p: &str) -> String {
    number_groups(p)
        .replace("{V}", V)
        .replace("{B}", B)
        .replace("{UP}", UP)
        .replace("{DOWN}", DOWN)
        .replace("{FEAT}", FEAT)
        .replace("{SET}", SET_VERBS)
        .replace("{MOVE}", MOVE_VERBS)
        .replace("{NAME}", NAME)
        .replace("{PCT}", r"(?: ?percent)?")
        .replace(
            "{BR}",
            r"(?: (?:in|on|of|from|within|inside) (?:the |my )?(?P<br>[a-z]{3,16}(?: [a-z]{3,10})?))?",
        )
}

pub(crate) fn rule(
    name: &'static str,
    tier: u8,
    view: View,
    pattern: &str,
    build: impl Fn(&Captures<'_>, &Env<'_>) -> Built + Send + Sync + 'static,
) -> Rule {
    let full = format!("(?i)^(?:{})$", expand(pattern));
    let re = Regex::new(&full)
        .unwrap_or_else(|e| panic!("bad fast-path pattern for {name}: {e}\n{full}"));
    Rule {
        name,
        tier,
        view,
        re,
        build: Box::new(build),
    }
}

pub(crate) fn call(name: &str, args: Value) -> ToolCall {
    ToolCall::new(name, args)
}

pub(crate) fn one(name: &str, args: Value) -> Built {
    Built::Calls(vec![call(name, args)])
}

pub(crate) fn num(c: &Captures<'_>) -> Option<i64> {
    ["n", "n2", "n3"]
        .iter()
        .find_map(|k| c.name(k))
        .and_then(|m| m.as_str().parse::<i64>().ok())
}

/// +1 for an `up` group, -1 for a `down` group.
pub(crate) fn dir(c: &Captures<'_>) -> Option<i64> {
    if c.name("up").is_some() {
        Some(1)
    } else if c.name("down").is_some() {
        Some(-1)
    } else {
        None
    }
}

pub(crate) fn on_off(c: &Captures<'_>, key: &str) -> Option<bool> {
    match c.name(key)?.as_str().to_lowercase().as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

const RESERVED_APP_WORDS: &[&str] = &[
    "volume",
    "sound",
    "audio",
    "brightness",
    "mode",
    "theme",
    "wifi",
    "wi",
    "fi",
    "mute",
    "tab",
    "tabs",
    "window",
    "page",
    "file",
    "folder",
    "directory",
    "document",
    "site",
    "website",
    "link",
    "url",
    "setting",
    "settings",
    "preferences",
    "menu",
    "it",
    "that",
    "this",
    "them",
    "those",
    "these",
    "something",
    "anything",
    "everything",
    "new",
    "another",
    "a",
    "an",
    "one",
    "some",
    "and",
    "then",
    "with",
    "in",
    "on",
    "at",
    "for",
    "to",
    "from",
    "about",
    "by",
    "using",
    "after",
    "before",
    "up",
    "down",
    "my",
    "me",
    "please",
    "off",
    "all",
    "other",
    "else",
    "bluetooth",
    "dock",
    "taskbar",
    "night",
    "light",
    "dark",
    "screen",
    "display",
    "camera",
    "webcam",
    "dnd",
    "airplane",
    "disturb",
    "of",
    "the",
];

/// Whether `name` is a plausible single application name.
pub(crate) fn valid_app_name(name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || name.len() > 40 {
        return false;
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() > 4 {
        return false;
    }
    for w in &words {
        let lw = w.to_lowercase();
        if RESERVED_APP_WORDS.contains(&lw.as_str()) {
            return false;
        }
        if lw.chars().all(|c| c.is_ascii_digit()) && words.len() == 1 {
            return false;
        }
        if let Some((_, tld)) = lw.rsplit_once('.') {
            if !tld.is_empty() {
                return false; // looks like a URL or file name
            }
        }
    }
    true
}

/// Relative tab move (`next` or `previous`, wrapping).
fn tab_relative(caps: &Captures<'_>, _c: &FastContext, direction: &str) -> Built {
    // The executor picks the browser the user is looking at (frontmost, else the top visible
    // browser window), so a terminal in front does not matter.
    tab_call(caps, "browser_tab_switch", json!({"relative": direction}))
}

/// Every fast-path rule. Tier 0 are specific commands, tier 1 the generic
/// application commands that only apply when no tier 0 rule matched.
pub(crate) fn all_rules() -> Vec<Rule> {
    let mut r = Vec::new();
    volume(&mut r);
    brightness(&mut r);
    appearance_and_toggles(&mut r);
    settings(&mut r);
    browser(&mut r);
    windows(&mut r);
    misc(&mut r);
    apps(&mut r);
    crate::layout::layout(&mut r);
    crate::webrules::web(&mut r);
    crate::instant::instant(&mut r);
    crate::inputrules::input(&mut r);
    crate::osrules::osrules(&mut r);
    crate::guirules::guirules(&mut r);
    r
}

fn vol_set(n: i64) -> Built {
    if (0..=100).contains(&n) {
        one("audio_set_volume", json!({"percent": n}))
    } else {
        Built::Defer(DeferReason::OutOfRange)
    }
}

fn vol_delta(sign: i64, n: i64) -> Built {
    if (1..=100).contains(&n) {
        one("audio_change_volume", json!({"delta": sign * n}))
    } else {
        Built::Defer(DeferReason::OutOfRange)
    }
}

fn volume(r: &mut Vec<Rule>) {
    let num_set = |c: &Captures<'_>, _: &Env<'_>| num(c).map_or(Built::Skip, vol_set);
    r.push(rule(
        "volume.set",
        0,
        View::Numeric,
        r"{SET} {V} (?:to|at|as|on) {N}{PCT}",
        num_set,
    ));
    r.push(rule(
        "volume.set_bare",
        0,
        View::Numeric,
        r"{V} (?:to |at |is |of )?{N}{PCT}",
        num_set,
    ));
    r.push(rule(
        "volume.set_make",
        0,
        View::Numeric,
        r"(?:make|set) {V} {N}{PCT}",
        num_set,
    ));
    r.push(rule(
        "volume.set_dir_to",
        0,
        View::Numeric,
        r"(?:{UP}|{DOWN}) {V} to {N}{PCT}",
        num_set,
    ));
    r.push(rule(
        "volume.set_dir_after",
        0,
        View::Numeric,
        r"{MOVE} {V} (?:up|down|higher|lower) to {N}{PCT}",
        num_set,
    ));

    let rel = |c: &Captures<'_>, _: &Env<'_>| match (dir(c), num(c)) {
        (Some(s), Some(n)) => vol_delta(s, n),
        _ => Built::Skip,
    };
    r.push(rule(
        "volume.rel_verb",
        0,
        View::Numeric,
        r"(?:(?P<up>{UP})|(?P<down>{DOWN})) {V} (?:by )?{N}{PCT}",
        rel,
    ));
    r.push(rule(
        "volume.rel_after",
        0,
        View::Numeric,
        r"(?:{MOVE} )?{V} (?:(?P<up>up|higher)|(?P<down>down|lower)) (?:by )?{N}{PCT}",
        rel,
    ));

    let step = |c: &Captures<'_>, e: &Env<'_>| match dir(c) {
        Some(s) => one("audio_change_volume", json!({"delta": s * e.step})),
        None => Built::Skip,
    };
    r.push(rule(
        "volume.step_verb",
        0,
        View::Numeric,
        r"(?:(?P<up>{UP})|(?P<down>{DOWN})) {V}",
        step,
    ));
    r.push(rule(
        "volume.step_after",
        0,
        View::Numeric,
        r"(?:{MOVE} )?{V} (?:(?P<up>up|higher)|(?P<down>down|lower))",
        step,
    ));
    r.push(rule("volume.step_more_less", 0, View::Numeric,
        r"(?:make|get) {V} (?:(?P<up>more|louder|higher|bigger|stronger)|(?P<down>less|softer|quieter|lower|smaller|weaker))",
        step));
    r.push(rule(
        "volume.step_comparative",
        0,
        View::Numeric,
        r"(?:(?:make|get|go) )?(?:it )?(?:(?P<up>louder)|(?P<down>quieter|softer))",
        step,
    ));
    r.push(rule(
        "volume.step_more_noun",
        0,
        View::Numeric,
        r"(?:(?P<up>more)|(?P<down>less)) {V}",
        step,
    ));

    let special = |c: &Captures<'_>, _: &Env<'_>| {
        if c.name("max").is_some() {
            vol_set(100)
        } else if c.name("min").is_some() {
            vol_set(0)
        } else if c.name("half").is_some() {
            vol_set(50)
        } else {
            Built::Skip
        }
    };
    r.push(rule("volume.special", 0, View::Numeric,
        r"(?:(?:set|turn|put|make) )?{V} (?:to |at )?(?:(?P<max>max|maximum|full|highest)|(?P<min>min|minimum|lowest)|(?P<half>half))",
        special));
    r.push(rule(
        "volume.special_adj",
        0,
        View::Numeric,
        r"(?:(?P<max>max|maximum|full|highest)|(?P<min>min|minimum|lowest)|(?P<half>half)) {V}",
        special,
    ));

    r.push(rule("volume.mute", 0, View::Numeric,
        r"(?P<un>un)?mute(?: {V}| (?:the |my )?(?:mac|computer|laptop|pc|speakers|everything|system|audio))?",
        |c, _| one("audio_mute", json!({"muted": c.name("un").is_none()}))));
    r.push(rule(
        "volume.turn_off_on",
        0,
        View::Numeric,
        r"turn (?P<s>off|on) {V}",
        |c, _| on_off(c, "s").map_or(Built::Skip, |on| one("audio_mute", json!({"muted": !on}))),
    ));
    r.push(rule(
        "volume.turn_noun_off_on",
        0,
        View::Numeric,
        r"turn {V} (?P<s>off|on)",
        |c, _| on_off(c, "s").map_or(Built::Skip, |on| one("audio_mute", json!({"muted": !on}))),
    ));
    r.push(rule("volume.get", 0, View::Numeric,
        r"(?:what is|whats|tell me|show me|get|check) (?:the |my )?(?:current )?(?:system |master )?(?:volume|sound|audio)(?: level)?",
        |_, _| one("audio_get_volume", json!({}))));
}

fn bri_set(n: i64) -> Built {
    if (0..=100).contains(&n) {
        one("display_set_brightness", json!({"percent": n}))
    } else {
        Built::Defer(DeferReason::OutOfRange)
    }
}

fn bri_delta(sign: i64, n: i64) -> Built {
    if (1..=100).contains(&n) {
        one("display_change_brightness", json!({"delta": sign * n}))
    } else {
        Built::Defer(DeferReason::OutOfRange)
    }
}

fn brightness(r: &mut Vec<Rule>) {
    let num_set = |c: &Captures<'_>, _: &Env<'_>| num(c).map_or(Built::Skip, bri_set);
    r.push(rule(
        "brightness.set",
        0,
        View::Numeric,
        r"{SET} {B} (?:to|at|as|on) {N}{PCT}",
        num_set,
    ));
    r.push(rule(
        "brightness.set_bare",
        0,
        View::Numeric,
        r"{B} (?:to |at |is |of )?{N}{PCT}",
        num_set,
    ));
    r.push(rule(
        "brightness.set_make",
        0,
        View::Numeric,
        r"(?:make|set) {B} {N}{PCT}",
        num_set,
    ));
    r.push(rule(
        "brightness.set_dir_to",
        0,
        View::Numeric,
        r"(?:{UP}|{DOWN}) {B} to {N}{PCT}",
        num_set,
    ));
    let rel = |c: &Captures<'_>, _: &Env<'_>| match (dir(c), num(c)) {
        (Some(s), Some(n)) => bri_delta(s, n),
        _ => Built::Skip,
    };
    r.push(rule(
        "brightness.rel_verb",
        0,
        View::Numeric,
        r"(?:(?P<up>{UP})|(?P<down>{DOWN})) {B} (?:by )?{N}{PCT}",
        rel,
    ));
    r.push(rule(
        "brightness.rel_after",
        0,
        View::Numeric,
        r"(?:{MOVE} )?{B} (?:(?P<up>up|higher)|(?P<down>down|lower)) (?:by )?{N}{PCT}",
        rel,
    ));
    let step = |c: &Captures<'_>, e: &Env<'_>| match dir(c) {
        Some(s) => one("display_change_brightness", json!({"delta": s * e.step})),
        None => Built::Skip,
    };
    r.push(rule(
        "brightness.step_verb",
        0,
        View::Numeric,
        r"(?:(?P<up>{UP})|(?P<down>{DOWN})) {B}",
        step,
    ));
    r.push(rule(
        "brightness.step_after",
        0,
        View::Numeric,
        r"(?:{MOVE} )?{B} (?:(?P<up>up|higher)|(?P<down>down|lower))",
        step,
    ));
    r.push(rule(
        "brightness.step_make",
        0,
        View::Numeric,
        r"(?:make|get) {B} (?:(?P<up>more|higher|brighter)|(?P<down>less|lower|dimmer))",
        step,
    ));
    r.push(rule("brightness.step_comparative", 0, View::Numeric,
        r"(?:(?:make|get) )?(?:(?:it|the screen|the display|my screen|the monitor|my display) )?(?:(?P<up>brighter)|(?P<down>dimmer))",
        step));
    r.push(rule(
        "brightness.brighten_dim",
        0,
        View::Numeric,
        r"(?:(?P<up>brighten)|(?P<down>dim)) (?:the |my )?(?:screen|display|monitor|laptop screen)",
        step,
    ));
    let special = |c: &Captures<'_>, _: &Env<'_>| {
        if c.name("max").is_some() {
            bri_set(100)
        } else {
            bri_set(50)
        }
    };
    r.push(rule(
        "brightness.special",
        0,
        View::Numeric,
        r"(?:(?:set|turn|put|make) )?{B} (?:to |at )?(?:(?P<max>max|maximum|full|highest)|(?P<half>half))",
        special,
    ));
    r.push(rule(
        "brightness.special_adj",
        0,
        View::Numeric,
        r"(?:(?P<max>max|maximum|full|highest)|(?P<half>half)) {B}",
        special,
    ));
}

fn appearance_and_toggles(r: &mut Vec<Rule>) {
    let dark = |v: bool| {
        move |_: &Captures<'_>, _: &Env<'_>| one("display_set_dark_mode", json!({"enabled": v}))
    };
    r.push(rule(
        "dark.turn_on_off",
        0,
        View::Numeric,
        r"(?:turn|switch|set|put) (?P<s>on|off) (?:the )?dark (?:mode|theme|appearance)",
        |c, _| {
            on_off(c, "s").map_or(Built::Skip, |v| {
                one("display_set_dark_mode", json!({"enabled": v}))
            })
        },
    ));
    r.push(rule(
        "dark.turn_mode_on_off",
        0,
        View::Numeric,
        r"(?:turn|switch|set|put) (?:the )?dark (?:mode|theme|appearance) (?P<s>on|off)",
        |c, _| {
            on_off(c, "s").map_or(Built::Skip, |v| {
                one("display_set_dark_mode", json!({"enabled": v}))
            })
        },
    ));
    r.push(rule(
        "dark.mode_on_off",
        0,
        View::Numeric,
        r"dark (?:mode|theme) (?P<s>on|off)",
        |c, _| {
            on_off(c, "s").map_or(Built::Skip, |v| {
                one("display_set_dark_mode", json!({"enabled": v}))
            })
        },
    ));
    r.push(rule(
        "dark.enable",
        0,
        View::Numeric,
        r"(?:enable|activate|use|start) (?:the )?dark (?:mode|theme|appearance)",
        dark(true),
    ));
    r.push(rule(
        "dark.disable",
        0,
        View::Numeric,
        r"(?:disable|deactivate|stop using|exit|leave) (?:the )?dark (?:mode|theme|appearance)",
        dark(false),
    ));
    r.push(rule(
        "dark.switch_to_dark",
        0,
        View::Numeric,
        r"(?:switch|change|go|turn|set) (?:over )?to (?:the )?dark (?:mode|theme|appearance)",
        dark(true),
    ));
    r.push(rule(
        "dark.switch_to_light",
        0,
        View::Numeric,
        r"(?:switch|change|go|turn|set) (?:over )?to (?:the )?light (?:mode|theme|appearance)",
        dark(false),
    ));
    r.push(rule(
        "dark.use_light",
        0,
        View::Numeric,
        r"(?:enable|activate|use) (?:the )?light (?:mode|theme|appearance)",
        dark(false),
    ));
    r.push(rule(
        "dark.light_mode_on",
        0,
        View::Numeric,
        r"light mode on",
        dark(false),
    ));
    r.push(rule(
        "dark.set_appearance",
        0,
        View::Numeric,
        r"set (?:the )?appearance to (?P<m>dark|light)",
        |c, _| {
            one(
                "display_set_dark_mode",
                json!({"enabled": c["m"].eq_ignore_ascii_case("dark")}),
            )
        },
    ));

    r.push(rule(
        "night.turn",
        0,
        View::Numeric,
        r"(?:turn|switch|set) (?P<s>on|off) (?:the )?night (?:shift|light)",
        |c, _| {
            on_off(c, "s").map_or(Built::Skip, |v| {
                one("display_set_night_light", json!({"enabled": v}))
            })
        },
    ));
    r.push(rule(
        "night.turn_after",
        0,
        View::Numeric,
        r"(?:turn|switch|set) (?:the )?night (?:shift|light) (?P<s>on|off)",
        |c, _| {
            on_off(c, "s").map_or(Built::Skip, |v| {
                one("display_set_night_light", json!({"enabled": v}))
            })
        },
    ));
    r.push(rule(
        "night.bare_on_off",
        0,
        View::Numeric,
        r"night (?:shift|light) (?P<s>on|off)",
        |c, _| {
            on_off(c, "s").map_or(Built::Skip, |v| {
                one("display_set_night_light", json!({"enabled": v}))
            })
        },
    ));
    r.push(rule(
        "night.enable",
        0,
        View::Numeric,
        r"(?P<s>enable|disable) (?:the )?night (?:shift|light)",
        |c, _| {
            one(
                "display_set_night_light",
                json!({"enabled": c["s"].eq_ignore_ascii_case("enable")}),
            )
        },
    ));

    let feature = |c: &Captures<'_>| -> Option<&'static str> {
        match c.name("f")?.as_str().to_lowercase().as_str() {
            "wifi" => Some("wifi"),
            "bluetooth" => Some("bluetooth"),
            "do not disturb" | "dnd" => Some("do_not_disturb"),
            "airplane mode" | "flight mode" => Some("airplane_mode"),
            _ => None,
        }
    };
    let toggle = move |c: &Captures<'_>, v: bool| match feature(c) {
        Some(f) => one("system_toggle", json!({"feature": f, "enabled": v})),
        None => Built::Skip,
    };
    r.push(rule(
        "toggle.turn_on_off",
        0,
        View::Numeric,
        r"(?:turn|switch|set|put) (?P<s>on|off) (?:the |my )?{FEAT}",
        move |c, _| on_off(c, "s").map_or(Built::Skip, |v| toggle(c, v)),
    ));
    r.push(rule(
        "toggle.turn_feature_on_off",
        0,
        View::Numeric,
        r"(?:turn|switch|set|put) (?:the |my )?{FEAT} (?P<s>on|off)",
        move |c, _| on_off(c, "s").map_or(Built::Skip, |v| toggle(c, v)),
    ));
    r.push(rule(
        "brightness.get",
        0,
        View::Numeric,
        r"(?:(?:what is|whats|tell me|show me|get|check|read) (?:the |my )?(?:current )?(?:(?:screen|display|monitor|laptop|mac) )?brightness(?: level)?|how bright is (?:the |my )?(?:screen|display|monitor)(?: right now)?)",
        |_, _| one("display_get_brightness", json!({})),
    ));
    r.push(rule(
        "dark.get",
        0,
        View::Numeric,
        r"(?:is (?:the |my )?dark (?:mode|theme) (?:on|off|enabled|disabled|active|turned on|turned off|switched on|switched off)|(?:check|see|tell me|let me know) (?:if|whether) (?:the |my )?dark (?:mode|theme) is (?:on|off|enabled|disabled|active|turned on|turned off)|(?:am i|are we) (?:in|using) (?:the )?dark (?:mode|theme))",
        |_, _| one("display_get_dark_mode", json!({})),
    ));
    let get_toggle = move |c: &Captures<'_>, _: &Env<'_>| match feature(c) {
        Some(f) => one("system_get_toggle", json!({"feature": f})),
        None => Built::Skip,
    };
    r.push(rule(
        "toggle.get_is",
        0,
        View::Numeric,
        r"is (?:the |my )?{FEAT} (?:currently )?(?:on|off|enabled|disabled|active|turned on|turned off|switched on|switched off)",
        get_toggle,
    ));
    r.push(rule(
        "toggle.get_check",
        0,
        View::Numeric,
        r"(?:check|see|tell me|let me know) (?:if|whether) (?:the |my )?{FEAT} is (?:on|off|enabled|disabled|active|turned on|turned off)",
        get_toggle,
    ));
    r.push(rule(
        "toggle.get_status",
        0,
        View::Numeric,
        r"(?:what is|whats|check|show me|tell me) the (?:status|state) of (?:the |my )?{FEAT}",
        get_toggle,
    ));
    r.push(rule(
        "toggle.enable_disable",
        0,
        View::Numeric,
        r"(?P<s>enable|disable|activate|deactivate) (?:the |my )?{FEAT}",
        move |c, _| {
            let on = matches!(c["s"].to_lowercase().as_str(), "enable" | "activate");
            toggle(c, on)
        },
    ));
    r.push(rule(
        "toggle.feature_on_off",
        0,
        View::Numeric,
        r"{FEAT} (?P<s>on|off)",
        move |c, _| on_off(c, "s").map_or(Built::Skip, |v| toggle(c, v)),
    ));
}

const SHOW: &str =
    r"(?:open|show|launch|go to|take me to|bring up|pull up|open up|show me|navigate to|start)";
const SYS: &str = r"(?:system |windows |mac |pc )?";

fn settings(r: &mut Vec<Rule>) {
    let open = |pane: &str| one("settings_open", json!({"pane": pane}));
    let pat = |s: &str| s.replace("{SHOW}", SHOW).replace("{SYS}", SYS);
    r.push(rule("settings.of", 0, View::Plain,
        &pat(r"{SHOW} (?:me )?(?:the )?{SYS}settings (?:of|for|to|on|about|related to) (?:the )?(?P<p>[A-Za-z ]{2,40}?)(?: settings| page| options| panel| pane)?"),
        move |c, _| pane_for(&c["p"]).map_or(Built::Skip, open)));
    r.push(rule("settings.named", 0, View::Plain,
        &pat(r"{SHOW} (?:me )?(?:the )?{SYS}(?P<p>[A-Za-z ]{2,40}?) (?:settings|preferences|options)(?: page| pane| panel| screen| window| menu)?"),
        move |c, _| pane_for(&c["p"]).map_or(Built::Skip, open)));
    r.push(rule(
        "settings.general",
        0,
        View::Plain,
        &pat(r"{SHOW} (?:me )?(?:the )?{SYS}(?:settings|preferences)(?: app| page| window)?"),
        move |_, _| open("general"),
    ));
    r.push(rule("settings.then_pane", 0, View::Plain,
        &pat(r"{SHOW} (?:the )?{SYS}settings (?:and|then) (?:go to |open |show |click on |select |click )?(?:the )?(?P<p>[A-Za-z ]{2,40})"),
        move |c, _| pane_for(&c["p"]).map_or(Built::Skip, open)));
    r.push(rule(
        "settings.strong_alias",
        0,
        View::Plain,
        &pat(r"(?:open|show|launch|show me|go to) (?:the )?(?P<p>[A-Za-z ]{3,30})"),
        move |c, _| strong_pane_for(&c["p"]).map_or(Built::Skip, open),
    ));
}

/// The browser named at the end of a tab command ("... on Comet Browser", "... in Chrome"):
/// `Ok(None)` when none was said, `Err` when the words are not a browser ("in the other window").
fn browser_slot(c: &Captures<'_>) -> Result<Option<String>, ()> {
    let Some(m) = c.name("br") else {
        return Ok(None);
    };
    let spoken = m.as_str().trim();
    if let Some(b) = crate::webrules::browser_of_app(spoken) {
        return Ok(Some(b.to_string()));
    }
    let lower = spoken.to_lowercase();
    match lower.strip_suffix(" browser") {
        Some(name) if !name.is_empty() && !name.contains(' ') => {
            Ok(Some(crate::webrules::browser_of_app(name).map_or_else(
                || {
                    let mut n = name.to_string();
                    n[..1].make_ascii_uppercase();
                    n
                },
                str::to_string,
            )))
        }
        _ => Err(()),
    }
}

/// A spoken site name as written: "x dot com" is "x.com", "docs dot google dot com" is
/// "docs.google.com"; words with no "dot" stay as they are.
fn spoken_host(said: &str) -> String {
    let words: Vec<&str> = said.split_whitespace().collect();
    if !words.iter().any(|w| w.eq_ignore_ascii_case("dot")) {
        return said.trim().to_string();
    }
    let mut out = String::new();
    let mut i = 0;
    while i < words.len() {
        if words[i].eq_ignore_ascii_case("dot") && i + 1 < words.len() && !out.is_empty() {
            out.push('.');
            out.push_str(words[i + 1]);
            i += 2;
        } else {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(words[i]);
            i += 1;
        }
    }
    // An address is lower case ("X dot com" is x.com).
    if out.contains('.') && !out.contains(' ') {
        out = out.to_lowercase();
    }
    out
}

/// A tab tool call with the browser the user named, if any.
fn tab_call(c: &Captures<'_>, tool: &str, mut args: Value) -> Built {
    match browser_slot(c) {
        Ok(Some(b)) => {
            args["browser"] = Value::String(b);
            one(tool, args)
        }
        Ok(None) => one(tool, args),
        Err(()) => Built::Skip,
    }
}

fn tab_idx(c: &Captures<'_>, _: &Env<'_>) -> Built {
    match num(c) {
        Some(n) if (1..=99).contains(&n) => tab_call(c, "browser_tab_switch", json!({"index": n})),
        Some(_) => Built::Defer(DeferReason::OutOfRange),
        None => Built::Skip,
    }
}

fn browser(r: &mut Vec<Rule>) {
    r.push(rule(
        "tab.close_current",
        0,
        View::Numeric,
        r"close (?:(?:this|the|that|current|my|active|open|browser) )*tab{BR}",
        |c, _| tab_call(c, "browser_tab_close", json!({})),
    ));
    r.push(rule(
        "tab.minimize",
        0,
        View::Numeric,
        r"minimi[sz]e (?:(?:this|the|that|current|my|active|open|browser) )*tab",
        |_, _| one("window_minimize", json!({})),
    ));
    r.push(rule(
        "tab.close_last",
        0,
        View::Numeric,
        r"close (?:the )?last tab{BR}",
        |c, _| tab_call(c, "browser_tab_close", json!({"index": -1})),
    ));
    r.push(rule(
        "tab.close_index",
        0,
        View::Numeric,
        r"close (?:the )?(?:tab (?:number |no |num )?{N}|{N} tab){BR}",
        |c, _| match num(c) {
            Some(n) if (1..=99).contains(&n) => {
                tab_call(c, "browser_tab_close", json!({"index": n}))
            }
            Some(_) => Built::Defer(DeferReason::OutOfRange),
            None => Built::Skip,
        },
    ));
    r.push(rule(
        "tab.new_bare",
        0,
        View::Numeric,
        r"new (?:browser )?tab{BR}",
        |c, _| tab_call(c, "browser_tab_new", json!({})),
    ));
    r.push(rule("tab.new", 0, View::Numeric,
        r"(?:open|create|make|start|add)(?: up)? (?:(?:a|an|another|one) (?:new )?|new )(?:browser )?tab{BR}",
        |c, _| tab_call(c, "browser_tab_new", json!({}))));
    r.push(rule("tab.reload", 0, View::Numeric,
        r"(?:reload|refresh)(?: (?:this|the|current|that))?(?: (?:current|open))?(?: page| tab| website| site| webpage)?",
        |_, _| one("browser_reload", json!({}))));
    // "reload this X dot com tab", "refresh the GitHub tab": the tab that is named, then a reload.
    // The tab is chosen by name (the agent verifies it against the open tabs), never opened anew.
    r.push(rule(
        "tab.reload_named",
        0,
        View::Plain,
        r"(?:reload|refresh)(?: (?:this|the|that|my))? (?P<t>[A-Za-z0-9 .]{1,40}?) (?:tab|page|site|website|webpage){BR}",
        |c, _| {
            const RESERVED: &[&str] = &[
                "this", "that", "current", "my", "the", "a", "an", "one", "browser", "open",
                "active", "new", "other", "another", "last", "first", "next", "previous", "all",
                "every", "second", "third", "tab", "page", "same", "whole", "entire", "it",
            ];
            let said = c["t"].trim();
            let words: Vec<String> = said.split_whitespace().map(str::to_lowercase).collect();
            if words.is_empty()
                || words.len() > 5
                || words.iter().any(|w| {
                    RESERVED.contains(&w.as_str()) || w.chars().any(|ch| ch.is_ascii_digit())
                })
            {
                return Built::Skip;
            }
            let name = spoken_host(said);
            let mut args = json!({ "match": name });
            if let Ok(Some(b)) = browser_slot(c) {
                args["browser"] = Value::String(b);
            }
            let mut reload = json!({});
            if let Some(b) = args.get("browser").cloned() {
                reload["browser"] = b;
            }
            Built::Calls(vec![
                call("browser_tab_switch", args),
                call("browser_reload", reload),
            ])
        },
    ));
    r.push(rule("tab.switch_to_index", 0, View::Numeric,
        r"(?:go|switch|change|move|jump|navigate|flip)(?: (?:on|over|back))? to (?:the )?(?:(?:browser )?tab (?:number |no |num )?{N}|{N} (?:browser )?tab){BR}",
        tab_idx));
    r.push(rule(
        "tab.change_tab_to",
        0,
        View::Numeric,
        r"(?:go|switch|change|move|jump) (?:the )?tab to (?:number |no |num )?{N}",
        tab_idx,
    ));
    r.push(rule("tab.open_index", 0, View::Numeric,
        r"(?:open|show|select|focus|activate|show me) (?:the )?(?:tab (?:number |no |num )?{N}|{N} tab){BR}", tab_idx));
    r.push(rule(
        "tab.bare_index",
        0,
        View::Numeric,
        r"(?:browser )?tab {N}",
        tab_idx,
    ));
    r.push(rule(
        "tab.last",
        0,
        View::Numeric,
        r"(?:(?:go|switch|change|move|jump|navigate)(?: (?:on|over))? to|select|show|open|focus) (?:the )?last tab{BR}",
        |c, _| tab_call(c, "browser_tab_switch", json!({"index": -1})),
    ));
    r.push(rule(
        "tab.switch_by_title",
        0,
        View::Plain,
        r"(?:go|switch|change|move)(?: (?:on|over))? to (?:the )?(?P<t>[A-Za-z0-9 .]{1,40}?) tab{BR}",
        |c, _| {
            let t = c["t"].trim().to_string();
            const RESERVED: &[&str] = &[
                "next", "previous", "prev", "last", "first", "new", "other", "another", "current",
                "this", "that", "my", "a", "an", "one", "browser", "open", "back", "same", "right",
                "left", "second", "third", "tab",
            ];
            let words: Vec<String> = t.split_whitespace().map(str::to_lowercase).collect();
            let digits = words
                .iter()
                .any(|w| w.chars().any(|ch| ch.is_ascii_digit()));
            if words.is_empty()
                || words.len() > 3
                || digits
                || words.iter().any(|w| RESERVED.contains(&w.as_str()))
            {
                Built::Skip
            } else {
                tab_call(c, "browser_tab_switch", json!({"match": t}))
            }
        },
    ));
    r.push(rule(
        "tab.close_by_title",
        0,
        View::Plain,
        r"(?:close|shut|kill|get rid of) (?:my |the )?(?P<t>[A-Za-z0-9 .]{1,30}?) tab{BR}",
        |c, _| {
            const RESERVED: &[&str] = &[
                "this", "that", "current", "my", "the", "a", "an", "one", "browser", "open",
                "active", "new", "other", "another", "last", "first", "next", "previous", "all",
                "every", "second", "third", "tab", "it",
            ];
            let t = c["t"].trim();
            let words: Vec<String> = t.split_whitespace().map(str::to_lowercase).collect();
            if words.is_empty()
                || words.len() > 3
                || words.iter().any(|w| {
                    RESERVED.contains(&w.as_str()) || w.chars().any(|ch| ch.is_ascii_digit())
                })
            {
                Built::Skip
            } else {
                tab_call(c, "browser_tab_close", json!({"match": t}))
            }
        },
    ));
    r.push(rule(
        "tab.close_current_verbs",
        0,
        View::Numeric,
        r"(?:close|shut|kill|get rid of) (?:(?:this|the|that|current|my|active|open|browser) )*tab{BR}",
        |c, _| tab_call(c, "browser_tab_close", json!({})),
    ));
    r.push(rule(
        "tab.list",
        0,
        View::Numeric,
        r"(?:list|show|show me|what are)(?: all)?(?: the| my)?(?: open| browser)? tabs|how many tabs(?: do i have)?(?: open)?",
        |_, _| one("browser_tab_list", json!({})),
    ));
    r.push(rule(
        "tab.one_forward_back",
        0,
        View::Numeric,
        r"(?:go|move|jump|switch) (?:one )?tab (?P<d>forward|back|backward|backwards|ahead)",
        |c, e| {
            let rel =
                if c["d"].eq_ignore_ascii_case("forward") || c["d"].eq_ignore_ascii_case("ahead") {
                    "next"
                } else {
                    "previous"
                };
            tab_relative(c, e.ctx, rel)
        },
    ));
    r.push(rule(
        "tab.next",
        0,
        View::Numeric,
        r"(?:(?:go|switch|move|change|jump)(?: (?:on|over))? to (?:the )?)?next (?:browser )?tab{BR}",
        |c, e| tab_relative(c, e.ctx, "next"),
    ));
    r.push(rule("tab.previous", 0, View::Numeric,
        r"(?:(?:go|switch|move|change|jump)(?: (?:on|over))? (?:back )?to (?:the )?)?(?:previous|prev) (?:browser )?tab{BR}",
        |c, e| tab_relative(c, e.ctx, "previous")));
}

fn windows(r: &mut Vec<Rule>) {
    r.push(rule(
        "window.act",
        0,
        View::Numeric,
        r"(?P<m>minimize|maximize|close) (?:(?:this|the|current|front|active|my) )*window",
        |c, _| match c["m"].to_lowercase().as_str() {
            "minimize" => one("window_minimize", json!({})),
            "maximize" => one("window_maximize", json!({})),
            "close" => one("window_close", json!({})),
            _ => Built::Skip,
        },
    ));
    // Put a window on one side of the screen: window_arrange moves it through Accessibility without
    // bringing anything to the front ("shift the terminal towards the right side" was a ui_move with
    // shift held in demo v3). Inside a split it also reorders the windows.
    r.push(rule(
        "window.tile",
        0,
        View::Numeric,
        r"(?:move|shift|snap|push|slide|put|send|tile|dock|pin)(?: (?:this|the|current|front|active|my))* (?:(?P<a>[a-z0-9 ]+?)(?: window| app)? |(?:window |it |this |that )?)(?:over )?(?:to|towards|toward|on|at|into)(?: the)? (?P<d>left|right|top|bottom)(?: half| side| edge| part| corner)?(?: of (?:the )?(?:screen|display|monitor))?",
        |c, e| {
            if e.platform != Platform::MacOs {
                return Built::Skip;
            }
            let side = c["d"].to_lowercase();
            let mut res = Vec::new();
            let mut args = json!({"position": side});
            if c.name("a").is_some_and(|m| {
                let t = m.as_str().trim();
                t.contains(" and ") || t.contains(" on the ")
            }) {
                // two windows named: window_arrange layouts own that (layout.sides)
                return Built::Skip;
            }
            if c.name("a").is_some_and(|m| {
                !matches!(m.as_str().trim(), "" | "window" | "it" | "this" | "that" | "the window")
            }) {
                match app_slot(c, e, Refs::FrontAndLast) {
                    Ok((name, r)) => {
                        args["windows"] = json!([{"app": name}]);
                        res = r;
                    }
                    Err(b) => return b,
                }
            }
            Built::Rich(vec![call("window_arrange", args)], res, None)
        },
    ));
    r.push(rule("window.move_named", 0, View::Numeric,
        r"(?:move|send|put) (?:(?:this|the|current|front) )*window to (?:the )?(?P<w>next|previous|main|primary) (?:display|screen|monitor)",
        |c, _| {
            let w = match c["w"].to_lowercase().as_str() {
                "primary" => "main".to_string(),
                other => other.to_string(),
            };
            one("window_move_to_display", json!({"display": w}))
        }));
    r.push(rule("window.move_index", 0, View::Numeric,
        r"(?:move|send|put) (?:(?:this|the|current|front) )*window to (?:the )?(?:(?:display|screen|monitor) {N}|{N} (?:display|screen|monitor))",
        |c, _| match num(c) {
            Some(n) if (1..=9).contains(&n) => one("window_move_to_display", json!({"display": n.to_string()})),
            Some(_) => Built::Defer(DeferReason::OutOfRange),
            None => Built::Skip,
        }));
}

fn misc(r: &mut Vec<Rule>) {
    r.push(rule("camera.open", 0, View::Numeric,
        r"(?:open|launch|start|turn on|switch on|show|fire up|bring up)(?: up)? (?:the |my )?(?:camera|webcam)(?: app| application)?",
        |_, _| one("camera_open", json!({}))));
    r.push(rule("screenshot.screen", 0, View::Numeric,
        r"(?:(?:take|grab|capture|make)(?: me)? (?:a |an )?)?(?:screenshot|screen shot|screen capture)",
        |_, _| one("system_screenshot", json!({}))));
    r.push(rule("screenshot.window", 0, View::Numeric,
        r"(?:take|grab|capture) (?:a |an )?(?:screenshot|screen shot) of (?:(?:this|the|my|current|front|active) )*window",
        |_, _| one("system_screenshot", json!({"target": "window"}))));
    r.push(rule(
        "system.lock",
        0,
        View::Numeric,
        r"lock (?:the |my |this )?(?:screen|computer|mac|laptop|pc|macbook|system)",
        |_, _| one("system_lock", json!({})),
    ));
    r.push(rule("system.sleep", 0, View::Numeric,
        r"(?:put (?:the |my |this )?(?:computer|mac|laptop|pc|macbook|system) (?:to sleep|in sleep mode|into sleep mode)|sleep (?:the |my |this )?(?:computer|mac|laptop|pc|system|macbook)|go to sleep)",
        |_, _| one("system_sleep", json!({}))));
    r.push(rule("media.play_pause", 0, View::Numeric,
        r"(?:(?:play|pause|resume|continue)(?: (?:the )?(?:music|song|track|video|media|playback|audio))?|play pause|play or pause|toggle (?:play|playback|music|play pause))",
        |_, _| one("media_play_pause", json!({}))));
    r.push(rule("media.next", 0, View::Numeric,
        r"(?:(?:play |go to |skip to |switch to )?(?:the )?next (?:song|track|one|1|music|video)|skip(?: this| the| current)?(?: song| track)?)",
        |_, _| one("media_next", json!({}))));
    r.push(rule(
        "media.previous",
        0,
        View::Numeric,
        r"(?:play |go to |skip to |go back to )?(?:the )?(?:previous|prev) (?:song|track|one|1)",
        |_, _| one("media_previous", json!({})),
    ));
    r.push(rule("apps.list", 0, View::Numeric,
        r"(?:(?:what|which) apps are (?:running|open)|(?:list|show)(?: me)?(?: all)?(?: the)? (?:running|open) apps)",
        |_, _| one("app_list_running", json!({}))));
}

/// How a rule treats "this", "current", "it" and "the last one" in its app slot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refs {
    /// References are not resolved: the rule skips them.
    None,
    /// The front app ("this app", "the current one") and the last app target ("it").
    FrontAndLast,
}

/// A front-app reference: only articles and words that point at the front app.
fn is_front_ref(a: &str) -> bool {
    let a = a.to_lowercase().replace("in front", "front");
    let words: Vec<String> = a.split_whitespace().map(str::to_lowercase).collect();
    !words.is_empty()
        && words.iter().any(|w| {
            matches!(
                w.as_str(),
                "this" | "current" | "front" | "frontmost" | "active" | "top"
            )
        })
        && words.iter().all(|w| {
            matches!(
                w.as_str(),
                "this"
                    | "the"
                    | "current"
                    | "front"
                    | "frontmost"
                    | "active"
                    | "top"
                    | "one"
                    | "app"
                    | "application"
                    | "program"
                    | "window"
            )
        })
}

/// A reference to the last thing acted on.
fn is_last_ref(a: &str) -> bool {
    let l = a.trim().to_lowercase();
    matches!(
        l.as_str(),
        "it" | "that"
            | "that one"
            | "them"
            | "the last one"
            | "last one"
            | "the last app"
            | "last app"
            | "the same one"
            | "the same app"
            | "that app"
    )
}

/// Seconds a "it" or "that" stays attached to the last app touched.
const LAST_TARGET_WINDOW_S: u32 = 180;

/// Resolve an app slot: references through the context, names through the
/// resolver. `Err` carries what the rule should return instead.
pub(crate) fn app_slot(
    c: &Captures<'_>,
    env: &Env<'_>,
    refs: Refs,
) -> Result<(String, Vec<Resolution>), Built> {
    app_slot_group(c, env, refs, "a")
}

/// Like [`app_slot`] for the capture group of another name (rules with two apps).
pub(crate) fn app_slot_group(
    c: &Captures<'_>,
    env: &Env<'_>,
    refs: Refs,
    group: &str,
) -> Result<(String, Vec<Resolution>), Built> {
    let Some(m) = c.name(group) else {
        return Err(Built::Skip);
    };
    app_slot_text(m.as_str(), env, refs)
}

/// Resolve one spoken app phrase (see [`app_slot`]).
pub(crate) fn app_slot_text(
    spoken: &str,
    env: &Env<'_>,
    refs: Refs,
) -> Result<(String, Vec<Resolution>), Built> {
    let a = spoken.trim();
    if refs == Refs::FrontAndLast {
        if is_front_ref(a) {
            return match env.ctx.frontmost_app.as_deref() {
                Some(f) if !f.is_empty() => Ok((
                    f.to_string(),
                    vec![Resolution {
                        tier: "ref_front",
                        input: a.to_string(),
                        output: f.to_string(),
                    }],
                )),
                _ => Err(Built::Defer(DeferReason::NeedsContext)),
            };
        }
        if is_last_ref(a) {
            return match &env.ctx.last_target {
                Some(t) if t.kind == TargetKind::App && t.age_s <= LAST_TARGET_WINDOW_S => Ok((
                    t.name.clone(),
                    vec![Resolution {
                        tier: "ref_last",
                        input: a.to_string(),
                        output: t.name.clone(),
                    }],
                )),
                _ => Err(Built::Defer(DeferReason::NeedsContext)),
            };
        }
    }
    if has_reference(a) {
        return Err(Built::Skip);
    }
    let known_phrase = a.split_whitespace().count() >= 2 && env.res.is_app_exactly(a);
    if !valid_app_name(a) && !known_phrase {
        // Speech recognition may split one name around a small word
        // ("spot a fy"): try the words run together, as one name, when the
        // split has three or more words.
        let joined: String = a.split_whitespace().collect();
        let words = a.split_whitespace().count();
        if (3..=5).contains(&words) && valid_app_name(&joined) {
            if let Some((hit, r)) = env.res.app(&joined) {
                return Ok((hit.name, vec![r]));
            }
        }
        return Err(Built::Skip);
    }
    match env.res.app(a) {
        Some((hit, r)) => Ok((hit.name, vec![r])),
        None => Err(Built::Skip),
    }
}

fn app_call(
    tool: &'static str,
    force: bool,
) -> impl Fn(&Captures<'_>, &Env<'_>) -> Built + Send + Sync {
    app_call_refs(tool, force, Refs::None)
}

fn app_call_refs(
    tool: &'static str,
    force: bool,
    refs: Refs,
) -> impl Fn(&Captures<'_>, &Env<'_>) -> Built + Send + Sync {
    move |c, env| match app_slot(c, env, refs) {
        Ok((name, res)) => {
            let args = if force {
                json!({"app": name, "force": true})
            } else {
                json!({"app": name})
            };
            Built::Rich(vec![call(tool, args)], res, None)
        }
        Err(b) => b,
    }
}

fn apps(r: &mut Vec<Rule>) {
    // The Dock's Trash is not an app ("open trash", "open the bin" in the 2026-12-20 demo).
    // Opening it only shows it; emptying stays a confirmed planner action.
    r.push(rule(
        "trash.open",
        1,
        View::Plain,
        r"(?:open|show|show me|go to|bring up)(?: up)? (?:the |my )?(?:trash(?: can| bin| folder)?|bin|recycle bin|recycling bin|rubbish bin|dustbin|dust bin)(?: app| folder)?(?: (?:in|on|from) (?:the |my )?(?:dock|taskbar|task bar|desktop|finder))?",
        |_, env| {
            if env.platform == Platform::MacOs {
                one("file_open", json!({"path": "~/.Trash"}))
            } else {
                // the Windows executor knows this name (exec/win files.rs)
                one("file_open", json!({"path": "recycle bin"}))
            }
        },
    ));
    r.push(rule(
        "app.open",
        1,
        View::Plain,
        r"(?:open|launch|start|run|fire up|bring up|open up)(?: up)? (?:the )?(?P<a>{NAME}(?: browser)?)(?: app| application| program)?(?: first| right away| real quick)?",
        |c, env| {
            // "Helium browser" is Helium, also when no program is called by both words.
            if let Some(n) = c["a"].strip_suffix(" browser").map(str::trim) {
                if !env.res.is_app_exactly(&c["a"]) && env.res.is_app_exactly(n) {
                    if let Ok((name, res)) = app_slot_text(n, env, Refs::None) {
                        return Built::Rich(vec![call("app_open", json!({"app": name}))], res, None);
                    }
                }
            }
            match app_slot(c, env, Refs::None) {
                Ok((name, res)) => Built::Rich(vec![call("app_open", json!({"app": name}))], res, None),
                // Not an app: the site rules take over for a site or address.
                Err(b) => b,
            }
        },
    ));
    r.push(rule(
        "app.quit",
        1,
        View::Plain,
        r"(?:quit|exit|terminate)(?: out of)? (?:the )?(?P<a>{NAME})(?: app| application| program)?",
        app_call_refs("app_quit", false, Refs::FrontAndLast),
    ));
    r.push(rule(
        "app.close_app",
        1,
        View::Plain,
        r"close (?:the )?(?P<a>{NAME}) (?:app|application|program)",
        app_call_refs("app_quit", false, Refs::FrontAndLast),
    ));
    r.push(rule(
        "app.force_quit",
        1,
        View::Plain,
        r"force quit (?:the )?(?P<a>{NAME})(?: app| application| program)?",
        app_call("app_quit", true),
    ));
    r.push(rule(
        "app.hide",
        1,
        View::Plain,
        r"hide (?:the )?(?P<a>{NAME})(?: app| application)?",
        app_call_refs("app_hide", false, Refs::FrontAndLast),
    ));
    r.push(rule(
        "app.focus",
        1,
        View::Plain,
        r"(?:switch to|focus|go to) (?:the )?(?P<a>{NAME}) (?:app|application)",
        app_call_refs("app_focus", false, Refs::FrontAndLast),
    ));
    r.push(rule(
        "app.focus_front",
        1,
        View::Plain,
        r"bring (?:the )?(?P<a>{NAME})(?: app)? to (?:the )?(?:front|foreground)",
        app_call("app_focus", false),
    ));
    r.push(rule("dock.remove", 1, View::Plain,
        r"(?:remove|unpin|delete|take|get rid of|drop) (?:the )?(?P<a>{NAME})(?: app| icon)? (?:from|off|off of|out of) (?:the |my )?(?:dock|taskbar|task bar)",
        app_call("dock_remove", false)));
    r.push(rule("dock.add", 1, View::Plain,
        r"(?:add|pin|put|keep|place) (?:the )?(?P<a>{NAME})(?: app| icon)? (?:to|in|on|into) (?:the |my )?(?:dock|taskbar|task bar)",
        app_call("dock_add", false)));
}

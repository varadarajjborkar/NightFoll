//! Instant commands: scroll, again, zoom, back and forward, find, undo and
//! friends, written for the typed tool surface of NightFoll.
//!
//! The phrase set: scroll with a size, "again" and "a little more"
//! inside a short window, next and previous tab, zoom, back, forward, reload,
//! new tab, find and undo, with the browser-only shortcuts gated on a known
//! browser. Direct tools stay first: reload and new tab
//! already have tools (`browser_reload`, `browser_tab_new`) and keep using
//! them, key chords are only used where no tool exists.

use crate::engine::DeferReason;
use crate::rules::{call, num, one, rule, Built, Env, Rule, View};
use nf_core_types::Platform;
use serde_json::{json, Value};

/// Seconds after which "again" no longer refers to the last action.
const REPEAT_WINDOW_S: u32 = 45;
/// Lines of one scroll step when the user gives no amount (spec convention).
const STEP_LINES: i64 = 5;

fn m(env: &Env<'_>) -> &'static str {
    match env.platform {
        Platform::MacOs => "cmd",
        _ => "ctrl",
    }
}

fn key(chord: String) -> Built {
    one("ui_key", json!({"chord": chord}))
}

/// A key chord that only makes sense in a browser: fires only when one is in
/// front. With no front app known it asks the agent for context; in any other
/// app the phrase is left to the planner.
fn browser_key(env: &Env<'_>, chord: String) -> Built {
    if env.ctx.browser_in_front() {
        key(chord)
    } else if env.ctx.frontmost_app.is_none() {
        Built::Defer(DeferReason::NeedsContext)
    } else {
        Built::Skip
    }
}

fn signed(dir: &str, n: i64) -> Value {
    match dir {
        "up" => json!({"dy": -n}),
        "down" => json!({"dy": n}),
        "left" => json!({"dx": -n}),
        _ => json!({"dx": n}),
    }
}

/// Tools whose last call may be repeated, and the largest delta a repeat keeps.
fn repeatable(name: &str) -> bool {
    matches!(
        name,
        "ui_scroll"
            | "audio_change_volume"
            | "display_change_brightness"
            | "browser_tab_switch"
            | "media_next"
            | "media_previous"
    )
}

fn repeat(env: &Env<'_>, half: bool) -> Built {
    let Some(last) = &env.ctx.last_call else {
        return Built::Defer(DeferReason::NeedsContext);
    };
    if last.age_s > REPEAT_WINDOW_S || !repeatable(&last.call.name) {
        return Built::Defer(DeferReason::NeedsContext);
    }
    let mut args = last.call.arguments.clone();
    if last.call.name == "browser_tab_switch" && args.get("relative").is_none() {
        return Built::Defer(DeferReason::NeedsContext);
    }
    if half && last.call.name == "ui_scroll" {
        for k in ["dx", "dy"] {
            if let Some(v) = args.get(k).and_then(Value::as_i64) {
                let h = (v.abs() / 2).max(1);
                args[k] = json!(v.signum() * h);
            }
        }
    }
    Built::Calls(vec![call(&last.call.name, args)])
}

/// Pixels of one page and of one feed item (a reel, a short) for a scroll with no amount.
const PAGE_PX: i64 = 600;
const ITEM_PX: i64 = 500;

pub(crate) fn instant(r: &mut Vec<Rule>) {
    // Scroll. The default step is 5 lines; "N lines" and "N pixels" are taken as said.
    r.push(rule(
        "scroll.dir",
        0,
        View::Numeric,
        r"(?:scroll|go|move)(?: the)?(?: page| screen| window| it| this| that)?(?: (?:to the|to))? (?P<d>up|down|left|right)(?: (?:a bit|a little bit|a little|a tad|slightly|just a bit|just a little))?",
        |c, _| one("ui_scroll", signed(&c["d"].to_lowercase(), STEP_LINES)),
    ));
    r.push(rule(
        "scroll.dir_page_word",
        0,
        View::Numeric,
        r"scroll (?:the )?(?:page|screen|window) (?P<d>up|down|left|right)(?: (?:a bit|a little))?",
        |c, _| one("ui_scroll", signed(&c["d"].to_lowercase(), STEP_LINES)),
    ));
    // No direction: one page down, in the window in front (the demo asked "scroll for me").
    r.push(rule(
        "scroll.default",
        0,
        View::Numeric,
        r"scroll(?: (?:the|a))?(?: (?:instagram|youtube|facebook|twitter|tiktok|web))?(?: (?:page|screen|window|feed|it|this|that|reels?|videos?|shorts?|posts?|stories|story))?(?: for me)?(?: (?:now|please|a little|a bit))?",
        |_, _| one("ui_scroll", json!({"dy": PAGE_PX})),
    ));
    // The next or previous item of a feed: one wheel step of a reel, video, short or post.
    r.push(rule(
        "scroll.next_item",
        0,
        View::Numeric,
        r"(?:(?:go|scroll|swipe|skip|move)(?: down| up)?(?: to)? )?(?:the )?(?P<w>next|previous|last|prior) (?:reel|video|short|post|story|clip|photo|one)",
        |c, _| {
            let back = matches!(c["w"].to_lowercase().as_str(), "previous" | "last" | "prior");
            one("ui_scroll", json!({"dy": if back { -ITEM_PX } else { ITEM_PX }}))
        },
    ));
    r.push(rule(
        "scroll.amount",
        0,
        View::Numeric,
        r"scroll (?:the )?(?:page )?(?:to the )?(?P<d>up|down|left|right)(?: by)? {N} (?P<u>lines?|pixels?|px|notches?)",
        |c, _| {
            let Some(n) = num(c) else {
                return Built::Skip;
            };
            let unit = c["u"].to_lowercase();
            let amount = if unit.starts_with('l') || unit.starts_with('n') {
                if !(1..=49).contains(&n) {
                    return Built::Defer(DeferReason::OutOfRange);
                }
                n
            } else if (50..=5000).contains(&n) {
                n
            } else {
                return Built::Defer(DeferReason::OutOfRange);
            };
            one("ui_scroll", signed(&c["d"].to_lowercase(), amount))
        },
    ));
    r.push(rule(
        "scroll.page_key",
        0,
        View::Numeric,
        r"(?:page (?P<d>up|down)|scroll (?P<d2>up|down) (?:a|one) (?:full )?(?:page|screen))",
        |c, _| {
            let d = c
                .name("d")
                .or_else(|| c.name("d2"))
                .map(|x| x.as_str().to_lowercase());
            match d.as_deref() {
                Some("up") => key("pageup".into()),
                Some("down") => key("pagedown".into()),
                _ => Built::Skip,
            }
        },
    ));
    // Again and "a little more".
    r.push(rule(
        "repeat.again",
        0,
        View::Plain,
        r"(?:do (?:that|it|this) )?(?:again|once more|one more time|keep going|keep scrolling|scroll more|more)",
        |_, e| repeat(e, false),
    ));
    r.push(rule(
        "repeat.little_more",
        0,
        View::Numeric,
        r"(?:a )?(?:little|tiny|bit|little bit|tiny bit) more",
        |_, e| repeat(e, true),
    ));
    // Zoom.
    r.push(rule(
        "zoom.dir",
        0,
        View::Numeric,
        r"zoom (?P<d>in|out)(?: a bit| a little)?",
        |c, e| {
            let k = if c["d"].eq_ignore_ascii_case("in") {
                "="
            } else {
                "-"
            };
            key(format!("{}+{k}", m(e)))
        },
    ));
    // Browser-only shortcuts.
    r.push(rule(
        "key.back",
        0,
        View::Numeric,
        r"(?:go )?back(?: a page| one page)?|go back to the previous page",
        |_, e| {
            let chord = if e.platform == Platform::MacOs {
                "cmd+[".to_string()
            } else {
                "alt+left".to_string()
            };
            browser_key(e, chord)
        },
    ));
    r.push(rule(
        "key.forward",
        0,
        View::Numeric,
        r"go forward(?: a page| one page)?",
        |_, e| {
            let chord = if e.platform == Platform::MacOs {
                "cmd+]".to_string()
            } else {
                "alt+right".to_string()
            };
            browser_key(e, chord)
        },
    ));
    r.push(rule(
        "key.find",
        0,
        View::Numeric,
        r"find|find (?:on|in) (?:this |the )?page|(?:open|show) (?:the )?find(?: bar)?|search (?:on )?(?:this|the) page",
        |_, e| browser_key(e, format!("{}+f", m(e))),
    ));
    r.push(rule(
        "key.reopen_tab",
        0,
        View::Numeric,
        r"(?:re ?open|restore|bring back) (?:the |my )?(?:last |recently )?closed tab",
        |_, e| browser_key(e, format!("{}+shift+t", m(e))),
    ));
    // Editing keys, global.
    r.push(rule(
        "key.undo",
        0,
        View::Numeric,
        r"undo(?: (?:that|it|this))?",
        |_, e| key(format!("{}+z", m(e))),
    ));
    r.push(rule(
        "key.redo",
        0,
        View::Numeric,
        r"redo(?: (?:that|it|this))?",
        |_, e| key(format!("{}+shift+z", m(e))),
    ));
    r.push(rule(
        "key.copy",
        0,
        View::Numeric,
        r"copy (?:this|that|it|the selection)",
        |_, e| key(format!("{}+c", m(e))),
    ));
    r.push(rule(
        "key.cut",
        0,
        View::Numeric,
        r"cut (?:this|that|it|the selection)",
        |_, e| key(format!("{}+x", m(e))),
    ));
    r.push(rule(
        "key.paste",
        0,
        View::Numeric,
        r"paste(?: (?:it|that|this|the clipboard))?(?: here)?",
        |_, e| key(format!("{}+v", m(e))),
    ));
    r.push(rule(
        "key.select_all",
        0,
        View::Numeric,
        r"select all",
        |_, e| key(format!("{}+a", m(e))),
    ));
    r.push(rule(
        "key.new_window",
        0,
        View::Numeric,
        r"(?:open |create |make )?(?:a )?new window",
        |_, e| key(format!("{}+n", m(e))),
    ));
    // Plain keys by name.
    r.push(rule(
        "key.named",
        0,
        View::Numeric,
        r"(?:press|hit|tap) (?:the )?(?P<k>escape|esc|space bar|spacebar|space|enter|return|tab|up arrow|down arrow|left arrow|right arrow|page up|page down|home|end)(?: key| button)?",
        |c, _| {
            let k = match c["k"].to_lowercase().as_str() {
                "escape" | "esc" => "esc",
                "space bar" | "spacebar" | "space" => "space",
                "enter" | "return" => "enter",
                "tab" => "tab",
                "up arrow" => "up",
                "down arrow" => "down",
                "left arrow" => "left",
                "right arrow" => "right",
                "page up" => "pageup",
                "page down" => "pagedown",
                "home" => "home",
                "end" => "end",
                _ => return Built::Skip,
            };
            key(k.into())
        },
    ));
}

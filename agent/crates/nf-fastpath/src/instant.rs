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
use nf_core_types::{Platform, ToolCall};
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

/// The chord that reopens the tab closed last.
fn reopen_chord(env: &Env<'_>) -> String {
    format!("{}+shift+t", m(env))
}

/// Whether a call closed a tab or reopened one (an "undo" after it continues that history).
fn closes_tab(c: &nf_core_types::ToolCall) -> bool {
    match c.name.as_str() {
        "browser_tab_close" => true,
        "ui_key" => c
            .arguments
            .get("chord")
            .and_then(Value::as_str)
            .is_some_and(|k| {
                matches!(
                    k.to_lowercase().as_str(),
                    "cmd+w" | "ctrl+w" | "cmd+shift+t" | "ctrl+shift+t"
                )
            }),
        _ => false,
    }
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

/// Pixels of one line (wheel notch) on the desktop executors; the scroll tool reads a magnitude
/// under 50 as lines and 50 or more as pixels.
const LINE_PX: i64 = 40;
const SCROLL_MAX_PX: i64 = 5000;

/// A scroll amount scaled by `f` without the unit flipping under it: lines stay lines until they
/// reach 50 (then they are pixels at 40 per line), pixels stay pixels until they fall under 50
/// (then they are lines). So "twice" is always more than "once" (dy 5 lines and dy -50 pixels used
/// to differ by 4x in the wrong direction).
pub(crate) fn scale_scroll_amount(v: i64, f: f64) -> i64 {
    let sign = v.signum();
    let a = v.abs();
    let scaled = (a as f64 * f).floor() as i64;
    let out = if a < 50 {
        if scaled >= 50 {
            (scaled * LINE_PX).min(SCROLL_MAX_PX)
        } else {
            scaled.max(1)
        }
    } else if scaled >= 50 {
        scaled.min(SCROLL_MAX_PX)
    } else {
        (scaled as f64 / LINE_PX as f64).round().max(1.0) as i64
    };
    sign * out
}

/// The last scroll again, its amount scaled by `f` (1.0 = as it was).
fn scaled_scroll(last: &ToolCall, f: f64) -> Built {
    let mut args = last.arguments.clone();
    for k in ["dx", "dy"] {
        if let Some(v) = args.get(k).and_then(Value::as_i64) {
            args[k] = json!(scale_scroll_amount(v, f));
        }
    }
    Built::Calls(vec![call(&last.name, args)])
}

fn repeat(env: &Env<'_>, half: bool) -> Built {
    let Some(last) = &env.ctx.last_call else {
        return Built::Defer(DeferReason::NeedsContext);
    };
    if last.age_s > REPEAT_WINDOW_S || !repeatable(&last.call.name) {
        return Built::Defer(DeferReason::NeedsContext);
    }
    let args = last.call.arguments.clone();
    if last.call.name == "browser_tab_switch" && args.get("relative").is_none() {
        return Built::Defer(DeferReason::NeedsContext);
    }
    if last.call.name == "ui_scroll" {
        return scaled_scroll(&last.call, if half { 0.5 } else { 1.0 });
    }
    Built::Calls(vec![call(&last.call.name, args)])
}

/// "Twice as fast", "ten times your speed", "scroll faster", "half the speed": the last scroll,
/// scaled. Anything else that was last done is not a scroll speed: left to the planner.
fn speed(env: &Env<'_>, factor: f64) -> Built {
    let Some(last) = &env.ctx.last_call else {
        return Built::Skip;
    };
    if last.call.name != "ui_scroll" {
        return Built::Skip;
    }
    if last.age_s > REPEAT_WINDOW_S {
        return Built::Defer(DeferReason::NeedsContext);
    }
    scaled_scroll(&last.call, factor)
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
    // Scroll speed: scales the last scroll ("two x your speed", "ten times your speed", "faster").
    r.push(rule(
        "scroll.speed_times",
        0,
        View::Numeric,
        r"(?:(?:please )?(?:scroll|go|move)(?: it)? )?(?:at |with |by )?{N} ?(?:x|times|time)(?: (?:your|the|its|this|that))?(?: (?:speed|faster|quicker|as fast|as much|more|bigger|longer|further))",
        |c, e| match num(c) {
            Some(n) if (2..=50).contains(&n) => speed(e, n as f64),
            _ => Built::Skip,
        },
    ));
    r.push(rule(
        "scroll.speed_word",
        0,
        View::Numeric,
        r"(?:(?:please )?(?:scroll|go|move)(?: it)? )?(?:(?P<up>twice|double|triple)(?: the)?(?: speed| as fast| as much| as far)?|(?:(?:a bit |a little |much |way |even |a lot )?(?P<fast>faster|quicker))|(?:(?:a bit |a little |much |way |even |a lot )?(?P<slow>slower))|(?:half(?: the)?(?: speed| as fast| as much| as far)?)|(?:even|much|a lot|way) more)",
        |c, e| {
            let t = c[0].to_lowercase();
            let f = if t.contains("triple") {
                3.0
            } else if t.contains("twice") || t.contains("double") || c.name("fast").is_some() {
                2.0
            } else if c.name("slow").is_some() || t.contains("half") {
                0.5
            } else {
                2.0
            };
            speed(e, f)
        },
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
        r"(?:go )?back(?: a page| one page)?|(?:(?:go|get|take (?:me|us)|bring (?:me|us)) back|return)(?: to (?:the |that |my )?(?:(?:previous|last|search|earlier|old|other|results?|images?|main) )*(?:page|results?|site|images?|list|search|one))?|(?:open |show )?(?:the )?previous page",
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
    // A closed tab or window back: "undo that last tab", "reopen the tab I closed", "undo closing
    // the tab". The undo key of a text field would do nothing for a tab, so these never press it.
    r.push(rule(
        "key.reopen_tab",
        0,
        View::Numeric,
        r"(?:(?:re ?open|restore|bring back|get back|open|undo) (?:the |my |that |this )?(?:last |recently |previous |recent )?(?:closed )?(?:tab|window|page)(?: (?:that |which )?i (?:just |had )?(?:closed|shut))?(?: close| closing)?|(?:re ?open|restore|bring back|get back) (?:the |my |that |this )?(?:last |recently |previous )?closed (?:tab|window|page)|undo (?:closing|the closing of|the close of|that close of|the close|that closing) (?:the |that |my )?(?:last |previous |recent )?(?:tab|window|page)?)",
        |_, e| browser_key(e, reopen_chord(e)),
    ));
    r.push(rule(
        "key.reopen_tab_back",
        0,
        View::Numeric,
        r"(?:get|bring|put) (?:the |that |my |this )?(?:last |closed |previous |recent )?(?:closed )?(?:tab|window|page) back",
        |_, e| browser_key(e, reopen_chord(e)),
    ));
    // Several at once: "undo both tabs", "reopen the last two tabs".
    r.push(rule(
        "key.reopen_tabs",
        0,
        View::Numeric,
        r"(?:undo|re ?open|restore|bring back|get back) (?:the |my |those |these )?(?:last |previous |recent |recently closed )?(?:both|(?P<n>2|3|two|three)) (?:closed )?(?:tabs|windows|pages)",
        |c, e| {
            let n = match c.name("n").map(|x| x.as_str().to_lowercase()).as_deref() {
                Some("3" | "three") => 3,
                _ => 2,
            };
            if !e.ctx.browser_in_front() {
                return if e.ctx.frontmost_app.is_none() {
                    Built::Defer(DeferReason::NeedsContext)
                } else {
                    Built::Skip
                };
            }
            Built::Calls(
                (0..n)
                    .map(|_| call("ui_key", json!({"chord": reopen_chord(e)})))
                    .collect(),
            )
        },
    ));
    // Editing keys, global. A bare "undo" right after a tab was closed reopens the tab; in an
    // editor it is the undo key. Never both.
    r.push(rule(
        "key.undo",
        0,
        View::Numeric,
        r"undo(?: (?:that|it|this))?(?: (?:again|once more|(?:one|1) more(?: time)?|twice|2 times|two times))?",
        |c, e| {
            let said = c.get(0).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
            let times = if said.ends_with("twice") || said.ends_with("2 times") || said.ends_with("two times") {
                2
            } else {
                1
            };
            let after_close = e.ctx.last_call.as_ref().is_some_and(|l| {
                l.age_s <= 120 && closes_tab(&l.call) && e.ctx.browser_in_front()
            });
            let chord = if after_close {
                reopen_chord(e)
            } else {
                format!("{}+z", m(e))
            };
            Built::Calls(
                (0..times)
                    .map(|_| call("ui_key", json!({"chord": chord.clone()})))
                    .collect(),
            )
        },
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

#[cfg(test)]
mod tests {
    use super::scale_scroll_amount as sc;

    #[test]
    fn scaling_a_scroll_never_flips_its_unit_the_wrong_way() {
        // lines stay lines, become pixels (40 per line) once they would reach 50
        assert_eq!(sc(5, 2.0), 10);
        assert_eq!(sc(5, 10.0), 2000);
        assert_eq!(sc(-5, 10.0), -2000);
        assert_eq!(sc(20, 3.0), 2400);
        // pixels stay pixels, become lines when they would fall under 50
        assert_eq!(sc(400, 0.5), 200);
        assert_eq!(sc(60, 0.5), 1);
        // halving lines keeps lines, never below one
        assert_eq!(sc(5, 0.5), 2);
        assert_eq!(sc(1, 0.5), 1);
        // a larger factor is never less distance: lines-to-pixels at 40 per line
        let px = |v: i64| if v.abs() < 50 { v.abs() * 40 } else { v.abs() };
        for v in [1, 3, 5, 12, 49, 50, 80, 400, 1500] {
            for (f, g) in [(1.0, 2.0), (2.0, 10.0), (0.5, 1.0)] {
                assert!(px(sc(v, g)) >= px(sc(v, f)), "{v} {f} {g}");
            }
        }
        assert_eq!(sc(3000, 10.0), 5000);
    }
}

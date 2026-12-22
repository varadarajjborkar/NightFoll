//! A planner action with a risky effect must be asked for.
//!
//! The 15:01 demo of 2026-12-21 turned remarks into actions: a long comment on audio quality ended
//! "That is not what I would like." and the planner muted the sound. The first guard against that
//! refused too much: "A scroll such that we pass two more posts", "Pre scroll down" and "as in use
//! backspace" were refused although the user plainly asked. So the guard is narrow now. It looks
//! only at effects that are hard to take back:
//!
//! - system toggles, audio and display settings, lock and sleep,
//! - screenshots,
//! - destructive keys (cmd+delete and its relatives) and anything that sends or posts.
//!
//! Ordinary navigation is never refused here: scroll, focus, ui_key navigation, typing into a
//! field, backspace in a text field, tab and window actions. A risky effect counts as asked when
//! the current utterance or the one right before it holds a request that names it, in any
//! wording (verb families and stems, not phrases). A refusal is reported plainly by the caller.

use nf_core_types::ToolCall;
use serde_json::Value;

/// Words of a request that name the effect of a call; matched as whole words, or as stems of four
/// letters and up ("silen" matches "silence", "silent").
fn hit(words: &[String], stems: &[&str]) -> bool {
    words.iter().any(|w| {
        stems
            .iter()
            .any(|s| w == s || (s.chars().count() >= 4 && w.starts_with(s)))
    })
}

fn words_of(sentence: &str) -> Vec<String> {
    sentence
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '+' || c == '%'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The stems of words that license `call`, or `None` for a call this check does not look at.
fn licence_words(call: &ToolCall) -> Option<Vec<String>> {
    let arg = |k: &str| {
        call.arguments
            .get(k)
            .and_then(Value::as_str)
            .map(str::to_lowercase)
    };
    let v = |ws: &[&str]| Some(ws.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    match call.name.as_str() {
        "audio_mute" => v(&[
            "mute", "unmute", "silen", "quiet", "sound", "audio", "volume", "speaker", "shush",
            "hush", "noise",
        ]),
        "audio_set_volume" | "audio_change_volume" => v(&[
            "volume", "loud", "quiet", "soft", "sound", "audio", "mute", "up", "down", "higher",
            "lower", "raise", "increase", "decrease", "reduce", "max", "half", "percent", "%",
            "turn", "crank", "boost", "bump",
        ]),
        "audio_set_output_device" => v(&[
            "output",
            "speaker",
            "headphone",
            "airpod",
            "earphone",
            "earbud",
            "bud",
            "device",
            "audio",
            "sound",
            "bluetooth",
            "switch",
            "route",
            "play",
        ]),
        "display_set_brightness" | "display_change_brightness" => v(&[
            "bright",
            "dim",
            "dark",
            "light",
            "screen",
            "display",
            "backlight",
            "night",
            "up",
            "down",
            "higher",
            "lower",
            "percent",
            "%",
        ]),
        "display_set_dark_mode" => v(&["dark", "light", "mode", "appearance", "theme", "night"]),
        "display_set_night_light" => v(&["night", "warm", "yellow", "blue", "shift", "light"]),
        "system_toggle" => {
            // The toggle's own name has to be spoken ("wifi", "bluetooth", "do not disturb"):
            // "turn it off" names nothing.
            let mut named: Vec<String> = Vec::new();
            for k in ["name", "toggle", "setting", "feature"] {
                if let Some(s) = arg(k) {
                    named.extend(words_of(&s).into_iter().filter(|x| x.chars().count() >= 3));
                }
            }
            if named.is_empty() {
                v(&["toggle", "switch", "turn", "enable", "disable"])
            } else {
                Some(named)
            }
        }
        "system_lock" => v(&["lock", "secure", "away", "leave", "login"]),
        "system_sleep" => v(&["sleep", "suspend", "nap", "hibernate", "standby", "rest"]),
        "system_screenshot" => v(&[
            "screenshot",
            "capture",
            "snap",
            "screen",
            "picture",
            "photo",
            "shot",
        ]),
        "ui_key" => {
            let chord = arg("chord").or_else(|| arg("key"))?;
            if is_delete_chord(&chord) {
                // The deletion check is its own (see `names_deletion`); no stems stand for it.
                Some(Vec::new())
            } else if is_send_chord(&chord) {
                v(&[
                    "send", "sent", "submit", "post", "reply", "tweet", "share", "publish",
                    "message", "text", "enter", "confirm", "deliver", "email", "mail",
                ])
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Whether `call` is one of the calls this check looks at.
#[cfg(test)]
pub(crate) fn is_checked(call: &ToolCall) -> bool {
    licence_words(call).is_some()
}

/// Clauses of the utterance.
fn clauses(text: &str) -> Vec<&str> {
    text.split(['.', '?', '!', ';', ',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Words that are a request by themselves when they open a clause ("quiet down", "be quiet",
/// "louder please", "brighter"): effect words that the gate's verb list does not hold.
const EFFECT_IMPERATIVES: &[&str] = &[
    "quiet", "quieter", "quieten", "hush", "shush", "louder", "softer", "brighter", "dimmer",
    "darker", "lighter", "mute", "unmute", "page", "down", "up", "trash", "bin", "delete",
    "remove", "erase", "empty", "discard", "wipe",
];

/// Whether one clause asks for something: it has the shape of a request (an imperative, a polite
/// request, a stated wish), or it opens on a word that is itself the effect asked for.
fn is_request(clause_words: &[String]) -> bool {
    if nf_chains::gate::action_verb(clause_words).is_some() {
        return true;
    }
    let mut ws = clause_words;
    while ws.first().is_some_and(|w| {
        matches!(
            w.as_str(),
            "please"
                | "okay"
                | "ok"
                | "uh"
                | "um"
                | "so"
                | "now"
                | "just"
                | "be"
                | "get"
                | "stay"
                | "keep"
                | "and"
                | "also"
                | "then"
        )
    }) {
        ws = &ws[1..];
    }
    ws.first()
        .is_some_and(|w| EFFECT_IMPERATIVES.contains(&w.as_str()))
}

/// A destructive key: delete or backspace held with the command key (cmd+delete moves the
/// selection to the Bin in Finder), or with ctrl+shift or shift alone (Windows: clear data,
/// permanent delete). Plain delete, backspace and option+delete (a word) edit text and are not.
fn is_delete_chord(chord: &str) -> bool {
    let c = chord.to_lowercase().replace(' ', "");
    let parts: Vec<&str> = c.split('+').collect();
    let key = parts.last().copied().unwrap_or("");
    if !matches!(key, "delete" | "backspace" | "forwarddelete" | "del") {
        return false;
    }
    parts[..parts.len() - 1]
        .iter()
        .any(|m| matches!(*m, "cmd" | "command" | "meta" | "super" | "shift"))
}

/// A key that sends: enter with the command or control key (the plain enter has its own guard).
fn is_send_chord(chord: &str) -> bool {
    let c = chord.to_lowercase().replace(' ', "");
    let parts: Vec<&str> = c.split('+').collect();
    matches!(parts.last().copied(), Some("enter" | "return"))
        && parts[..parts.len() - 1]
            .iter()
            .any(|m| matches!(*m, "cmd" | "command" | "ctrl" | "control"))
}

/// Verb stems of deleting something: delete, remove, erase, empty, discard, wipe, "get rid".
const DELETE_STEMS: &[&str] = &[
    "delet", "remov", "eras", "empty", "emptied", "discard", "wipe",
];
/// Verbs that move something to the Bin when "trash" or "bin" follows them.
const MOVE_VERBS: &[&str] = &[
    "move", "put", "send", "throw", "toss", "drag", "drop", "chuck",
];
/// What may stand right before a word that is then a verb ("please trash it", "and trash it").
const BEFORE_VERB: &[&str] = &[
    "please", "just", "to", "and", "then", "you", "i", "we", "can", "could", "would", "will",
    "now", "also", "go", "ahead", "kindly", "uh", "um", "okay", "ok", "so",
];

/// Whether the clause asks for something to be deleted: a delete verb, or "trash"/"bin" used as a
/// verb ("trash it") or as the place something is moved to ("move it to the trash"), never as the
/// thing to open or close ("close trash", "open the bin").
fn names_deletion(ws: &[String]) -> bool {
    if ws
        .iter()
        .any(|w| DELETE_STEMS.iter().any(|s| w.starts_with(s)))
    {
        return true;
    }
    if ws.windows(2).any(|p| p[0] == "get" && p[1] == "rid") {
        return true;
    }
    let moved = ws.iter().any(|w| MOVE_VERBS.contains(&w.as_str()));
    ws.iter().enumerate().any(|(i, w)| {
        matches!(w.as_str(), "trash" | "bin" | "trashed" | "binned")
            && (moved
                || i == 0
                || ws
                    .get(i.wrapping_sub(1))
                    .is_some_and(|p| BEFORE_VERB.contains(&p.as_str())))
    })
}

/// Whether any request clause of `text` satisfies `named`.
fn asked(text: &str, named: &dyn Fn(&[String]) -> bool) -> bool {
    clauses(text).iter().any(|c| {
        let ws = words_of(c);
        is_request(&ws) && named(&ws)
    })
}

/// Whether something is to be written, sent or filled in.
pub(crate) fn asks_to_write(request: &str) -> bool {
    const WRITES: &[&str] = &[
        "type", "typing", "writ", "say", "tell", "text", "send", "messag", "reply", "repli",
        "answer", "enter", "fill", "put", "add", "post", "comment", "email", "mail", "ask",
        "draft", "paste", "insert", "wish", "thank", "invite", "remind", "let", "ping", "respond",
        "inform",
    ];
    hit(&words_of(request), WRITES)
}

/// Whether `text` may go into a box where one writes to people. Somebody has to be written to, or
/// the text was said as it is: "make a demo and provide it to me" tells nobody anything.
pub(crate) fn writes_to_someone(request: &str, text: &str) -> bool {
    let w = words_of(request);
    let t = words_of(text);
    asks_to_write(request) || w.windows(t.len().max(1)).any(|p| p == t.as_slice())
}

/// Why `call` is not licensed by `request` (the current utterance) or `previous` (the one right
/// before it), or `None` when it is. A call this check does not look at is always licensed.
pub(crate) fn unlicensed(
    request: &str,
    previous: Option<&str>,
    call: &ToolCall,
) -> Option<&'static str> {
    let stems = licence_words(call)?;
    let ok = if stems.is_empty() {
        let f = |ws: &[String]| names_deletion(ws);
        asked(request, &f) || previous.is_some_and(|p| asked(p, &f))
    } else {
        let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
        // A request clause that holds a word of the effect. A word of the effect inside a story
        // ("when I play sound it feels compromised") licenses nothing.
        let f = |ws: &[String]| hit(ws, &stems);
        asked(request, &f) || previous.is_some_and(|p| asked(p, &f))
    };
    (!ok).then_some("not asked for in this utterance")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, args: Value) -> ToolCall {
        ToolCall::new(name, args)
    }

    fn mute() -> ToolCall {
        call("audio_mute", json!({"muted": true}))
    }

    fn key(chord: &str) -> ToolCall {
        call("ui_key", json!({"chord": chord}))
    }

    #[test]
    fn a_remark_about_audio_does_not_mute() {
        let ramble = "Uh also the audio stream uh while considering the uh input stream it's like uh when uh when I play um sound properly normally it it goes into my head. Sorry, it goes into my uh sound system directly and it it plays really well. But when uh the sound system and mic are open, the sound feels compromised. That is not what I would like.";
        assert!(unlicensed(ramble, None, &mute()).is_some());
        assert!(unlicensed("That is not what I would like.", None, &mute()).is_some());
        assert!(unlicensed("The sound is a bit loud right now.", None, &mute()).is_some());
    }

    #[test]
    fn nobody_is_written_to_unasked() {
        let said = "No, I'm asking you clearly just to make a just plan a demo and provide it to me so that I can just see how do you function.";
        assert!(!writes_to_someone(said, "this is a demo"));
        assert!(writes_to_someone(
            "Tell Asha this is a demo",
            "this is a demo"
        ));
        assert!(!asks_to_write("Replace flows to get them."));
        assert!(writes_to_someone("reply I am late", "late"));
        assert!(writes_to_someone("uh happy birthday", "happy birthday"));
        assert!(writes_to_someone("let him know I'm late", "I'm late"));
    }

    #[test]
    fn a_request_that_names_the_effect_licenses_it_in_any_wording() {
        for t in [
            "Mute the sound.",
            "Could you please mute it?",
            "uh turn the sound off",
            "Okay, be quiet for a minute.",
            "Silence the speakers please",
            "I'd like to mute my Mac",
        ] {
            assert!(unlicensed(t, None, &mute()).is_none(), "{t}");
        }
        let up = call("audio_change_volume", json!({"delta": 10}));
        assert!(unlicensed("Turn the volume up a bit", None, &up).is_none());
        assert!(unlicensed("make it louder", None, &up).is_none());
        assert!(unlicensed("The volume was fine.", None, &up).is_some());
    }

    #[test]
    fn the_previous_utterance_counts_when_this_one_only_continues_it() {
        let up = call("audio_change_volume", json!({"delta": 10}));
        // "more" alone names nothing; after a volume request it continues it
        assert!(unlicensed("a bit more", None, &up).is_some());
        assert!(unlicensed("a bit more", Some("turn the volume up"), &up).is_none());
        // a previous remark licenses nothing
        assert!(unlicensed("a bit more", Some("the volume was fine"), &up).is_some());
        let shot = call("system_screenshot", json!({}));
        assert!(unlicensed("do that again", Some("take a screenshot"), &shot).is_none());
    }

    #[test]
    fn navigation_is_never_refused() {
        // the user's own words from the demo, and others: a scroll, keys of navigation, typing
        let scroll = call("ui_scroll", json!({"dy": 10}));
        let down = key("cmd+down");
        let back = key("backspace");
        let tab = key("tab");
        let esc = key("escape");
        let type_ = call("ui_type", json!({"text": "hello"}));
        for t in [
            "A scroll such that we just pass by two more posts.",
            "Pre scroll down.",
            "as in use backspace to completely delete it.",
            "okay",
            "I'm out of here, will be back.",
            "could you please open uh Kaggle quick",
        ] {
            for c in [&scroll, &down, &back, &tab, &esc, &type_] {
                assert!(unlicensed(t, None, c).is_none(), "{t} {c:?}");
            }
        }
        // also the keys of another app's editing
        for chord in [
            "cmd+c",
            "cmd+v",
            "cmd+z",
            "cmd+s",
            "alt+backspace",
            "option+delete",
        ] {
            assert!(unlicensed("hello", None, &key(chord)).is_none(), "{chord}");
        }
    }

    #[test]
    fn a_destructive_key_needs_a_delete_verb() {
        for chord in [
            "cmd+delete",
            "cmd+shift+delete",
            "cmd+option+delete",
            "command+backspace",
        ] {
            let k = key(chord);
            for t in [
                "Please close trash",
                "close the trash window",
                "open trash",
                "close Downloads",
                "show me the bin",
                "go to the trash",
                "okay",
            ] {
                assert!(unlicensed(t, None, &k).is_some(), "{chord}: {t}");
            }
            for t in [
                "delete that file",
                "please remove the selected folder",
                "empty the trash",
                "trash it",
                "move it to the trash",
                "uh get rid of this document",
                "erase the file",
            ] {
                assert!(unlicensed(t, None, &k).is_none(), "{chord}: {t}");
            }
            // the previous utterance names it ("do it" after "delete that file")
            assert!(unlicensed("yes go ahead", Some("delete that file"), &k).is_none());
        }
        assert!(unlicensed("send it", None, &key("cmd+enter")).is_none());
        assert!(unlicensed("open the trash", None, &key("cmd+enter")).is_some());
        // windows chords
        assert!(unlicensed("close the page", None, &key("shift+delete")).is_some());
        assert!(unlicensed("delete the file", None, &key("shift+delete")).is_none());
    }

    #[test]
    fn a_toggle_must_be_named() {
        let wifi = call("system_toggle", json!({"name": "wifi", "state": "off"}));
        assert!(unlicensed("turn off the wifi", None, &wifi).is_none());
        assert!(unlicensed("Turn it off.", None, &wifi).is_some());
        assert!(unlicensed("the wifi is slow today", None, &wifi).is_some());
        let bt = call("system_toggle", json!({"name": "bluetooth", "state": "on"}));
        assert!(unlicensed("switch bluetooth on", None, &bt).is_none());
        assert!(unlicensed("switch wifi on", None, &bt).is_some());
    }

    #[test]
    fn a_screenshot_is_asked_for() {
        let shot = call("system_screenshot", json!({}));
        assert!(unlicensed("take a screenshot", None, &shot).is_none());
        assert!(unlicensed("capture the screen please", None, &shot).is_none());
        assert!(unlicensed("I was thinking about the screen", None, &shot).is_some());
        assert!(unlicensed("okay thanks", None, &shot).is_some());
    }

    #[test]
    fn other_calls_are_not_checked() {
        for c in [
            call("app_open", json!({"app": "Notes"})),
            call("ui_click", json!({"ref": "e1"})),
            call("browser_tab_close", json!({})),
            call("window_close", json!({})),
            call("ui_scroll", json!({"dy": 5})),
        ] {
            assert!(!is_checked(&c));
            assert!(unlicensed("anything", None, &c).is_none());
        }
    }
}

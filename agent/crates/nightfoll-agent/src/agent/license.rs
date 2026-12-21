//! A planner action must be licensed by the current utterance.
//!
//! The 15:01 demo of 2026-12-21 turned remarks into actions: a long comment on audio quality ended
//! "That is not what I would like." and the planner muted the sound; vague sentences pressed
//! cmd+c and cmd+down ("could you please open uh Kaggle quick" scrolled to the bottom). A model
//! that guesses must not change the machine. Before a planner call that changes system state or
//! sends a key or a scroll runs, the utterance has to carry a request for that kind of effect: a
//! sentence that is itself a command and holds a word of the effect (mute, volume, copy, scroll,
//! brightness, a toggle's own name ...). Otherwise nothing runs.
//!
//! It is a feature check on the effect of the tool, not a list of phrases: the words come from what
//! the tool does (a key chord's meaning, a toggle's own name), and any sentence phrased any way
//! passes when it is a command that names the effect.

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

/// Words that say a key is meant ("press", "shortcut", a modifier).
const KEY_TALK: &[&str] = &[
    "press", "push", "hit", "key", "keys", "keyboard", "shortcut", "chord", "hotkey", "cmd",
    "command", "ctrl", "control", "option", "alt", "shift", "fn",
];

/// What a key of a chord stands for, in words a speaker uses for the effect.
fn key_meaning(key: &str) -> &'static [&'static str] {
    match key {
        "c" => &["copy", "copied", "copying"],
        "v" => &["paste", "pasting", "pasted"],
        "x" => &["cut", "cutting"],
        "z" => &["undo", "redo", "revert", "back"],
        "y" => &["redo", "undo"],
        "a" => &["select", "all", "everything"],
        "s" => &["save", "saving"],
        "f" => &["find", "search", "look"],
        "g" => &["find", "next", "search"],
        "p" => &["print", "printing"],
        "n" => &["new", "create", "fresh"],
        "t" => &["new", "tab", "open"],
        "o" => &["open"],
        "w" => &["close", "closing", "shut", "tab", "window"],
        "q" => &["quit", "exit"],
        "r" => &["reload", "refresh", "reloading", "refreshing"],
        "l" => &["address", "location", "url", "bar", "link"],
        "d" => &["bookmark", "bookmarks"],
        "b" => &["bold"],
        "i" => &["italic", "italics"],
        "u" => &["underline"],
        "h" => &["hide", "history"],
        "m" => &["minimize", "minimise"],
        "k" => &["link", "hyperlink"],
        "e" => &["search", "find", "selection"],
        "," => &["settings", "preferences"],
        "+" | "=" | "plus" => &["zoom", "bigger", "larger", "magnify", "increase", "enlarge"],
        "-" | "minus" => &["zoom", "smaller", "shrink", "decrease", "reduce"],
        "0" => &["zoom", "reset", "actual"],
        "down" | "pagedown" | "page_down" => &[
            "down", "scroll", "bottom", "end", "page", "lower", "below", "next", "further", "more",
        ],
        "up" | "pageup" | "page_up" => &[
            "up",
            "scroll",
            "top",
            "start",
            "beginning",
            "page",
            "previous",
            "above",
            "back",
        ],
        "left" => &[
            "left",
            "back",
            "previous",
            "word",
            "start",
            "beginning",
            "scroll",
        ],
        "right" => &["right", "forward", "next", "word", "end", "scroll"],
        "home" => &["home", "start", "top", "beginning"],
        "end" => &["end", "bottom", "last", "finish"],
        "space" | "spacebar" => &["space", "play", "pause", "page", "scroll", "toggle"],
        "tab" => &["tab", "switch", "next", "field", "app", "cycle"],
        "escape" | "esc" => &[
            "escape", "cancel", "dismiss", "close", "exit", "leave", "stop", "abort",
        ],
        "delete" | "backspace" | "forwarddelete" => &[
            "delete",
            "remove",
            "erase",
            "clear",
            "backspace",
            "trash",
            "discard",
        ],
        "enter" | "return" => &[
            "enter", "return", "submit", "send", "confirm", "accept", "ok", "okay", "yes", "go",
            "search", "run", "post", "done", "continue", "open",
        ],
        _ => &[],
    }
}

/// The key of a chord that is not a modifier ("cmd+shift+z" is "z").
fn base_key(chord: &str) -> String {
    let c = chord.to_lowercase().replace(' ', "");
    c.rsplit('+')
        .next()
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "+".to_string())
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
        "ui_scroll" => v(&[
            "scroll", "swipe", "down", "up", "page", "bottom", "further", "more", "next",
            "previous", "keep", "continue", "lower", "higher", "reveal", "left", "right", "pan",
            "browse", "read",
        ]),
        "ui_key" => {
            let chord = arg("chord").or_else(|| arg("key"))?;
            // The key of the chord, its meaning, and the words that say a key is meant.
            let key = base_key(&chord);
            let mut w: Vec<String> = KEY_TALK.iter().map(|s| s.to_string()).collect();
            w.extend(key_meaning(&key).iter().map(|s| s.to_string()));
            w.push(key);
            w.extend(chord.to_lowercase().split('+').map(str::to_string));
            Some(w)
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
    "darker", "lighter", "mute", "unmute", "page", "down", "up",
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

/// Why `call` is not licensed by `request`, or `None` when it is. A call that is not checked is
/// always licensed.
pub(crate) fn unlicensed(request: &str, call: &ToolCall) -> Option<&'static str> {
    let stems = licence_words(call)?;
    let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
    // A clause that is itself a request and holds a word of the effect. A word of the effect
    // inside a story ("when I play sound it feels compromised") licenses nothing.
    let ok = clauses(request).iter().any(|c| {
        let ws = words_of(c);
        hit(&ws, &stems) && is_request(&ws)
    });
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

    #[test]
    fn a_remark_about_audio_does_not_mute() {
        let ramble = "Uh also the audio stream uh while considering the uh input stream it's like uh when uh when I play um sound properly normally it it goes into my head. Sorry, it goes into my uh sound system directly and it it plays really well. But when uh the sound system and mic are open, the sound feels compromised. That is not what I would like.";
        assert!(unlicensed(ramble, &mute()).is_some());
        assert!(unlicensed("That is not what I would like.", &mute()).is_some());
        assert!(unlicensed("The sound is a bit loud right now.", &mute()).is_some());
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
            assert!(unlicensed(t, &mute()).is_none(), "{t}");
        }
        let up = call("audio_change_volume", json!({"delta": 10}));
        assert!(unlicensed("Turn the volume up a bit", &up).is_none());
        assert!(unlicensed("make it louder", &up).is_none());
        assert!(unlicensed("The volume was fine.", &up).is_some());
    }

    #[test]
    fn keys_need_a_word_for_what_they_do() {
        let copy = call("ui_key", json!({"chord": "cmd+c"}));
        let bottom = call("ui_key", json!({"chord": "cmd+down"}));
        for t in [
            "I'm out of here, will be back.",
            "could you please open uh Kaggle quick",
            "close the Chat GPT tab",
            "So I'll be kicking a close on that right now.",
        ] {
            assert!(unlicensed(t, &copy).is_some(), "{t}");
            assert!(unlicensed(t, &bottom).is_some(), "{t}");
        }
        assert!(unlicensed("copy that", &copy).is_none());
        assert!(unlicensed("Please copy the selected text", &copy).is_none());
        assert!(unlicensed("press command c", &copy).is_none());
        assert!(unlicensed("scroll to the bottom", &bottom).is_none());
        assert!(unlicensed("go all the way down", &bottom).is_none());
        let undo = call("ui_key", json!({"chord": "cmd+z"}));
        assert!(unlicensed("undo that", &undo).is_none());
        let save = call("ui_key", json!({"chord": "cmd+s"}));
        assert!(unlicensed("save this document", &save).is_none());
        assert!(unlicensed("open the document", &save).is_some());
    }

    #[test]
    fn scrolls_need_a_scroll_word() {
        let s = call("ui_scroll", json!({"dy": 5}));
        assert!(unlicensed("Okay, take a note of top three cafes in two notes.", &s).is_some());
        assert!(unlicensed("scroll down a little", &s).is_none());
        assert!(unlicensed("show me more of the page", &s).is_none());
        assert!(unlicensed("page down", &s).is_none());
    }

    #[test]
    fn a_toggle_must_be_named() {
        let wifi = call("system_toggle", json!({"name": "wifi", "state": "off"}));
        assert!(unlicensed("turn off the wifi", &wifi).is_none());
        assert!(unlicensed("Turn it off.", &wifi).is_some());
        assert!(unlicensed("the wifi is slow today", &wifi).is_some());
        let bt = call("system_toggle", json!({"name": "bluetooth", "state": "on"}));
        assert!(unlicensed("switch bluetooth on", &bt).is_none());
        assert!(unlicensed("switch wifi on", &bt).is_some());
    }

    #[test]
    fn other_calls_are_not_checked() {
        for c in [
            call("app_open", json!({"app": "Notes"})),
            call("ui_click", json!({"ref": "e1"})),
            call("browser_tab_close", json!({})),
        ] {
            assert!(!is_checked(&c));
            assert!(unlicensed("anything", &c).is_none());
        }
    }
}

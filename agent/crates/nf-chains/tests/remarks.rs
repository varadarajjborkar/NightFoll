//! Remarks versus commands right after an action. The first block is the user's own lines from the
//! 2026-12-21 demos (slurs replaced); the second block is paraphrases that are not in any log,
//! in other words and about other apps, so the scorer is checked on features, not on phrases.

use nf_chains::gate::{classify_in, Kind};

fn kind(t: &str, recent: bool) -> Kind {
    classify_in(t, None, -1.5, recent).kind
}

#[test]
fn demo_remarks_never_act_even_right_after_an_action() {
    for t in [
        "Um Sup <insult>.",
        "Anyways.",
        "Uh anyways.",
        "She's",
        "Wait.",
        "Could you please uh",
        "Now let's see what happens.",
        "I don't know if it'll work.",
        "Yep, it pressed a command plus Z, uh which is wrong.",
        "Uh obviously it should be uh what I uh told above. I don't wanna repeat it again, but yeah anyways.",
        "This is a long one. This is a long one.",
        "Let's see if it can do that.",
        "It's on screen by the way.",
        "Okay, it it opened now.",
        "It it's not understanding that at all.",
        "I'll close what's there. Anyways, uh we need a lot of improvement over here.",
        "Uh it has gotten quite well, but we need a lot of improvementary here.",
        "It's taking a lot of time.",
        "I doubt.",
        "I don't know why.",
        "Basically it has to undo twice so that we get uh back to the X one.",
        "This time I have given it two tasks. Let's see how it goes.",
    ] {
        for recent in [false, true] {
            let g = classify_in(t, None, -1.5, recent);
            assert_eq!(g.kind, Kind::Remark, "{t} recent={recent}: {}", g.why);
        }
    }
}

#[test]
fn paraphrases_of_remarks_are_remarks_too() {
    for t in [
        "Let's see how this goes.",
        "We'll see if that works.",
        "It should have opened the other tab.",
        "We need more work on this.",
        "It pressed escape which is wrong.",
        "I wonder what it does now.",
        "That worked I guess.",
        "Moving on then.",
        "Hmm, okay, so yeah.",
        "It did scroll but only a little.",
        "I hope the mail app handles this.",
        "Well, the browser got it wrong again.",
        "They keep opening the wrong window, which is annoying.",
        "Maybe it works with Slack.",
        "He's not reading the screen at all.",
        "Anyways, that is all for now.",
    ] {
        for recent in [false, true] {
            let g = classify_in(t, None, -1.5, recent);
            assert_eq!(g.kind, Kind::Remark, "{t} recent={recent}: {}", g.why);
        }
    }
}

#[test]
fn commands_and_corrections_still_pass_after_an_action() {
    for t in [
        "Okay, scroll up.",
        "Scroll up the chat.",
        "Open Aryan Murker chat.",
        "Uh scroll up again.",
        "Please undo that last tab",
        "Could you please close the settings tab?",
        "Now let's see the downloads folder",
        "It's too loud, turn it down",
        "it requires a double click",
        "it is the wrong one",
        "No, I meant close the other tab",
        "Anyways, uh could you please close Slack?",
        "Yeah, open Notes.",
        "that one",
        "this tab please",
        "Anyways, uh could you please close Slack?",
    ] {
        assert_ne!(kind(t, true), Kind::Remark, "{t}");
    }
}

#[test]
fn a_command_after_remarks_is_the_command() {
    for t in [
        "It's taking a lot of time. Please close the tab.",
        "I don't know why. Could you open Spotify?",
        "Okay, it opened now. Scroll down.",
    ] {
        assert_eq!(kind(t, true), Kind::Command, "{t}");
    }
}

#[test]
fn a_wish_in_any_tense_for_an_action_is_a_request() {
    for t in [
        "Uh okay, I wanted to open GeoHotstar.",
        "I wanted to maximize terminal.",
        "I wanted you to close the Notes window.",
        "I'd love to switch to Slack.",
        "I would love to mute Spotify.",
        "I'd like to scroll down a bit.",
        "I really wanted to minimize Mail.",
    ] {
        for recent in [false, true] {
            assert_eq!(kind(t, recent), Kind::Command, "{t} recent={recent}");
        }
    }
}

#[test]
fn a_wish_without_an_action_and_a_story_stay_remarks() {
    for t in [
        "I wanted to be a pilot.",
        "I asked it to open Geo Hotstar. I know it it registered as Geeohotstar.",
        "I wanted it to work better, but anyways.",
    ] {
        assert_eq!(kind(t, false), Kind::Remark, "{t}");
    }
}

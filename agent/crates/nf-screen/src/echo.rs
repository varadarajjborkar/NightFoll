//! The request printed on screen.
//!
//! A terminal or log beside the work prints what was heard. That line is then the best name match
//! for the request itself, so it was clicked, offered as a choice and shown to the planner. Its
//! words are replaced by a mark where the screen is read; the element stays (it can still be
//! scrolled), but no name matches it.

use crate::tree::parse_tree;

/// The label of a masked element. It holds no letter or digit, so nothing matches it by name.
pub const MARK: &str = "\u{27c2}";

/// A whole request this long is no ordinary label ("open new tab" is one).
const WHOLE: usize = 5;
/// A part of a request (a wrapped or cut line) needs this many words in a row, one of them an
/// instruction word.
const RUN: usize = 4;
const INSTRUCTION: [&str; 12] = [
    "click", "select", "open", "press", "scroll", "close", "please", "could", "can", "would",
    "search", "type",
];
/// Roles that hold running text. Buttons, links, rows and window titles are never an echo:
/// their long names are what a user reads out.
const TEXT_ROLES: [&str; 4] = ["StaticText", "Text", "TextArea", "Group"];

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Words a request starts with that no label of a control does.
const SPOKEN: [&str; 8] = [
    "alright", "okay", "so", "yeah", "please", "can", "could", "now",
];

fn repeats(text: &[String], said: &[String]) -> bool {
    // A short request is printed whole, lead-in and all.
    if said.len() >= 3
        && text == said
        && SPOKEN.contains(&said[0].as_str())
        && said.iter().any(|w| INSTRUCTION.contains(&w.as_str()))
    {
        return true;
    }
    if said.len() >= WHOLE && text.windows(said.len()).any(|w| w == said) {
        return true;
    }
    said.windows(RUN).any(|run| {
        run.iter().any(|w| INSTRUCTION.contains(&w.as_str())) && text.windows(RUN).any(|w| w == run)
    })
}

/// Whether `text`, shown by an element of `role`, is the user's own request printed back, or the
/// mark left where one was.
pub fn is_echo(role: &str, text: &str, said: &[String]) -> bool {
    if text == MARK {
        return true;
    }
    if !TEXT_ROLES.contains(&role) {
        return false;
    }
    let text = words(text);
    said.iter().any(|t| repeats(&text, &words(t)))
}

/// The `tree` text with echoing labels and values masked. `None` when nothing echoes.
pub fn mask_echo(tree: &str, said: &[String]) -> Option<String> {
    let mut masked = false;
    let lines: Vec<String> = tree
        .lines()
        .map(|line| {
            let mut out = line.to_string();
            if let Some(e) = parse_tree(line).pop() {
                for text in [&e.label, &e.value] {
                    if !text.is_empty() && text != MARK && is_echo(&e.role, text, said) {
                        out = out.replacen(&format!("\"{text}\""), &format!("\"{MARK}\""), 1);
                        masked = true;
                    }
                }
            }
            out
        })
        .collect();
    masked.then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said() -> Vec<String> {
        vec!["Okay, please click on terminal on the screen.".to_string()]
    }

    #[test]
    fn a_short_request_printed_whole_is_masked_and_a_short_label_is_not() {
        let said = vec!["Alright, open Photos".to_string()];
        assert!(is_echo("StaticText", "Alright, open Photos", &said));
        assert!(!is_echo("StaticText", "Open Photos", &said));
        assert!(!is_echo("Button", "Alright, open Photos", &said));
        let plain = vec!["open new tab".to_string()];
        assert!(!is_echo("StaticText", "Open new tab", &plain));
    }

    #[test]
    fn the_printed_request_is_masked_and_keeps_its_ref() {
        let tree =
            "e1 StaticText \"heard: Okay, please click on terminal on the screen.\" @0,0,100,20\n\
                    e2 Button \"Terminal\" @0,30,80,20";
        let out = mask_echo(tree, &said()).unwrap();
        let els = parse_tree(&out);
        assert_eq!((els[0].r#ref.as_str(), els[0].label.as_str()), ("e1", MARK));
        assert_eq!(els[0].frame, Some((0, 0, 100, 20)));
        assert_eq!(els[1].label, "Terminal");
        assert!(is_echo("StaticText", &els[0].label, &[]));
    }

    #[test]
    fn a_cut_or_wrapped_line_of_the_request_is_masked() {
        let said = vec!["Uh could you please select Wi-Fi at the top right?".to_string()];
        assert!(is_echo(
            "StaticText",
            "heard: \"Uh could you please select Wi-Fi at",
            &said
        ));
        let area = "log please click on the blue heart now";
        assert!(is_echo(
            "TextArea",
            area,
            &["please click on the blue heart".to_string()]
        ));
    }

    #[test]
    fn titles_and_controls_are_not_echoes() {
        let said = vec!["click the video how to bake a cake at home".to_string()];
        assert!(!is_echo("Link", "How to bake a cake at home", &said));
        assert!(!is_echo("StaticText", "How to bake a cake at home", &said));
        assert!(!is_echo("Button", &said[0], &said));
        assert!(!is_echo("Window", &said[0], &said));
        assert!(!is_echo("StaticText", "Send", &["click send".to_string()]));
    }

    #[test]
    fn a_screen_with_no_echo_is_left_alone() {
        let tree = "e1 Button \"Terminal\" @0,0,80,20\ne2 MenuItem \"Open New Tab\" @0,30,80,20";
        assert_eq!(mask_echo(tree, &said()), None);
        // A short request is often exactly the label of the thing.
        let text = "e1 StaticText \"Open New Tab\" @0,0,80,20";
        assert_eq!(mask_echo(text, &["open new tab".to_string()]), None);
        // Dictated text is not the request that asked for it.
        let typed = "e3 TextArea \"Message\" =\"see you at six in the evening\" @0,0,80,20";
        let ask = ["type see you at six in the evening".to_string()];
        assert_eq!(mask_echo(typed, &ask), None);
    }
}

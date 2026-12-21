//! The full-screen control of a media player, found on the screen: "maximize the video" in any
//! player a page or an app exposes (a button labelled "Full screen", "Enter full screen", "Exit
//! full screen", "Fullscreen (f)"). The control of the window itself (the green button) is not a
//! player and is left to the window tools. Nothing names a site or an app.

use crate::tree::Element;

const ROLES: &[&str] = &[
    "Button",
    "ToolbarButton",
    "ToggleButton",
    "CheckBox",
    "Link",
    "Group",
    "Image",
    "MenuItem",
];

fn lower(s: &str) -> String {
    s.to_lowercase()
        .replace(['-', '\u{2011}'], " ")
        .replace("fullscreen", "full screen")
}

fn is_exit(label: &str) -> bool {
    [
        "exit", "leave", "close", "quit", "minimi", "restore", "shrink",
    ]
    .iter()
    .any(|w| label.contains(w))
}

/// The ref of the player's full-screen control: to enter (`enter`) or to leave it. The shortest
/// label wins, because a wrapper repeats its button's label.
pub fn find_fullscreen(els: &[Element], enter: bool) -> Option<String> {
    let mut best: Option<(&Element, usize)> = None;
    for e in els {
        if !e.enabled || !ROLES.contains(&e.role.as_str()) {
            continue;
        }
        let l = lower(e.lead());
        if !l.contains("full screen") || (is_exit(&l) == enter) {
            continue;
        }
        // Not a heading or a sentence about full screen.
        if l.split_whitespace().count() > 5 {
            continue;
        }
        let len = e.label.chars().count();
        if best.is_none_or(|b| len < b.1) {
            best = Some((e, len));
        }
    }
    best.map(|(e, _)| e.r#ref.clone())
}

/// Whether a text field has the keyboard (a key pressed now would be typed into it).
pub fn text_input_focused(els: &[Element]) -> bool {
    els.iter().any(|e| {
        e.focused
            && matches!(
                e.role.as_str(),
                "TextField" | "TextArea" | "ComboBox" | "SearchField" | "SecureTextField"
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    const PAGE: &str = r#"e1 Window "Clip - Browser" @0,0,1440,900
 e2 Button "close" @10,10,20,20
 e3 Group "" @0,80,1440,820
  e4 Button "Play (k)" @20,800,40,40
  e5 Button "Full screen (f)" @1380,800,40,40
  e6 Button "Theater mode (t)" @1330,800,40,40
  e7 TextField "Search" @400,20,500,30"#;

    #[test]
    fn the_players_full_screen_button_is_found_to_enter_and_to_leave() {
        let els = parse_tree(PAGE);
        assert_eq!(find_fullscreen(&els, true).as_deref(), Some("e5"));
        assert_eq!(find_fullscreen(&els, false), None);
        let inside =
            parse_tree("e1 Window \"x\" @0,0,10,10\n e2 Button \"Exit full screen (f)\" @1,1,5,5");
        assert_eq!(find_fullscreen(&inside, false).as_deref(), Some("e2"));
        assert_eq!(find_fullscreen(&inside, true), None);
        // another player, other words
        let other =
            parse_tree("e1 Window \"x\" @0,0,10,10\n e2 Button \"Enter Fullscreen\" @1,1,5,5");
        assert_eq!(find_fullscreen(&other, true).as_deref(), Some("e2"));
    }

    #[test]
    fn the_window_buttons_are_not_players_and_typing_focus_is_seen() {
        let w = parse_tree("e1 Window \"x\" @0,0,10,10\n e2 FullScreenButton \"\" @1,1,5,5\n e3 Button \"Full screen settings are in System Settings today\" @1,1,5,5");
        assert_eq!(find_fullscreen(&w, true), None);
        assert!(!text_input_focused(&parse_tree(PAGE)));
        assert!(text_input_focused(&parse_tree(
            "e1 Window \"x\" @0,0,10,10\n e2 TextField \"q\" @1,1,5,5 [focused]"
        )));
    }
}

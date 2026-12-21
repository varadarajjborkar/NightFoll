//! The speech vocabulary of the moment, built from what is on the screen and in the talk.
//!
//! The recogniser mishears names that are in front of the user ("Ryan Bains" for "Aaryan Bains",
//! "my jet" for the chat "Me"). The names to correct towards are the labels of the controls in the
//! front window (the lead of a row: `Aaryan Bains | okay | 8:02` is `Aaryan Bains`), tab and
//! window titles, menu items and the things the last turns named. They are ranked the way the
//! salience ranker ranks targets (what the conversation named, then what can be clicked in the
//! front window, then the rest) and cut at a cap, so a long page never pushes the names that
//! matter out. Pure logic, no I/O.

use nf_screen::Element;
use nf_vocab::{Source, Vocabulary};

/// What the vocabulary is built from.
#[derive(Debug, Clone, Copy, Default)]
pub struct VocabInput<'a> {
    /// Elements of the front window (the newest `ui_tree`).
    pub elements: &'a [Element],
    /// Window titles of the open apps.
    pub window_titles: &'a [String],
    /// Tab titles of the browsers.
    pub tab_titles: &'a [String],
    /// Names of running apps.
    pub running: &'a [String],
    /// Names of installed apps.
    pub installed: &'a [String],
    /// Labels the last turns named or acted on, newest last.
    pub conversation: &'a [String],
}

/// Limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VocabOpts {
    /// Most labels taken from the screen.
    pub max_labels: usize,
    /// Longest label (letters and spaces) that is a name and not a sentence.
    pub max_label_chars: usize,
}

impl Default for VocabOpts {
    fn default() -> Self {
        Self {
            max_labels: 150,
            max_label_chars: 40,
        }
    }
}

/// How much a label of this role deserves attention, as a click target of the window in front.
fn role_weight(role: &str) -> f64 {
    match role {
        "Row" | "Cell" | "ListItem" | "Link" | "Tab" | "TabItem" | "MenuItem" | "MenuBarItem" => {
            1.0
        }
        "Button" | "RadioButton" | "CheckBox" | "PopUpButton" | "MenuButton" | "Heading" => 0.8,
        "StaticText" | "Text" | "Group" | "Image" => 0.4,
        // Typed text is the user's own, a field's label is a prompt: never a name to hear.
        "TextField" | "TextArea" | "SearchField" | "SecureTextField" | "ComboBox" => 0.0,
        _ => 0.3,
    }
}

/// The ranked vocabulary of the moment.
pub fn screen_vocabulary(inp: &VocabInput<'_>, opts: &VocabOpts) -> Vocabulary {
    let mut v = Vocabulary::new();
    // The conversation first: what was just named is the most likely thing to be named again.
    for c in inp.conversation.iter().rev() {
        add_label(&mut v, c, opts);
    }
    for t in inp.window_titles {
        v.add_title(t, Source::Visible);
        v.add_kinds(t, &["window"]);
    }
    for t in inp.tab_titles {
        v.add_title(t, Source::Visible);
        v.add_kinds(t, &["tab"]);
    }
    // The window in front: clickable things first, in reading order within a role class, then
    // text. The ranker's rule: a name the user can act on outranks one that is only shown.
    let mut ranked: Vec<(f64, usize, &Element)> = inp
        .elements
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let w = role_weight(&e.role);
            let lead = e.lead();
            (w > 0.0 && !lead.is_empty() && e.enabled).then_some((w, i, e))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut taken = 0;
    for (_, _, e) in ranked {
        if taken >= opts.max_labels {
            break;
        }
        if add_label(&mut v, e.lead(), opts) {
            v.add_kinds(e.lead(), kinds_of(&e.role));
            taken += 1;
        }
    }
    for n in inp.running {
        v.add(n, Source::Running);
    }
    v.extend(inp.installed, Source::Installed);
    v.add_sites();
    v
}

/// The nouns a user may say after a label of this role ("the Me chat", "the Home tab").
fn kinds_of(role: &str) -> &'static [&'static str] {
    match role {
        "Row" | "Cell" | "ListItem" => &[
            "chat",
            "group",
            "channel",
            "folder",
            "note",
            "email",
            "message",
            "contact",
            "conversation",
            "thread",
            "file",
            "list",
        ],
        "Tab" | "TabItem" => &["tab"],
        "Link" => &["link", "page"],
        "Button" | "PopUpButton" | "MenuButton" => &["button"],
        "RadioButton" | "CheckBox" => &["option", "button"],
        "MenuItem" | "MenuBarItem" => &["menu", "option"],
        "Heading" => &["section"],
        _ => &[],
    }
}

/// One label as a name. `false` when it is a sentence, a number or an address.
fn add_label(v: &mut Vocabulary, label: &str, opts: &VocabOpts) -> bool {
    let l = label.trim();
    let letters = l.chars().filter(|c| c.is_alphabetic()).count();
    // Two letters are a name too ("Me", "Us"): said with its kind noun it is found by sound.
    if letters < 2
        || l.chars().count() > opts.max_label_chars
        || l.contains("://")
        || l.split_whitespace().count() > 5
    {
        return false;
    }
    if letters < 3 {
        // `add_title` skips these; as a whole label a short name is kept.
        v.add(l, Source::Visible);
    } else {
        v.add_title(l, Source::Visible);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;
    use nf_vocab::{Corrector, CorrectorConfig};

    const WHATSAPP: &str = "e1 Window \"WhatsApp\" @0,0,1200,800\n e2 Button \"New chat\" @10,10,30,30\n e3 SearchField \"Search\" @50,10,200,30\n e4 Row \"Aaryan Bains | okay see you tomorrow at the usual place | 8:02\" @100,100,300,56\n e5 Row \"Me | hello | 9:12\" @100,160,300,56\n e6 Row \"Mum | tell me when you land | 10:42\" @100,220,300,56\n e7 TextArea \"Type a message\" @310,500,400,40";

    fn vocab(conv: &[String]) -> Vocabulary {
        let els = parse_tree(WHATSAPP);
        screen_vocabulary(
            &VocabInput {
                elements: &els,
                conversation: conv,
                ..VocabInput::default()
            },
            &VocabOpts::default(),
        )
    }

    fn fix(s: &str, v: &Vocabulary) -> String {
        Corrector::new(CorrectorConfig::default())
            .correct(s, v)
            .text
    }

    #[test]
    fn the_lead_of_a_row_is_the_name_and_typed_text_is_not() {
        let v = vocab(&[]);
        let t: Vec<&str> = v.terms().iter().map(|t| t.text.as_str()).collect();
        assert!(
            t.contains(&"Aaryan Bains") && t.contains(&"Me") && t.contains(&"Mum"),
            "{t:?}"
        );
        assert!(!t
            .iter()
            .any(|x| x.contains("usual place") || x.contains("Type a message")));
    }

    #[test]
    fn heard_names_are_read_as_the_visible_ones() {
        let v = vocab(&[]);
        for (heard, read) in [
            ("Could you please click on Ryan Bains chat?", "Aaryan Bains"),
            ("Yeah could you click on uh R in Bains?", "Aaryan Bains"),
            ("Click on my jet.", "Click on Me chat."),
            ("select my jet", "select Me chat"),
            ("open mi jet chat", "open Me chat"),
            ("open me jet", "open Me chat"),
        ] {
            let out = fix(heard, &v);
            assert!(out.contains(read), "{heard} -> {out}");
        }
    }

    #[test]
    fn an_exact_label_is_never_rewritten_and_close_names_are_left_to_the_resolver() {
        let els = parse_tree(
            "e1 Window \"w\" @0,0,1,1\n e2 Row \"Aaryan Bains | hi | 8:02\" @0,0,1,1\n e3 Row \"Ryan Bains | hi | 8:03\" @0,0,1,1\n",
        );
        let v = screen_vocabulary(
            &VocabInput {
                elements: &els,
                ..VocabInput::default()
            },
            &VocabOpts::default(),
        );
        assert_eq!(fix("click on Ryan Bains", &v), "click on Ryan Bains");
        let els = parse_tree(
            "e1 Window \"w\" @0,0,1,1\n e2 Row \"Aaryan Bains | hi | 8:02\" @0,0,1,1\n e3 Row \"Aaryan Baains | hi | 8:03\" @0,0,1,1\n e4 Row \"Arjan Bains | hi | 8:04\" @0,0,1,1\n",
        );
        let v = screen_vocabulary(
            &VocabInput {
                elements: &els,
                ..VocabInput::default()
            },
            &VocabOpts::default(),
        );
        let r = Corrector::new(CorrectorConfig::default()).correct("click on Ryan Bains", &v);
        assert_eq!(r.text, "click on Ryan Bains", "{r:?}");
        assert!(!r.ambiguous.is_empty(), "{r:?}");
    }

    #[test]
    fn ordinary_speech_is_left_alone() {
        let v = vocab(&["Me".to_string()]);
        for s in [
            "tell me when you land",
            "open the new chat",
            "scroll down a bit",
            "could you search for something",
            "what is my jet lag",
        ] {
            let out = fix(s, &v);
            // "my jet lag" is no label plus kind: no cue, and the words go on.
            assert_eq!(out, s, "{s}");
        }
    }

    fn vocab_of(tree: &str, tabs: &[&str]) -> Vocabulary {
        let els = parse_tree(tree);
        let tabs: Vec<String> = tabs.iter().map(|t| t.to_string()).collect();
        screen_vocabulary(
            &VocabInput {
                elements: &els,
                tab_titles: &tabs,
                ..VocabInput::default()
            },
            &VocabOpts::default(),
        )
    }

    #[test]
    fn a_short_label_is_found_by_its_kind_noun_and_the_sound_of_both() {
        // The chat "Me" of a messenger: "my jet" is "Me chat" (demo 2026-12-21, the user's own
        // correction; there is no chat called MeJet).
        let v = vocab(&[]);
        let r = Corrector::new(CorrectorConfig::default()).correct("select my jet", &v);
        assert_eq!(r.text, "select Me chat", "{r:?}");
        assert_eq!(r.changes[0].from, "my jet");
        assert_eq!(r.changes[0].to, "Me chat");
        // A group "Us" in a messenger, a note "To do" in a notes app, a tab "Home" in a browser.
        let chats = vocab_of(
            "e1 Window \"Telegram\" @0,0,1,1\n e2 Row \"Us | photos from the trip | Mon\" @0,0,1,1\n e3 Row \"Dad | call me | Tue\" @0,0,1,1\n",
            &[],
        );
        let notes = vocab_of(
            "e1 Window \"Notes\" @0,0,1,1\n e2 Row \"To do | milk, eggs | Today\" @0,0,1,1\n e3 Row \"Ideas | app names | Sun\" @0,0,1,1\n",
            &[],
        );
        let tabs = vocab_of("e1 Window \"Comet\" @0,0,1,1\n", &["Home", "GitHub"]);
        let c = Corrector::new(CorrectorConfig::default());
        for (heard, read, v) in [
            ("open as grup", "open Us group", &chats),
            ("select uz group", "select Us group", &chats),
            ("open to do node", "open To do note", &notes),
            ("click on the to do node", "click on the To do note", &notes),
            ("go to the home tap", "go to the Home tab", &tabs),
            ("switch to hone tab", "switch to Home tab", &tabs),
        ] {
            assert_eq!(c.correct(heard, v).text, read, "{heard}");
        }
    }

    #[test]
    fn a_label_and_kind_reading_needs_a_cue_and_a_clear_win() {
        let c = Corrector::new(CorrectorConfig::default());
        let v = vocab(&[]);
        for said in [
            // possession and plain speech
            "open my chat",
            "my jet is fast",
            "tell me about the jet",
            // a number is not a label
            "go to the two tab",
            "open for chat",
            "click on my last",
            // a word two letters off a short label is another word ("send" for "Sound")
            "click on the send button",
        ] {
            assert_eq!(c.correct(said, &v).text, said, "{said}");
        }
        // Two short labels that sound alike on one screen: leave it to the resolver.
        let two = vocab_of(
            "e1 Window \"w\" @0,0,1,1\n e2 Row \"Me | hi | 9\" @0,0,1,1\n e3 Row \"My | hi | 8\" @0,0,1,1\n",
            &[],
        );
        let r = c.correct("select mi jet", &two);
        assert_eq!(r.text, "select mi jet", "{r:?}");
        assert!(!r.ambiguous.is_empty(), "{r:?}");
        // A tab word never turns a row label into a tab.
        let notes = vocab_of(
            "e1 Window \"Notes\" @0,0,1,1\n e2 Row \"To do | milk | Today\" @0,0,1,1\n",
            &[],
        );
        assert_eq!(
            c.correct("go to the to do tap", &notes).text,
            "go to the to do tap"
        );
    }
}

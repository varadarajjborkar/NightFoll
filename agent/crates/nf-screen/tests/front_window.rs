//! Names and places on a chooser with look-alike entries, and on a window that holds nothing of
//! the kind asked for (shapes from a demo, names made up).

use nf_screen::{choices_of, match_target, parse_target, parse_tree, same_name, Element, Pick};

fn chooser() -> Vec<Element> {
    parse_tree(
        "e1 Button \"Arjun\" @370,330,160,170\n\
         e2 Button \"Meera Shankar\" @550,330,160,170\n\
         e3 Button \"Vishal Menon\" @730,330,160,170\n\
         e4 Button \"Guest mode\" @250,730,150,36",
    )
}

fn pick(request: &str, els: &[Element]) -> Pick {
    match_target(&parse_target(request, false).unwrap(), els)
}

fn picked(p: &Pick) -> &str {
    match p {
        Pick::Ref { r#ref, .. } => r#ref,
        other => panic!("no single pick: {other:?}"),
    }
}

#[test]
fn a_name_spelled_by_ear_with_a_colour_after_it_is_found() {
    let els = chooser();
    for r in [
        "select Vishaal Menan, the yellow one",
        "click the main profile Vishal Menon which is shown",
        "choose Meera Shanker the blue one",
    ] {
        let want = if r.contains("Meera") { "e2" } else { "e3" };
        assert_eq!(picked(&pick(r, &els)), want, "{r}");
    }
}

#[test]
fn a_colour_alone_matches_nothing() {
    assert_eq!(pick("select the yellow one", &chooser()), Pick::None);
}

#[test]
fn a_profile_is_never_just_any_button_or_row() {
    let editor = parse_tree(
        "e1 Row \"project\" @60,120,200,22\n\
         e2 Row \"reports\" @60,142,200,22\n\
         e3 Button \"Run\" @60,700,40,22",
    );
    for r in ["select the last profile", "click the first account"] {
        assert_eq!(pick(r, &editor), Pick::None, "{r}");
    }
}

#[test]
fn choices_that_read_the_same_are_told_apart_by_place() {
    let els = parse_tree(
        "e1 Link \"Reel | 2 min\" @0,100,200,40\n\
         e2 Link \"Reel | 2 min\" @0,300,200,40\n\
         e3 Button \"Open Notes\" @0,500,80,30\n\
         e4 Button \"Open Notes\" @200,500,80,30",
    );
    let col = choices_of(&els, &["e2".into(), "e1".into()]);
    assert_eq!(col[0].spoken, "Reel, 2 min, second from the top");
    assert_eq!(col[1].spoken, "Reel, 2 min, first from the top");
    let row = same_name(&els, "e3");
    assert_eq!(row[1].spoken, "Open Notes, second from the left");
}

fn browser() -> Vec<Element> {
    parse_tree(
        "e1 Window \"Clips\" @0,30,1440,780\n\
         e2 TextField \"Address and search bar\" @158,81,911,24\n\
         e3 RadioButton \"Clips\" @90,35,200,28\n\
         e4 WebArea \"Clips\" @0,120,1440,690\n\
         \x20 e5 TextField \"Search\" @375,130,560,40\n\
         \x20 e6 Link \"New in Clips\" @200,300,400,30",
    )
}

#[test]
fn the_search_box_of_the_page_not_the_address_bar() {
    let els = browser();
    let page = nf_screen::page_first("click the search bar", &els).unwrap();
    for r in ["click the search bar", "select the search field"] {
        assert_eq!(picked(&pick(r, &page)), "e5", "{r}");
        assert_eq!(picked(&pick(r, &els)), "e5", "{r}");
    }
    assert!(nf_screen::page_first("click the address bar", &els).is_none());
    // no page read: the address bar is still not the search box
    let shell = parse_tree("e2 TextField \"Address and search bar\" @158,81,911,24");
    assert_eq!(pick("click the search bar", &shell), Pick::None);
    assert_eq!(picked(&pick("click the address bar", &shell)), "e2");
    let scene = nf_screen::Scene::new(els, "Browser", "Clips");
    assert_eq!(
        scene.search().map(|i| scene.els[i].r#ref.clone()),
        Some("e5".into())
    );
}

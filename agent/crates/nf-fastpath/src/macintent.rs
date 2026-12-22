//! Requests the rule table cannot hold because they sit inside longer sentences or need the screen:
//! "all the way to the top", a tab by name or place buried in restatements ("open x dot com on Comet
//! browser which is already open in a tab, could you open the last tab"), "open X" with a tab named X
//! on the screen, "close Wi-Fi" while System Settings shows that pane. Pure text parsing; the agent
//! resolves the result against the tabs, windows and accessibility tree it reads.

use crate::norm::{normalize, numberize};
use regex::Regex;
use std::sync::OnceLock;

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| {
        Regex::new(pat).unwrap_or_else(|e| panic!("bad macintent pattern {pat}: {e}"))
    })
}

/// How far a scroll goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    /// The start of the page or document.
    Top,
    /// The end.
    Bottom,
}

/// "Scroll all the way down", "take it all the way up", "scroll up all to the top", "to the bottom",
/// and the correction "it didn't go all the way down, it just went once". Only a request or a
/// correction counts: "it could go all the way up here" is a remark.
pub fn parse_extent(text: &str) -> Option<Extent> {
    static EDGE: OnceLock<Regex> = OnceLock::new();
    static ALL: OnceLock<Regex> = OnceLock::new();
    static REQ: OnceLock<Regex> = OnceLock::new();
    static CORR: OnceLock<Regex> = OnceLock::new();
    let t = normalize(text).to_lowercase();
    let edge = re(
        &EDGE,
        r"\b(?:all the way(?: to the)?|all to the|to the(?: very)?|till the|until the|up to the|down to the|at the)\s+(?:very )?(up|down|top|bottom|end|ceiling|floor|beginning|start)\b",
    );
    let all_dir = re(
        &ALL,
        r"\bscroll (up|down) all(?: the way)?\b|\ball the way (up|down)\b",
    );
    let request = re(
        &REQ,
        r"^(?:(?:and|then|now|so|yeah|ok|okay|just|please|well|right)\s+)*(?:scroll|take|go|move|bring|send|jump|get|page|swipe|drag|roll)\b",
    );
    let correction = re(
        &CORR,
        r"\b(?:didnt|did not|doesnt|does not|hasnt|has not|havent|wont|not|never|only|just)\b.*\b(?:go|went|scroll|scrolled|move|moved)\b",
    );
    let mut found: Option<(usize, Extent)> = None;
    let mut note = |at: usize, word: &str| {
        let e = match word {
            "up" | "top" | "ceiling" | "beginning" | "start" => Extent::Top,
            _ => Extent::Bottom,
        };
        if found.is_none_or(|(p, _)| at >= p) {
            found = Some((at, e));
        }
    };
    for c in edge.captures_iter(&t) {
        note(c.get(0)?.start(), &c[1]);
    }
    for c in all_dir.captures_iter(&t) {
        let w = c.get(1).or_else(|| c.get(2))?;
        note(c.get(0)?.start(), w.as_str());
    }
    let (_, ext) = found?;
    // A request starts with a verb of motion; a correction says what did not happen. Anything else
    // ("it could go all the way up here") is talk.
    let is_request = request.is_match(&t) || t.split(" and ").any(|p| request.is_match(p.trim()));
    let is_correction = correction.is_match(&t) && t.contains("all the way");
    (is_request || is_correction).then_some(ext)
}

/// Which pane of a window a scroll is about, by what the words say about its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneRole {
    /// A list beside the content: the chat list, contacts, names, the sidebar, the left pane.
    List,
    /// The content: the conversation, the messages, the main pane, the right pane.
    Main,
    /// Where the last scroll went: "scroll up at the same point".
    Same,
}

/// A scroll aimed at a named pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaneScroll {
    /// Up (-1) or down (+1).
    pub dir: i64,
    /// Which pane.
    pub pane: PaneRole,
}

/// "Scroll up the contacts", "scroll the chat list down", "scroll down in the conversation": the
/// last scroll request that names a pane wins (a user who corrects "I'm asking you to scroll the
/// chats" means the last one). The words say whether the pane is a list (plural names, "list",
/// "sidebar", "left") or the content (singular "chat", "conversation", "messages", "right", "main");
/// the accessibility tree says which pane that is on this screen. Nothing names an app.
pub fn parse_pane_scroll(text: &str) -> Option<PaneScroll> {
    static PANE: OnceLock<Regex> = OnceLock::new();
    static NEG: OnceLock<Regex> = OnceLock::new();
    let t = normalize(text).to_lowercase();
    let r = re(
        &PANE,
        r"\b(?:scroll|move|swipe|go)(?: it)?(?: (?P<d1>up|down))?(?: (?:in|on|through|within|inside|of|the|my|this|that))* (?P<w>chat list|chats list|list of chats|chat lists|chats|chat|contacts?|contact list|names?|name list|sidebar|side bar|side panel|left pane|left panel|left side|left list|conversations?|messages?|message list|thread|main pane|main panel|main area|content|right pane|right panel|right side|list|channels|channel list|inbox|mailboxes|folders|files|results|playlists|songs|tracks|emails|notes list)(?: pane| panel| section| area)?(?: (?P<d2>up|down))?\b",
    );
    let neg = re(&NEG, r"\b(?:not|dont|do not|never|stop|nor)\b[a-z ]{0,30}$");
    let mut found = None;
    for c in r.captures_iter(&t) {
        let dir = match c.name("d1").or_else(|| c.name("d2")).map(|m| m.as_str()) {
            Some("up") => -1,
            Some("down") => 1,
            // a named pane with no direction scrolls down ("scroll the chats")
            _ => 1,
        };
        let start = c.get(0)?.start();
        if neg.is_match(&t[..start]) && !t[..start].contains(". ") {
            // "I'm not asking to scroll the contacts": only a negation in the same clause.
            let clause = t[..start].rsplit(['.', ',', '?']).next().unwrap_or("");
            if neg.is_match(clause) {
                continue;
            }
        }
        let w = &c["w"];
        let pane = match w {
            "chat list" | "chats list" | "list of chats" | "chat lists" | "chats" | "contact"
            | "contacts" | "contact list" | "name" | "names" | "name list" | "sidebar"
            | "side bar" | "side panel" | "left pane" | "left panel" | "left side"
            | "left list" | "list" | "message list" | "conversations" | "channels"
            | "channel list" | "inbox" | "mailboxes" | "folders" | "files" | "results"
            | "playlists" | "songs" | "tracks" | "emails" | "notes list" => PaneRole::List,
            _ => PaneRole::Main,
        };
        found = Some(PaneScroll { dir, pane });
    }
    static SAME: OnceLock<Regex> = OnceLock::new();
    let same = re(
        &SAME,
        r"\b(?:scroll|move|swipe|go)(?: it)? (?P<d>up|down)\b[a-z ]{0,40}\bsame (?:point|place|spot|one|area|list|panel|pane|side|thing)\b",
    );
    found.or_else(|| {
        let c = same.captures(&t)?;
        Some(PaneScroll {
            dir: if &c["d"] == "up" { -1 } else { 1 },
            pane: PaneRole::Same,
        })
    })
}

/// A request to make the video in view fill the screen, or to leave that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaView {
    /// "maximize the video", "make the video full screen".
    Enter,
    /// "exit full screen", "leave full screen".
    Exit,
}

/// "Maximize the video", "full screen the player", "make the movie bigger", "exit full screen".
/// The media noun is required for "maximize" and "bigger" ("maximize the window" is the window
/// tool's); "full screen" alone counts, since a window has its own words for that ("this window").
pub fn parse_media_view(text: &str) -> Option<MediaView> {
    static EXIT: OnceLock<Regex> = OnceLock::new();
    static ENTER: OnceLock<Regex> = OnceLock::new();
    static NOUN: OnceLock<Regex> = OnceLock::new();
    let t = normalize(text)
        .to_lowercase()
        .replace("full-screen", "full screen")
        .replace("fullscreen", "full screen");
    let exit = re(
        &EXIT,
        r"\b(?:exit|leave|quit|get out of|come out of|close|stop|end|turn off)(?: the)?(?: video)?(?: in)? full screen\b",
    );
    if exit.is_match(&t) {
        return Some(MediaView::Exit);
    }
    let noun = re(
        &NOUN,
        r"\b(?:video|videos|player|movie|film|clip|stream|playback|show|episode|reel|short|trailer)\b",
    );
    let enter = re(
        &ENTER,
        r"\b(?:maximi[sz]e|enlarge|expand|make(?: [a-z]+){0,3} (?:bigger|larger|fill the screen)|fill the screen|blow up|go full screen|make(?: [a-z]+){0,3} full screen|full screen|put(?: [a-z]+){0,3} full screen|play(?: [a-z]+){0,3} full screen)\b",
    );
    (enter.is_match(&t) && noun.is_match(&t)).then_some(MediaView::Enter)
}

/// A tab the user names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabRef {
    /// 1-based position from the left.
    Index(i64),
    /// The rightmost tab.
    Last,
    /// Words of the title or the site.
    Title(String),
}

/// A tab request found anywhere in a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabRequest {
    /// Which tab.
    pub tab: TabRef,
    /// A browser the sentence names after the tab ("on Comet browser").
    pub browser: Option<String>,
}

const TAB_VERBS: &str = r"(?:open up|open|go to|switch to|select|show me|show|focus on|focus|take me to|bring up|pick|click on|click)";
const TITLE_STOP: &[&str] = &[
    "the",
    "a",
    "an",
    "this",
    "that",
    "my",
    "new",
    "next",
    "previous",
    "prev",
    "other",
    "another",
    "current",
    "last",
    "first",
    "second",
    "third",
    "right",
    "left",
    "browser",
    "open",
    "already",
    "in",
    "on",
    "at",
    "of",
    "to",
    "it",
    "one",
    "which",
    "is",
    "and",
    "or",
    "tab",
    "tabs",
    "any",
    "same",
    "rightmost",
    "leftmost",
    "final",
    "all",
    "every",
    "number",
    "no",
    "num",
];

/// The last tab request in `text`: the one the speaker ended on ("open x dot com ..., could you open
/// the last tab"). A restated request wins over the earlier attempt.
pub fn parse_tab_request(text: &str) -> Option<TabRequest> {
    static ORD: OnceLock<Regex> = OnceLock::new();
    static TITLE: OnceLock<Regex> = OnceLock::new();
    static BR: OnceLock<Regex> = OnceLock::new();
    let t = numberize(&normalize(text).to_lowercase());
    let ord = re(
        &ORD,
        &format!(
            r"\b{TAB_VERBS}(?: on)? (?:the )?(?:[a-z] )?(last|final|rightmost|right most|leftmost|left most|[0-9]{{1,2}}) (?:one )?tab\b|\b{TAB_VERBS} (?:the )?tab (?:number |no |num )?([0-9]{{1,2}})\b"
        ),
    );
    let title = re(
        &TITLE,
        &format!(r"\b{TAB_VERBS} (?:the |my )?([a-z0-9][a-z0-9 .]{{1,28}}?) tab\b"),
    );
    let mut best: Option<(usize, usize, TabRef)> = None;
    for c in ord.captures_iter(&t) {
        let m = c.get(0)?;
        let which = c.get(1).or_else(|| c.get(2))?.as_str();
        let tab = match which {
            "last" | "final" | "rightmost" | "right" => TabRef::Last,
            "leftmost" | "left most" => TabRef::Index(1),
            n => TabRef::Index(n.parse().ok().filter(|n| (1..=99).contains(n))?),
        };
        if best.as_ref().is_none_or(|(p, _, _)| m.start() >= *p) {
            best = Some((m.start(), m.end(), tab));
        }
    }
    for c in title.captures_iter(&t) {
        let m = c.get(0)?;
        let words: Vec<&str> = c[1].split_whitespace().collect();
        if words.is_empty()
            || words.len() > 3
            || TITLE_STOP.contains(&words[0])
            || words
                .iter()
                .any(|w| w.chars().all(|ch| ch.is_ascii_digit()))
            || words.iter().all(|w| TITLE_STOP.contains(w))
            || words.iter().any(|w| {
                matches!(
                    *w,
                    "last"
                        | "final"
                        | "first"
                        | "second"
                        | "third"
                        | "rightmost"
                        | "leftmost"
                        | "next"
                        | "previous"
                        | "prev"
                        | "new"
                        | "other"
                        | "another"
                        | "current"
                        | "tab"
                        | "browser"
                )
            })
        {
            continue;
        }
        if best.as_ref().is_none_or(|(p, _, _)| m.start() >= *p) {
            best = Some((m.start(), m.end(), TabRef::Title(words.join(" "))));
        }
    }
    let (_, end, tab) = best?;
    let br = re(
        &BR,
        r"^ ?(?:on|in|of|from|within) (?:the |my )?([a-z]{3,16})(?: browser)?\b",
    );
    let browser = br
        .captures(&t[end..])
        .map(|c| c[1].to_string())
        .filter(|b| nf_core_types::is_browser(b));
    Some(TabRequest { tab, browser })
}

/// "Open X", "open x.com", "open x dot com on Comet": a bare site name, and the browser named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenSite {
    /// The name as the site is known ("x", "reddit").
    pub name: String,
    /// The address when the user said one ("x.com").
    pub host: Option<String>,
    /// The browser named.
    pub browser: Option<String>,
}

/// A request that is only "open <site>" (optionally "on <browser>", "in a tab", "the tab").
pub fn parse_open_site(text: &str) -> Option<OpenSite> {
    static OPEN: OnceLock<Regex> = OnceLock::new();
    let t = normalize(text).to_lowercase().replace(" dot ", ".");
    let r = re(
        &OPEN,
        r"^(?:open up|open|go to|switch to|show|bring up|take me to|launch)(?: the)? ([a-z0-9][a-z0-9-]*(?:\.[a-z]{2,6})?)(?: (?:site|website|page|tab))?(?: (?:on|in) (?:the |my )?([a-z]{3,16})(?: browser)?)?(?: (?:in a tab|in the tab|which is already open(?: in a tab)?))?$",
    );
    let c = r.captures(&t)?;
    let word = c[1].to_string();
    let browser = c
        .get(2)
        .map(|m| m.as_str().to_string())
        .filter(|b| nf_core_types::is_browser(b));
    if c.get(2).is_some() && browser.is_none() {
        return None;
    }
    let (name, host) = match word.split_once('.') {
        Some((n, tld)) => (n.to_string(), Some(format!("{n}.{tld}"))),
        None => (word.clone(), None),
    };
    Some(OpenSite {
        name,
        host,
        browser,
    })
}

/// What "close ..." names when System Settings may be what is meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseTarget {
    /// "settings", "system settings", "the settings tab".
    Settings,
    /// A pane name ("wifi", "bluetooth", "display") with the word "close".
    Pane(String),
}

/// "Close Wi-Fi", "close the settings tab", "close system settings". Never "turn off wifi".
pub fn parse_close_target(text: &str) -> Option<CloseTarget> {
    static CLOSE: OnceLock<Regex> = OnceLock::new();
    let t = normalize(text).to_lowercase();
    let r = re(
        &CLOSE,
        r"^(?:close|shut|dismiss|exit|get out of|quit)(?: out of)?(?: the| this| my)? ([a-z0-9][a-z0-9 ]{1,30}?)(?: (?:tab|window|pane|page|panel|screen|app|settings pane))?$",
    );
    let c = r.captures(&t)?;
    let name = c[1].trim();
    // A pane name is short; "the other window of safari" is a window request of its own.
    if name.split_whitespace().count() > 3
        || name.split_whitespace().any(|w| {
            matches!(
                w,
                "other" | "another" | "window" | "windows" | "of" | "all" | "every"
            )
        })
    {
        return None;
    }
    match name {
        "settings" | "system settings" | "setting" | "system preferences" | "preferences"
        | "mac settings" => Some(CloseTarget::Settings),
        "tab" | "window" | "this" | "that" | "it" | "app" | "all" => None,
        n => Some(CloseTarget::Pane(n.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extents_from_the_demo_log() {
        use Extent::*;
        for (s, e) in [
            ("Yeah, scroll scroll up all to the top.", Top),
            ("Scroll down all the way down.", Bottom),
            ("Uh take it all the way up right now.", Top),
            ("scroll to the bottom", Bottom),
            ("Could you please scroll all the way down?", Bottom),
            ("go to the top of the page", Top),
            ("It didn't go all the way down, it just went once.", Bottom),
            ("it did not go all the way up", Top),
            ("take me all the way down to the end", Bottom),
            ("go all the way up till the ceiling", Top),
            ("scroll down until the floor", Bottom),
        ] {
            assert_eq!(parse_extent(s), Some(e), "{s}");
        }
    }

    #[test]
    fn named_panes_in_scroll_requests() {
        use PaneRole::*;
        let p = |t: &str| parse_pane_scroll(t).map(|x| (x.dir, x.pane));
        assert_eq!(p("Scroll up the chat."), Some((-1, Main)));
        assert_eq!(p("scroll up the contacts"), Some((-1, List)));
        assert_eq!(p("Or scroll up the names."), Some((-1, List)));
        assert_eq!(p("scroll the chat list down"), Some((1, List)));
        assert_eq!(p("could you scroll down in the sidebar"), Some((1, List)));
        assert_eq!(p("scroll down the conversation please"), Some((1, Main)));
        // the last request wins, and a negated one is not a request
        assert_eq!(
            p("Scroll up the contacts so that I can see. I'm not asking to scroll that, I'm asking you to scroll up the chats."),
            Some((-1, List))
        );
        assert_eq!(
            p("scroll up the chats, no wait I'm not asking to scroll down the conversation"),
            Some((-1, List))
        );
        // a named pane with no direction scrolls down (the 2026-12-21 WhatsApp demo sent it to the planner)
        assert_eq!(p("scroll the chats"), Some((1, List)));
        assert_eq!(
            p("could you scroll through the contacts for me"),
            Some((1, List))
        );
        assert_eq!(p("scroll the conversation"), Some((1, Main)));
        assert_eq!(p("scroll the channels"), Some((1, List)));
        assert_eq!(p("scroll up in the in the contacts"), Some((-1, List)));
        assert_eq!(p("scroll up right now at the same point"), Some((-1, Same)));
        assert_eq!(p("now scroll down in that same place"), Some((1, Same)));
        assert_eq!(p("scroll up the inbox"), Some((-1, List)));
        assert_eq!(p("scroll the folders down"), Some((1, List)));
        // a negated one is still not a request
        assert_eq!(p("I'm not asking you to scroll the chats"), None);
        // no pane, a plain scroll: not this parser's
        assert_eq!(p("scroll down"), None);
        assert_eq!(p("scroll up the page"), None);
    }

    #[test]
    fn media_view_requests() {
        for t in [
            "Could you please maximize the video ongoing there?",
            "make the video full screen",
            "full screen the player",
            "go fullscreen on this video",
            "make the movie bigger",
            "enlarge the video",
            "expand the stream",
            "put the trailer in full screen",
        ] {
            assert_eq!(parse_media_view(t), Some(MediaView::Enter), "{t}");
        }
        for t in [
            "exit full screen",
            "leave fullscreen",
            "get out of full screen on the video",
        ] {
            assert_eq!(parse_media_view(t), Some(MediaView::Exit), "{t}");
        }
        for t in [
            "maximize the window",
            "maximize this",
            "make the text bigger",
            "the video is nice",
            "open the video app",
        ] {
            assert_eq!(parse_media_view(t), None, "{t}");
        }
    }

    #[test]
    fn remarks_and_plain_scrolls_are_not_extents() {
        for s in [
            "Okay, it did. It it could go all the way up here. I didn't understand.",
            "scroll down",
            "scroll up a bit",
            "scroll down 5",
            "the page has a top and a bottom",
            "I was at the top",
        ] {
            assert_eq!(parse_extent(s), None, "{s}");
        }
    }

    #[test]
    fn tab_by_place_wins_inside_long_sentences() {
        let r = parse_tab_request("Uh I meant open uh x dot com on Comet browser, which is already open in a tab, could you open the last tab on comet browser?").unwrap();
        assert_eq!(r.tab, TabRef::Last);
        assert_eq!(r.browser.as_deref(), Some("comet"));
        let r = parse_tab_request("Okay, it didn't open any last tab on comment browser. I'm asking it to open the l last tab on comment browser, the last one, the rightmost.").unwrap();
        assert_eq!(r.tab, TabRef::Last);
        let r = parse_tab_request("Could you please open the third tab on Comet Browser?").unwrap();
        assert_eq!(r.tab, TabRef::Index(3));
        assert_eq!(
            parse_tab_request("go to the second tab").unwrap().tab,
            TabRef::Index(2)
        );
        assert_eq!(
            parse_tab_request("open tab 4").unwrap().tab,
            TabRef::Index(4)
        );
    }

    #[test]
    fn tab_by_title() {
        let r = parse_tab_request("It's a l that's a bit of stretch, I guess. Okay, uh could you please open Comic Verse tab.").unwrap();
        assert_eq!(r.tab, TabRef::Title("comic verse".into()));
        assert_eq!(
            parse_tab_request("switch to the youtube tab on chrome")
                .unwrap()
                .tab,
            TabRef::Title("youtube".into())
        );
        assert_eq!(
            parse_tab_request("open the comicverse tab").unwrap().tab,
            TabRef::Title("comicverse".into())
        );
    }

    #[test]
    fn not_tab_requests() {
        for s in [
            "open a new tab",
            "open the next tab",
            "close the last tab",
            "open Safari",
            "open in a tab",
            "what is a tab",
        ] {
            assert_eq!(parse_tab_request(s), None, "{s}");
        }
    }

    #[test]
    fn open_x_is_a_site_not_xcode() {
        let o = parse_open_site("open X").unwrap();
        assert_eq!(
            (o.name.as_str(), o.host.as_deref(), o.browser.clone()),
            ("x", None, None)
        );
        let o = parse_open_site("Okay, please open x.com").unwrap();
        assert_eq!(o.host.as_deref(), Some("x.com"));
        let o = parse_open_site("open x dot com on Comet browser").unwrap();
        assert_eq!(o.host.as_deref(), Some("x.com"));
        assert_eq!(o.browser.as_deref(), Some("comet"));
        assert_eq!(
            parse_open_site("open X on Comet")
                .unwrap()
                .browser
                .as_deref(),
            Some("comet")
        );
        // No site is renamed: the name is what was said.
        assert_eq!(parse_open_site("open twitter").unwrap().name, "twitter");
        assert_eq!(parse_open_site("open reddit").unwrap().name, "reddit");
        assert_eq!(parse_open_site("open x on the moon"), None);
    }

    #[test]
    fn close_targets() {
        assert_eq!(
            parse_close_target("Could you please close Wi Fi?"),
            Some(CloseTarget::Pane("wifi".into()))
        );
        assert_eq!(
            parse_close_target("Could you please close the settings tab?"),
            Some(CloseTarget::Settings)
        );
        assert_eq!(
            parse_close_target("close system settings"),
            Some(CloseTarget::Settings)
        );
        assert_eq!(parse_close_target("close this tab"), None);
        assert_eq!(parse_close_target("turn off wifi"), None);
        assert_eq!(parse_close_target("close the window"), None);
    }
}

//! The table of search sources. Adding a source is one entry in [`TABLE`].

use super::detect::{OpenEnded, Verb};
use super::Kind;
use crate::post::Post;
use crate::unit::UnitAction;
use nf_core_types::ToolCall;
use serde_json::json;

/// Where results come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A site's search results page: `{q}` in the template is the encoded query.
    Url(&'static str),
    /// A search box inside an app: focus the app, press `find`, type the query, press return.
    InApp {
        /// App name.
        app: &'static str,
        /// Chord that puts the cursor in the search box.
        find: &'static str,
    },
    /// Local files by name (`file_search`).
    Files,
}

/// How the result list is written in the accessibility tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleFmt {
    /// The label is the title; text after `" | "` is the source.
    Plain,
    /// `Title 12 minutes, 3 seconds by Channel 3.2M views 1 month ago`.
    ByChannel,
    /// `Sender | Subject | preview`.
    SenderFirst,
}

/// How to read the candidates of a results screen.
#[derive(Debug, Clone, Copy)]
pub struct Reader {
    /// Roles of result rows.
    pub roles: &'static [&'static str],
    /// How a row label splits into title and source.
    pub fmt: TitleFmt,
    /// Shortest title, in words.
    pub min_words: usize,
    /// Labels (lowercase prefixes) of page furniture that are not results.
    pub skip: &'static [&'static str],
}

/// One search source.
#[derive(Debug, Clone, Copy)]
pub struct Adapter {
    /// Short id.
    pub id: &'static str,
    /// Spoken names ("on youtube").
    pub names: &'static [&'static str],
    /// Kinds this source is the default for.
    pub kinds: &'static [Kind],
    /// What its candidates are.
    pub kind: Kind,
    /// How to search it.
    pub source: Source,
    /// How to read its results.
    pub reader: Reader,
}

const WEB: Reader = Reader {
    roles: &["Link", "Heading", "Hyperlink"],
    fmt: TitleFmt::Plain,
    min_words: 3,
    skip: &[
        "skip", "sign in", "log in", "home", "menu", "settings", "images", "videos", "news",
        "maps", "shopping", "more", "tools", "next", "previous", "cart", "account", "help",
        "feedback", "privacy", "terms",
    ],
};
const VIDEO: Reader = Reader {
    roles: &["Link", "Heading", "Group", "ListItem", "Cell"],
    fmt: TitleFmt::ByChannel,
    min_words: 3,
    skip: &[
        "skip",
        "sign in",
        "home",
        "shorts",
        "subscriptions",
        "you",
        "history",
        "filters",
        "guide",
        "search",
        "create",
        "notifications",
        "all",
        "next",
        "previous",
    ],
};
const APP_ROWS: Reader = Reader {
    roles: &["Row", "Cell", "ListItem", "Button", "Group"],
    fmt: TitleFmt::SenderFirst,
    min_words: 1,
    skip: &["search", "new", "sidebar", "filter", "all", "toolbar"],
};
const SETTINGS_ROWS: Reader = Reader {
    roles: &["Row", "Cell", "ListItem", "Button", "StaticText"],
    fmt: TitleFmt::Plain,
    min_words: 1,
    skip: &["search", "sidebar", "back", "forward"],
};
const NO_AX: Reader = Reader {
    roles: &[],
    fmt: TitleFmt::Plain,
    min_words: 1,
    skip: &[],
};

/// Every source. To add one, add a row.
pub static TABLE: &[Adapter] = &[
    Adapter {
        id: "youtube",
        names: &["youtube", "you tube"],
        kinds: &[Kind::Video, Kind::Song],
        kind: Kind::Video,
        source: Source::Url("https://www.youtube.com/results?search_query={q}"),
        reader: VIDEO,
    },
    Adapter {
        id: "spotify",
        names: &["spotify"],
        kinds: &[],
        kind: Kind::Song,
        source: Source::Url("https://open.spotify.com/search/{q}"),
        reader: WEB,
    },
    Adapter {
        id: "amazon",
        names: &["amazon"],
        kinds: &[Kind::Product],
        kind: Kind::Product,
        source: Source::Url("https://www.amazon.in/s?k={q}"),
        reader: WEB,
    },
    Adapter {
        id: "maps",
        names: &["maps", "google maps"],
        kinds: &[Kind::Place],
        kind: Kind::Place,
        source: Source::Url("https://www.google.com/maps/search/{q}"),
        reader: WEB,
    },
    Adapter {
        id: "wikipedia",
        names: &["wikipedia", "wiki"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://en.wikipedia.org/w/index.php?search={q}"),
        reader: WEB,
    },
    Adapter {
        id: "github",
        names: &["github"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://github.com/search?q={q}&type=repositories"),
        reader: WEB,
    },
    Adapter {
        id: "reddit",
        names: &["reddit"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://www.reddit.com/search/?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "x",
        names: &["x", "twitter", "x dot com"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://x.com/search?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "linkedin",
        names: &["linkedin", "linked in"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://www.linkedin.com/search/results/all/?keywords={q}"),
        reader: WEB,
    },
    Adapter {
        id: "imdb",
        names: &["imdb"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://www.imdb.com/find/?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "stackoverflow",
        names: &["stack overflow", "stackoverflow"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://stackoverflow.com/search?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "flipkart",
        names: &["flipkart"],
        kinds: &[],
        kind: Kind::Product,
        source: Source::Url("https://www.flipkart.com/search?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "ebay",
        names: &["ebay"],
        kinds: &[],
        kind: Kind::Product,
        source: Source::Url("https://www.ebay.com/sch/i.html?_nkw={q}"),
        reader: WEB,
    },
    Adapter {
        id: "soundcloud",
        names: &["soundcloud"],
        kinds: &[],
        kind: Kind::Song,
        source: Source::Url("https://soundcloud.com/search?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "twitch",
        names: &["twitch"],
        kinds: &[],
        kind: Kind::Video,
        source: Source::Url("https://www.twitch.tv/search?term={q}"),
        reader: WEB,
    },
    Adapter {
        id: "pinterest",
        names: &["pinterest"],
        kinds: &[],
        kind: Kind::Photo,
        source: Source::Url("https://www.pinterest.com/search/pins/?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "scholar",
        names: &["google scholar", "scholar"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::Url("https://scholar.google.com/scholar?q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "images",
        names: &["google images", "images"],
        kinds: &[],
        kind: Kind::Photo,
        source: Source::Url("https://www.google.com/search?tbm=isch&q={q}"),
        reader: WEB,
    },
    Adapter {
        id: "mail",
        names: &["mail", "apple mail", "my mail", "my email", "email"],
        kinds: &[Kind::Email],
        kind: Kind::Email,
        source: Source::InApp {
            app: "Mail",
            find: "cmd+opt+f",
        },
        reader: APP_ROWS,
    },
    Adapter {
        id: "messages",
        names: &["messages", "imessage"],
        kinds: &[],
        kind: Kind::Message,
        source: Source::InApp {
            app: "Messages",
            find: "cmd+f",
        },
        reader: APP_ROWS,
    },
    Adapter {
        id: "whatsapp",
        names: &["whatsapp", "whats app"],
        kinds: &[Kind::Message],
        kind: Kind::Message,
        source: Source::InApp {
            app: "WhatsApp",
            find: "cmd+f",
        },
        reader: APP_ROWS,
    },
    Adapter {
        id: "notes",
        names: &["notes", "apple notes"],
        kinds: &[],
        kind: Kind::Page,
        source: Source::InApp {
            app: "Notes",
            find: "cmd+opt+f",
        },
        reader: APP_ROWS,
    },
    Adapter {
        id: "music",
        names: &["music", "apple music"],
        kinds: &[],
        kind: Kind::Song,
        source: Source::InApp {
            app: "Music",
            find: "cmd+f",
        },
        reader: APP_ROWS,
    },
    Adapter {
        id: "settings",
        names: &["settings", "system settings", "preferences"],
        kinds: &[Kind::Setting],
        kind: Kind::Setting,
        source: Source::InApp {
            app: "System Settings",
            find: "cmd+f",
        },
        reader: SETTINGS_ROWS,
    },
    Adapter {
        id: "files",
        names: &[
            "finder",
            "files",
            "my files",
            "spotlight",
            "my computer",
            "downloads",
        ],
        kinds: &[Kind::File, Kind::Photo],
        kind: Kind::File,
        source: Source::Files,
        reader: NO_AX,
    },
    Adapter {
        id: "google",
        names: &[
            "google",
            "the web",
            "web",
            "the internet",
            "bing",
            "duckduckgo",
        ],
        kinds: &[Kind::Page],
        kind: Kind::Page,
        source: Source::Url("https://www.google.com/search?q={q}"),
        reader: WEB,
    },
];

/// Every spoken source name, for the detector.
pub fn site_names() -> Vec<&'static str> {
    TABLE.iter().flat_map(|a| a.names.iter().copied()).collect()
}

/// The source for a request: the one named, else the default for the kind of thing, else YouTube
/// for something to play, else the web.
pub fn adapter_for(oe: &OpenEnded) -> &'static Adapter {
    if let Some(s) = &oe.site {
        if let Some(a) = TABLE.iter().find(|a| a.names.contains(&s.as_str())) {
            return a;
        }
    }
    // A named site with no row of its own: the web search, limited to that site.
    if oe.site_host.is_some() {
        if let Some(a) = TABLE.iter().find(|a| a.id == "google") {
            return a;
        }
    }
    if let Some(k) = oe.kind {
        if let Some(a) = TABLE.iter().find(|a| a.kinds.contains(&k)) {
            return a;
        }
    }
    let id = if oe.verb == Verb::Play {
        "youtube"
    } else {
        "google"
    };
    TABLE.iter().find(|a| a.id == id).unwrap_or(&TABLE[0])
}

/// Percent-encode a query for a URL (space becomes `+`).
pub fn encode(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The address of the results page of a URL source.
pub fn results_url(template: &str, query: &str) -> String {
    template.replace("{q}", &encode(query))
}

/// The host and path prefix of a URL template, for the "page is showing" check.
fn host_part(url: &str) -> String {
    let u = url.split("://").nth(1).unwrap_or(url);
    let u = u.trim_start_matches("www.");
    u.split(['?', '#'])
        .next()
        .unwrap_or(u)
        .trim_end_matches('/')
        .to_string()
}

/// The verified steps that put the results on screen. `Source::Files` has none: the tool returns
/// the list itself.
pub fn plan(a: &Adapter, query: &str) -> Vec<UnitAction> {
    match a.source {
        Source::Url(t) => {
            let url = results_url(t, query);
            let mut u =
                UnitAction::from_call(ToolCall::new("browser_open_url", json!({ "url": url })));
            u.posts = vec![Post::UrlOrNewTab(host_part(&url))];
            u.say = format!("search {} for {query}", a.id);
            vec![u]
        }
        Source::InApp { app, find } => {
            let focus = UnitAction::from_call(ToolCall::new("app_focus", json!({ "app": app })));
            let mut open_find =
                UnitAction::from_call(ToolCall::new("ui_key", json!({ "chord": find })));
            open_find.say = format!("start a search in {app}");
            let type_q = UnitAction::from_call(ToolCall::new("ui_type", json!({ "text": query })));
            let mut go =
                UnitAction::from_call(ToolCall::new("ui_key", json!({ "chord": "return" })));
            go.say = format!("search {app}");
            vec![focus, open_find, type_q, go]
        }
        Source::Files => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::detect::detect;

    fn adapter(t: &str) -> &'static str {
        let names = site_names();
        let oe = detect(t, &names, &|_| false).unwrap();
        adapter_for(&oe).id
    }

    #[test]
    fn the_source_follows_the_name_then_the_kind() {
        assert_eq!(adapter("open the video of rain sounds"), "youtube");
        assert_eq!(
            adapter("play that song by Arijit Singh on spotify"),
            "spotify"
        );
        assert_eq!(adapter("find the cheapest charger"), "amazon");
        assert_eq!(
            adapter("open the email from my professor about the deadline"),
            "mail"
        );
        assert_eq!(adapter("open the PDF I downloaded yesterday"), "files");
        assert_eq!(adapter("find a cafe nearby"), "maps");
        assert_eq!(adapter("open the settings for night mode"), "settings");
        assert_eq!(adapter("play some jazz music for studying"), "youtube");
        assert_eq!(
            adapter("find the page about the rust borrow checker"),
            "google"
        );
    }

    #[test]
    fn urls_are_encoded() {
        assert_eq!(
            results_url(
                "https://www.youtube.com/results?search_query={q}",
                "speed 1 million & more"
            ),
            "https://www.youtube.com/results?search_query=speed+1+million+%26+more"
        );
    }

    #[test]
    fn an_in_app_search_is_four_verified_steps() {
        let a = TABLE.iter().find(|a| a.id == "mail").unwrap();
        assert_eq!(plan(a, "professor deadline").len(), 4);
        let y = TABLE.iter().find(|a| a.id == "youtube").unwrap();
        let p = plan(y, "x y");
        assert_eq!(p.len(), 1);
        assert!(p[0].posts.iter().any(|p| matches!(p, Post::UrlOrNewTab(_))));
    }

    #[test]
    fn every_entry_has_a_name_and_ids_are_unique() {
        let mut ids: Vec<_> = TABLE.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), TABLE.len());
        assert!(TABLE.iter().all(|a| !a.names.is_empty()));
    }
}

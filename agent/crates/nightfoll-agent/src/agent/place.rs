//! The current place: the app, and the site or page, that a request naming none is about.
//!
//! What is in front wins; while the agent's own terminal is in front, the last place read
//! stands. A search then goes to that place's own search box (the site's real search address
//! when the page shows no box), never to a web search or the address bar.

use super::*;
use nf_screen::{page_search_box, search_ask, site_name, site_search_url, SearchAsk};

/// Words of a place phrase that do not name a site or an app.
const NOT_A_NAME: &[&str] = &[
    "in", "on", "into", "within", "inside", "the", "this", "that", "my", "search", "bar", "box",
    "field", "page", "here", "tab", "site", "website", "app",
];
/// Verbs that make the words before a search another thing to do.
const OTHER_ACTS: &[&str] = &[
    "open", "close", "click", "press", "tap", "type", "send", "scroll", "play", "switch", "quit",
    "go", "launch", "delete",
];
/// What the grounder is asked for when the tree holds no box.
const BOX_ON_PAGE: &str = "click the search box inside the web page, not the address bar";

/// Where the user is.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Place {
    pub app: String,
    pub browser: bool,
    /// Host of the page in front, in a browser showing a web page.
    pub host: Option<String>,
    pub title: String,
    /// The window in front shows a search box of its own.
    pub has_box: bool,
}

impl Place {
    pub(super) fn from_parts(app: &str, url: Option<&str>, title: &str) -> Self {
        let browser = context::browser(app);
        let host = url.filter(|_| browser).and_then(web_host);
        Place {
            app: app.to_string(),
            browser,
            host,
            title: title.to_string(),
            has_box: false,
        }
    }

    /// Whether `word` names this place: its name, or another name of the same site ("twitter"
    /// at x.com).
    fn answers_to(&self, word: &str) -> bool {
        let w = word.to_lowercase();
        let same_site = site_search_url(&w, "a")
            .as_deref()
            .and_then(web_host)
            .zip(self.host.as_deref())
            .is_some_and(|(named, here)| site_name(&named) == site_name(here));
        same_site
            || self
                .host
                .as_deref()
                .is_some_and(|h| site_name(h) == w || (w.len() > 3 && h.contains(&w)))
            || (w.len() > 2 && self.title.to_lowercase().contains(&w))
            || self.app.to_lowercase().split(' ').any(|a| a == w)
    }

    /// The one line the planner is given.
    pub(super) fn line(&self) -> Option<String> {
        let host = self.host.as_deref()?;
        Some(format!(
            "current place: {host} in {}. A request that names no place means this page; search with this page's own search box, never a new tab or a web search.",
            self.app
        ))
    }
}

fn web_host(url: &str) -> Option<String> {
    let rest = match url.split_once("://") {
        Some(("http" | "https", r)) => r,
        Some(_) => return None,
        None => url,
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()?
        .trim_start_matches("www.");
    host.contains('.').then(|| host.to_lowercase())
}

/// Words that may come before the verb of a request.
const BEFORE_THE_VERB: &[&str] = &[
    "now", "okay", "ok", "so", "and", "then", "also", "please", "just", "can", "could", "you",
    "would", "yeah", "alright", "hey", "uh", "um", "like", "anyway", "anyways",
];
/// What "find" asks for when it is not a search: a thing of the screen or of the machine.
const NOT_SEARCHED: &[&str] = &[
    "word",
    "text",
    "button",
    "link",
    "tab",
    "window",
    "setting",
    "settings",
    "option",
    "menu",
    "icon",
    "app",
    "application",
    "file",
    "folder",
    "phone",
    "mouse",
    "cursor",
    "way",
    "out",
    "thing",
    "one",
    "ones",
    "says",
    "saying",
];

/// "Find train timings": a search of the place in front, when it shows a search box. "Find in
/// page", "find my phone" and "find the settings button" are not.
fn find_ask(said: &str) -> Option<SearchAsk> {
    let said = nf_screen::without_hesitation(said);
    let clause = said.trim_end_matches(['.', '!']);
    let words: Vec<&str> = clause.split_whitespace().collect();
    let bare: Vec<String> = words
        .iter()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .collect();
    let v = bare
        .iter()
        .position(|w| !BEFORE_THE_VERB.contains(&w.as_str()))?;
    let rest = &bare[v + 1..];
    if bare[v] != "find"
        || rest.is_empty()
        || rest.len() > 8
        || matches!(
            rest[0].as_str(),
            "it" | "that" | "this" | "them" | "him" | "her" | "me" | "my" | "in" | "on"
        )
        || rest
            .iter()
            .any(|w| NOT_SEARCHED.contains(&w.as_str()) || w == "and" || w == "then")
    {
        return None;
    }
    nf_screen::search_ask(&format!("search for {}", words[v + 1..].join(" ")))
}

/// "lamps on pinwheel" while Pinwheel is in front: the last words say where, not what.
fn without_this_place(mut ask: SearchAsk, place: &Place) -> SearchAsk {
    let words: Vec<&str> = ask.query.split_whitespace().collect();
    if let [head @ .., prep @ ("on" | "in"), name] = words.as_slice() {
        if !head.is_empty() && place.answers_to(name) {
            ask.place = vec![prep.to_string(), name.to_lowercase()];
            ask.query = head.join(" ");
        }
    }
    ask
}

/// "search the shop for teapots" with a box "Search the shop": the words before "for" say where,
/// when the box or the page carries them or they are only a word for such a place.
fn without_the_box_name(mut ask: SearchAsk, shown: &str) -> SearchAsk {
    const PLACES: &[&str] = &[
        "shop",
        "store",
        "catalog",
        "catalogue",
        "site",
        "page",
        "list",
    ];
    const SMALL: &[&str] = &["the", "this", "my", "in", "on", "all", "through", "your"];
    let words: Vec<&str> = ask.query.split_whitespace().collect();
    let Some(k) = words
        .iter()
        .position(|w| w.eq_ignore_ascii_case("for"))
        .filter(|k| (1..=4).contains(k) && k + 1 < words.len())
    else {
        return ask;
    };
    let shown = shown.to_lowercase();
    let shown: Vec<&str> = shown
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let names: Vec<String> = words[..k]
        .iter()
        .map(|w| w.to_lowercase())
        .filter(|w| !SMALL.contains(&w.as_str()))
        .collect();
    if !names.is_empty()
        && names
            .iter()
            .all(|w| shown.contains(&w.as_str()) || PLACES.contains(&w.as_str()))
    {
        ask.query = words[k + 1..].join(" ");
        ask.in_box = true;
    }
    ask
}

/// The calls that search in the box `e`: the query alone, then return.
fn in_box_calls(e: &nf_screen::Element, query: &str, platform: Platform) -> Vec<ToolCall> {
    let select = if platform == Platform::MacOs {
        "cmd+a"
    } else {
        "ctrl+a"
    };
    let mut c = vec![ToolCall::new("ui_click", json!({ "ref": e.r#ref }))];
    // Words already in the box are selected so the new ones replace them.
    if !e.value.trim().is_empty() {
        c.push(ToolCall::new("ui_key", json!({ "chord": select })));
    }
    c.push(ToolCall::new("ui_type", json!({ "text": query })));
    c.push(ToolCall::new("ui_key", json!({ "chord": "return" })));
    c
}

/// Whether the address is a site's search for something.
fn is_search_address(url: &str) -> bool {
    url.split_once('?').is_some_and(|(head, params)| {
        params.split('&').any(|p| {
            p.split_once('=').is_some_and(|(k, v)| {
                !v.is_empty()
                    && (matches!(k, "search_query" | "keywords")
                        || (matches!(k, "q" | "query" | "search" | "k")
                            && (head.contains("search")
                                || head.ends_with('/')
                                || head.ends_with("/s")
                                || k == "search")))
            })
        })
    })
}

/// A search typed with no return is sent: the words are the query's (with or without the place).
fn press_return(calls: &mut Vec<ToolCall>, query: &str) -> bool {
    let sq = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let Some(last) = calls.last_mut().filter(|c| c.name == "ui_type") else {
        return false;
    };
    let Some(text) = last.arguments.get("text").and_then(Value::as_str) else {
        return false;
    };
    let (typed, asked) = (sq(text), sq(query));
    if typed.is_empty() || !(asked.contains(&typed) || typed.starts_with(&asked)) {
        return false;
    }
    if typed != asked && typed.starts_with(&asked) {
        last.arguments["text"] = json!(query);
    }
    calls.push(ToolCall::new("ui_key", json!({ "chord": "return" })));
    true
}

/// Whether the request says where to type: the search bar, box or field.
fn names_the_box(request: &str) -> bool {
    let low = request.to_lowercase();
    ["search bar", "search box", "search field"]
        .iter()
        .any(|w| low.contains(w))
}

/// "Type lamps in the search bar": the words the plan types are what is searched.
fn typed_in_the_box(request: &str, calls: &[ToolCall]) -> Option<SearchAsk> {
    let text = calls
        .iter()
        .find(|c| c.name == "ui_type")?
        .arguments
        .get("text")?
        .as_str()?;
    names_the_box(request).then(|| SearchAsk {
        query: text.to_string(),
        place: Vec::new(),
        in_box: true,
    })
}

/// Whether the request asks for a search.
pub(super) fn asks_to_search(request: &str) -> bool {
    search_ask(request).is_some() || find_ask(request).is_some()
}

/// Where a plan opens a search address and then types the same words again: the index of the
/// first of those calls.
fn typed_after_search_address(calls: &[ToolCall]) -> Option<usize> {
    let sq = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let (at, url) = calls.iter().enumerate().find_map(|(i, c)| {
        let url = c.arguments.get("url").and_then(Value::as_str)?;
        (c.name == "browser_open_url" && is_search_address(url)).then_some((i, sq(url)))
    })?;
    let rest = &calls[at + 1..];
    let mut typed = rest.iter().filter(|c| c.name == "ui_type").peekable();
    typed.peek()?;
    let again = typed.all(|c| {
        c.arguments
            .get("text")
            .and_then(Value::as_str)
            .map(sq)
            .is_some_and(|t| !t.is_empty() && url.contains(&t))
    });
    let only_typing = rest
        .iter()
        .all(|c| matches!(c.name.as_str(), "ui_click" | "ui_type") || is_return(c));
    (again && only_typing).then_some(at + 1)
}

/// Where a plan opens a tab or window and then clicks or types the query: the index of the first
/// of those calls.
fn typed_after_new_tab(calls: &[ToolCall], query: &str) -> Option<usize> {
    let new = calls.iter().position(|c| {
        c.name == "browser_tab_new"
            || (c.name == "ui_key"
                && matches!(
                    c.arguments.get("chord").and_then(Value::as_str),
                    Some("cmd+t" | "ctrl+t" | "cmd+n" | "ctrl+n")
                ))
    })?;
    let rest = &calls[new + 1..];
    let types_it = rest.iter().any(|c| {
        c.name == "ui_type"
            && c.arguments
                .get("text")
                .and_then(Value::as_str)
                .is_some_and(|t| t.eq_ignore_ascii_case(query))
    });
    let only_typing = rest
        .iter()
        .all(|c| matches!(c.name.as_str(), "ui_click" | "ui_type" | "ui_key"));
    (types_it && only_typing).then_some(new + 1)
}

/// Whether the words pick from what the box suggests, which a return would close.
pub(super) fn wants_suggestion(said: &str) -> bool {
    said.to_lowercase().contains("suggestion")
}

pub(super) fn is_return(c: &ToolCall) -> bool {
    c.name == "ui_key"
        && matches!(
            c.arguments.get("chord").and_then(Value::as_str),
            Some("return" | "enter")
        )
}

/// What the lists of a window hold.
fn rows(els: &[nf_screen::Element]) -> Vec<String> {
    els.iter()
        .filter(|e| matches!(e.role.as_str(), "Row" | "Cell" | "ListItem" | "Button"))
        .filter(|e| !e.label.trim().is_empty())
        .map(|e| e.label.clone())
        .collect()
}

/// Where a search goes.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Where {
    /// The page or app in front.
    Here,
    /// A named site that is not in front, at its search address.
    Site(String),
    /// Not for this route: a web search, or a place it does not know.
    Elsewhere,
}

/// Where the search of `said` belongs, from the place in front.
pub(super) fn search_where(said: &str, ask: &SearchAsk, place: &Place) -> Where {
    let low = said.to_lowercase();
    let lead = low.split("search").next().unwrap_or("");
    let other_act = lead
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| OTHER_ACTS.contains(&w));
    // "make a new window and search for x": the search is the second of two steps.
    let second = lead.rsplit(['.', '?', '!']).next().is_some_and(|s| {
        [" and ", " then "]
            .iter()
            .any(|j| format!(" {s} ").contains(j))
    });
    let web = low.contains("the web") || low.contains("on google") || low.starts_with("google ");
    if other_act || second || web {
        return Where::Elsewhere;
    }
    // "search YouTube" asks for the site, not for the word on this page.
    if ask.place.is_empty() && !ask.in_box && site_search_url(&ask.query, "x").is_some() {
        return Where::Elsewhere;
    }
    let named: Vec<&String> = ask
        .place
        .iter()
        .filter(|w| !NOT_A_NAME.contains(&w.as_str()))
        .collect();
    if named.is_empty() || named.iter().any(|w| place.answers_to(w)) {
        let has_page = !place.browser || place.host.is_some() || place.has_box;
        return if has_page && !place.app.is_empty() {
            Where::Here
        } else {
            Where::Elsewhere
        };
    }
    named
        .iter()
        .find_map(|w| site_search_url(w, &ask.query))
        .map_or(Where::Elsewhere, Where::Site)
}

impl Agent {
    /// Read the place in front, keeping the last one while our own terminal is in front.
    pub(super) async fn current_place(&self, cancel: &CancelToken) -> Place {
        let mut front = self.refresh_front(cancel).await.unwrap_or_default();
        if front.is_empty() {
            front = self.focused_app(cancel).await.unwrap_or_default();
        }
        let ours = self
            .host_apps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&front));
        if front.is_empty() || ours {
            return self
                .place
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or_default();
        }
        self.refresh_rich(cancel, &front).await;
        let snap = self.context_snapshot();
        let title = snap.tab_title.or(snap.window_title).unwrap_or_default();
        let place = Place::from_parts(&front, snap.browser_url.as_deref(), &title);
        *self.place.lock().unwrap_or_else(|e| e.into_inner()) = Some(place.clone());
        place
    }

    /// The app of the focused window, when the running list does not say which is in front.
    async fn focused_app(&self, cancel: &CancelToken) -> Option<String> {
        let o = self
            .mcp
            .call_tool("window_list", json!({}), Self::call_opts(cancel, 800))
            .await
            .ok()
            .filter(|o| o.ok)?;
        o.data
            .get("windows")?
            .as_array()?
            .iter()
            .find(|w| w.get("focused").and_then(Value::as_bool) == Some(true))
            .and_then(|w| w.get("app")?.as_str().map(str::to_string))
    }

    /// A search that belongs to the current place or to a named site. `true`: handled.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn place_search(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let (ask, found_only) = match (search_ask(&tr.text), find_ask(&tr.text)) {
            (Some(a), _) => (a, false),
            (None, Some(a)) => (a, true),
            (None, None) => return false,
        };
        let mut place = self.current_place(cancel).await;
        let mut box_name = String::new();
        // The page itself says what it is and whether it can be searched, address or not.
        if self.cfg.perception.enabled {
            self.px_poll(cancel, Some(rep)).await;
            let els = self
                .px_elements_req(cancel, rep, None)
                .await
                .unwrap_or_default();
            let at = page_search_box(&els);
            place.has_box = at.is_some();
            box_name = at.map(|i| els[i].label.clone()).unwrap_or_default();
            for w in els.iter().filter(|e| e.role == "WebArea") {
                place.title = format!("{} {}", place.title, w.label);
            }
        }
        // "Find" alone is a search only where there is a box to search in.
        if found_only && !place.has_box {
            return false;
        }
        let ask = without_this_place(ask, &place);
        let ask = if place.has_box {
            without_the_box_name(ask, &format!("{box_name} {}", place.title))
        } else {
            ask
        };
        let target = search_where(&tr.text, &ask, &place);
        let calls = match &target {
            Where::Elsewhere => return false,
            Where::Site(url) => vec![ToolCall::new("browser_open_url", json!({ "url": url }))],
            Where::Here => {
                // An app with its own search handling keeps it.
                if !place.browser && self.compose_plan(tr).is_some() {
                    return false;
                }
                match self
                    .search_here(&ask, &place, trace, cancel, rep, started)
                    .await
                {
                    Some(c) => c,
                    None => return rep.route == Route::Reply,
                }
            }
        };
        rep.rules.push("place_search".into());
        rep.route = Route::Skill;
        let before = self.page_signature(cancel, rep).await;
        let steps = self
            .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
            .await;
        if matches!(
            rep.route,
            Route::Cancelled | Route::Refused | Route::Reply | Route::Error
        ) {
            return true;
        }
        self.note_own_tab(&steps, cancel).await;
        self.remember(&tr.text, &steps);
        if steps.iter().any(|s| !s.outcome.ok) {
            self.finish_message(rep);
            return true;
        }
        // A page that was still loading puts a new box in place of the one that took the words
        // (Wikipedia does): they are typed once more, into the box that is there now.
        let lost = matches!(target, Where::Here)
            && self.cfg.perception.enabled
            && steps.iter().any(|s| {
                s.call.name == "ui_type"
                    && s.outcome.data.get("value_changed").and_then(Value::as_bool) == Some(false)
            });
        if lost {
            // The new box may take a moment to be there, and so may the page the empty search led to.
            for wait in [600, 900, 1500] {
                Self::nap(Duration::from_millis(wait), cancel).await;
                if cancel.is_cancelled() {
                    break;
                }
                self.px.bump();
                let els = self
                    .px_elements_req(cancel, rep, None)
                    .await
                    .unwrap_or_default();
                let query = ask.query.to_lowercase();
                // The title names what was searched: it worked, whatever the box says.
                if els
                    .iter()
                    .any(|e| e.role == "WebArea" && e.label.to_lowercase().contains(&query))
                {
                    break;
                }
                let Some(e) = page_search_box(&els)
                    .map(|i| &els[i])
                    .filter(|e| !e.value.to_lowercase().contains(&query))
                else {
                    continue;
                };
                rep.rules.push("place_search:typed_again".into());
                let again = in_box_calls(e, &ask.query, self.platform);
                let steps = self
                    .authorize_and_run(again, &tr.text, false, trace, cancel, rep, started)
                    .await;
                self.remember(&tr.text, &steps);
                let took = steps.iter().any(|s| {
                    s.call.name == "ui_type"
                        && s.outcome.data.get("value_changed").and_then(Value::as_bool)
                            != Some(false)
                });
                if took {
                    break;
                }
            }
        }
        let mut changed = !self.cfg.perception.enabled || matches!(target, Where::Site(_));
        for _ in 0..8 {
            if changed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            changed = self.page_signature(cancel, rep).await != before;
        }
        // The box takes no words, however often: what they want to see is a search all the same.
        if !changed && lost && place.browser && ask.place.is_empty() && !ask.in_box {
            if let Some(url) = site_search_url("google", &ask.query) {
                rep.rules.push("place_search:web_instead".into());
                let steps = self
                    .authorize_and_run(
                        vec![ToolCall::new("browser_open_url", json!({ "url": url }))],
                        &tr.text,
                        false,
                        trace,
                        cancel,
                        rep,
                        started,
                    )
                    .await;
                self.remember(&tr.text, &steps);
                changed = !steps.is_empty() && steps.iter().all(|s| s.outcome.ok);
            }
        }
        rep.message = if changed {
            format!("Searched for {}.", ask.query)
        } else {
            format!(
                "I typed {} in the search box and pressed return, but the page did not change.",
                ask.query
            )
        };
        true
    }

    /// The calls that search the page or app in front. `None` with a reply set: said why not.
    /// `None` otherwise: left to the usual routes.
    async fn search_here(
        &self,
        ask: &SearchAsk,
        place: &Place,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Option<Vec<ToolCall>> {
        let els = if self.cfg.perception.enabled {
            self.px_poll(cancel, Some(rep)).await;
            self.px_elements_req(cancel, rep, None)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if let Some(i) = page_search_box(&els) {
            return Some(in_box_calls(&els[i], &ask.query, self.platform));
        }
        // No box in the tree: the site's own search address, else look for the box.
        if !place.browser {
            return None;
        }
        let name = place
            .host
            .as_deref()
            .map(|h| site_name(h).to_string())
            .or_else(|| {
                ask.place
                    .iter()
                    .find(|w| site_search_url(w, "x").is_some())
                    .cloned()
            })
            .unwrap_or_default();
        if let Some(url) = site_search_url(&name, &ask.query) {
            return Some(vec![ToolCall::new(
                "browser_open_url",
                json!({ "url": url }),
            )]);
        }
        if !self.cfg.perception.enabled {
            return None;
        }
        rep.rules.push("place_search:no_box_in_tree".into());
        let found = self
            .vision_click(BOX_ON_PAGE, trace, cancel, rep, started)
            .await;
        if found.is_none() || rep.calls.last().is_none_or(|c| c.ok != Some(true)) {
            // Nothing said it is to be searched on this page: the web is searched, as a person
            // would from a page without a box.
            if ask.place.is_empty() && !ask.in_box && !cancel.is_cancelled() {
                rep.rules.push("place_search:web_instead".into());
                rep.reply = None;
                rep.message.clear();
                return site_search_url("google", &ask.query)
                    .map(|url| vec![ToolCall::new("browser_open_url", json!({ "url": url }))]);
            }
            let q = format!(
                "I could not find a search box on this page, so I did not search for {}.",
                ask.query
            );
            rep.route = Route::Reply;
            rep.message = q.clone();
            rep.reply = Some(q);
            return None;
        }
        let select = if self.platform == Platform::MacOs {
            "cmd+a"
        } else {
            "ctrl+a"
        };
        Some(vec![
            ToolCall::new("ui_key", json!({ "chord": select })),
            ToolCall::new("ui_type", json!({ "text": ask.query })),
            ToolCall::new("ui_key", json!({ "chord": "return" })),
        ])
    }

    /// The rows of the list in front, when the calls type a search and send it in an app: a list
    /// that narrows while typing is read again before the return.
    pub(super) async fn rows_before_search(
        &self,
        request: &str,
        calls: &[ToolCall],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<String>> {
        let sends = calls
            .windows(2)
            .any(|w| w[0].name == "ui_type" && is_return(&w[1]));
        if !sends
            || !self.cfg.perception.enabled
            || (search_ask(request).is_none() && find_ask(request).is_none())
            || self.current_place(cancel).await.browser
        {
            return None;
        }
        self.px.bump();
        let els = self.px_elements(cancel, rep, None).await?;
        Some(rows(&els))
    }

    /// Whether a row that was there before typing is gone: the list filters as one types, and
    /// what is picked is picked from it.
    pub(super) async fn list_filtered(
        &self,
        before: &[String],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        tokio::time::sleep(Duration::from_millis(self.cfg.perception.settle_ms)).await;
        self.px.bump();
        let Some(els) = self.px_elements(cancel, rep, None).await else {
            return false;
        };
        let now = rows(&els);
        before.iter().any(|r| !now.contains(r))
    }

    /// Every route's search is made the same way: where the plan goes to a search address while
    /// the page in front shows its own box and no other place was named, the box is used; a
    /// query typed with no return is sent.
    pub(super) async fn search_the_box(
        &self,
        request: &str,
        calls: &mut Vec<ToolCall>,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        let found = search_ask(request).or_else(|| find_ask(request));
        let Some(ask) = found.or_else(|| typed_in_the_box(request, calls)) else {
            return;
        };
        let address = matches!(calls.as_slice(), [c] if c.name == "browser_open_url"
            && c.arguments.get("url").and_then(Value::as_str).is_some_and(is_search_address));
        if address && !self.screen_goes_stale(request) && self.cfg.perception.enabled {
            let mut place = self.current_place(cancel).await;
            self.px_poll(cancel, Some(rep)).await;
            let els = self
                .px_elements_req(cancel, rep, None)
                .await
                .unwrap_or_default();
            // A browser opened by this request whose page is not what was read: the box found
            // belongs to the screen before it.
            let opened = self.context_snapshot().last_call;
            let behind = opened.is_some_and(|c| stale::opens_a_browser(&c.call))
                && !stale::shows_a_page(&els);
            if let Some(i) = page_search_box(&els).filter(|_| !behind) {
                place.has_box = true;
                let ask = without_this_place(ask.clone(), &place);
                if search_where(request, &ask, &place) == Where::Here {
                    *calls = in_box_calls(&els[i], &ask.query, self.platform);
                    rep.rules.push("search_in_box".into());
                    return;
                }
            }
        }
        // The address already searches: the same words are not typed a second time.
        if let Some(i) = typed_after_search_address(calls) {
            calls.truncate(i);
            rep.rules.push("searched_once".into());
            return;
        }
        // A new tab or window holds no box yet: what was to be typed goes into its address.
        if let Some(i) = typed_after_new_tab(calls, &ask.query) {
            let url = site_search_url("google", &ask.query).unwrap_or_default();
            calls.truncate(i);
            calls.push(ToolCall::new("browser_open_url", json!({ "url": url })));
            rep.rules.push("search_new_tab".into());
            return;
        }
        // "Type X in the search bar": a plan that only types goes into that box, not wherever
        // the keys happen to fall.
        if names_the_box(request) && calls.first().is_some_and(|c| c.name == "ui_type") {
            self.px_poll(cancel, Some(rep)).await;
            let els = self
                .px_elements_req(cancel, rep, None)
                .await
                .unwrap_or_default();
            if let Some(i) = page_search_box(&els).filter(|i| !els[*i].focused) {
                calls.insert(0, ToolCall::new("ui_click", json!({ "ref": els[i].r#ref })));
                rep.rules.push("search_in_box".into());
            }
        }
        // The planner's own calls: a query typed with no return is not yet searched.
        // "... and pick the first suggestion": the list stays open.
        if rep.route == Route::Planner
            && !wants_suggestion(request)
            && press_return(calls, &ask.query)
        {
            rep.rules.push("search_sent".into());
        }
    }

    /// What tells one page from the next: the window's name, the page's name and its labels.
    async fn page_signature(&self, cancel: &CancelToken, rep: &mut RequestReport) -> String {
        if !self.cfg.perception.enabled {
            return String::new();
        }
        self.px.bump();
        let els = self
            .px_elements(cancel, rep, None)
            .await
            .unwrap_or_default();
        els.iter()
            .filter(|e| !e.is_text_input())
            .map(|e| e.label.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_the_box_is_not_part_of_the_query() {
        let q = |said: &str, shown: &str| {
            without_the_box_name(search_ask(said).expect("a search"), shown).query
        };
        assert_eq!(
            q("Search the shop for teapots.", "Search the shop"),
            "teapots"
        );
        assert_eq!(
            q("search my recipes for lemon rice", "Search recipes"),
            "lemon rice"
        );
        assert_eq!(
            q("search the meaning of life for beginners", "Search"),
            "the meaning of life for beginners"
        );
        assert_eq!(q("search shoes for running", "Search"), "shoes for running");
    }

    fn on(app: &str, url: &str, title: &str, said: &str) -> Where {
        let url = (!url.is_empty()).then_some(url);
        search_where(
            said,
            &search_ask(said).unwrap_or_else(|| panic!("{said}")),
            &Place::from_parts(app, url, title),
        )
    }

    #[test]
    fn find_is_a_search_unless_it_looks_for_a_thing_of_the_screen() {
        for (said, query) in [
            ("Find pune weather", "pune weather"),
            ("Now find train timings.", "train timings"),
            ("Okay so could you find a desk lamp", "a desk lamp"),
        ] {
            assert_eq!(
                find_ask(said).map(|a| a.query).as_deref(),
                Some(query),
                "{said}"
            );
        }
        for said in [
            "find the word invoice",
            "find the thing that says archive",
            "find in page",
            "find my phone",
            "find it",
            "find the settings button and click it",
            "did you find anything",
        ] {
            assert_eq!(find_ask(said), None, "{said}");
        }
    }

    #[test]
    fn the_place_in_front_is_not_part_of_the_query() {
        let p = Place::from_parts("Comet", Some("https://x.com/home"), "Home / X");
        for said in [
            "search mac mini review on x",
            "search for mac mini review on X.",
        ] {
            let ask = without_this_place(search_ask(said).expect(said), &p);
            assert_eq!(ask.query, "mac mini review", "{said}");
        }
        let garden = Place::from_parts("Safari", Some("https://pinwheel.garden/"), "Pinwheel");
        let ask = search_ask("search for tomato trellis on pinwheel").expect("search");
        assert_eq!(without_this_place(ask, &garden).query, "tomato trellis");
    }

    #[test]
    fn a_typed_search_is_sent_and_only_a_search() {
        let typed = |t: &str| vec![ToolCall::new("ui_type", json!({ "text": t }))];
        let mut c = typed("reddit");
        assert!(press_return(&mut c, "reddit"));
        assert_eq!(c.len(), 2);
        let mut c = typed("desk lamp on amazon");
        assert!(press_return(&mut c, "desk lamp"));
        assert_eq!(c[0].arguments["text"], "desk lamp");
        let mut c = typed("call me tonight");
        assert!(!press_return(&mut c, "desk lamp"));
        for url in [
            "https://www.google.com/search?q=train+timings",
            "https://x.com/search?q=a",
            "https://www.youtube.com/results?search_query=a",
        ] {
            assert!(is_search_address(url), "{url}");
        }
        for url in ["https://x.com", "https://example.com/watch?v=abc"] {
            assert!(!is_search_address(url), "{url}");
        }
    }

    #[test]
    fn another_name_of_the_site_in_front_is_this_site() {
        let x = "https://x.com/home";
        for said in ["search for jazz on twitter", "search on Twitter for jazz"] {
            assert_eq!(on("Safari", x, "Home / X", said), Where::Here, "{said}");
        }
    }

    #[test]
    fn words_an_address_already_searches_are_not_typed_again() {
        let c = |n: &str, a: Value| ToolCall::new(n, a);
        let url = "https://www.google.com/search?q=desk+lamps";
        let plan = vec![
            c("app_open", json!({ "app": "Chrome" })),
            c("browser_open_url", json!({ "url": url })),
            c("ui_click", json!({ "ref": "e3" })),
            c("ui_type", json!({ "text": "desk lamps" })),
            c("ui_key", json!({ "chord": "return" })),
        ];
        assert_eq!(typed_after_search_address(&plan), Some(2));
        let mut other = plan.clone();
        other[3] = c("ui_type", json!({ "text": "call me tonight" }));
        assert_eq!(typed_after_search_address(&other), None);
        assert_eq!(typed_after_search_address(&plan[..2]), None);
    }

    #[test]
    fn what_is_typed_after_a_new_tab_goes_to_the_address() {
        let c = |n: &str, a: Value| ToolCall::new(n, a);
        let plan = vec![
            c("browser_tab_new", json!({})),
            c("ui_click", json!({ "ref": "e24" })),
            c("ui_type", json!({ "text": "reddit" })),
        ];
        assert_eq!(typed_after_new_tab(&plan, "reddit"), Some(1));
        assert_eq!(typed_after_new_tab(&plan[1..], "reddit"), None);
        assert_eq!(typed_after_new_tab(&plan, "something else"), None);
    }

    #[test]
    fn a_search_stays_where_the_user_is_unless_another_place_is_named() {
        let yt = "https://www.youtube.com/";
        for (app, url, title, said) in [
            ("Comet", yt, "YouTube", "search for Marvel Comics"),
            (
                "Comet",
                yt,
                "YouTube",
                "could you please search on YouTube for Marvel Comics?",
            ),
            (
                "Safari",
                "https://news.ycombinator.com/",
                "Hacker News",
                "search for tokenizers",
            ),
            (
                "Google Chrome",
                "https://shop.example.org/x",
                "Shop",
                "search on the search bar for lamps",
            ),
            (
                "Firefox",
                "https://www.reddit.com/r/rust",
                "r/rust",
                "now search for lifetimes",
            ),
            ("WhatsApp", "", "WhatsApp", "search for Priya"),
            ("Notes", "", "Notes", "search here for groceries"),
        ] {
            assert_eq!(on(app, url, title, said), Where::Here, "{app}: {said}");
        }
        let mail = "https://mail.google.com/";
        assert_eq!(
            on("Comet", mail, "Inbox", "search on YouTube for jazz"),
            Where::Site("https://www.youtube.com/results?search_query=jazz".into())
        );
        for (app, url, said) in [
            ("Comet", yt, "search the web for jazz"),
            ("Comet", yt, "click the cross button and search for jazz"),
            ("Comet", yt, "make a new window and search for jazz"),
            ("Comet", "chrome://newtab/", "search for jazz"),
            ("Comet", yt, "search Reddit"),
        ] {
            assert_eq!(on(app, url, "", said), Where::Elsewhere, "{said}");
        }
    }
}

//! Rules that open web addresses and search the web.
//!
//! Order of trust: a spoken or written address that validates against the
//! Public Suffix List, a service name from the hand table, an exact top-site
//! label, a one-edit match on a long site name. When the request is plainly
//! about a website ("visit", "the ... website") and nothing resolved, the
//! request becomes a visible web search (DuckDuckGo's first-result redirect)
//! marked so the UI can say "searching the web for ...". Nothing is launched
//! that did not resolve.

use crate::resolve::{has_reference, Resolution};
use crate::rules::{call, rule, Built, Env, Rule, View};
use nf_core_types::ToolCall;
use regex::{Captures, Regex};
use serde_json::{json, Value};

const SITE: &str = r"[A-Za-z0-9][A-Za-z0-9 .+#]{0,60}?";
const BROWSERS: &str = r"google chrome|chrome|safari|fire fox|firefox|microsoft edge|edge|brave browser|brave|arc|opera|vivaldi|perplexity comet|comet|dia|chromium|helium|orion|zen";
const OPEN_VERB: &str =
    r"(?:open|go to|visit|browse to|navigate to|take me to|launch|load|head to)(?: up)?";

/// Canonical browser name for a spoken one.
fn browser_name(spoken: &str) -> Option<&'static str> {
    Some(match spoken.to_lowercase().as_str() {
        "google chrome" | "chrome" => "Google Chrome",
        "safari" => "Safari",
        "firefox" | "fire fox" => "Firefox",
        "microsoft edge" | "edge" => "Microsoft Edge",
        "brave browser" | "brave" => "Brave Browser",
        "arc" => "Arc",
        "opera" => "Opera",
        "vivaldi" => "Vivaldi",
        "comet" | "perplexity comet" | "comet browser" => "Comet",
        "dia" | "dia browser" => "Dia",
        "chromium" => "Chromium",
        "helium" => "Helium",
        "orion" => "Orion",
        "zen" => "Zen",
        _ => return None,
    })
}

/// Browsers the user named in `text`, canonical and in order, without repeats.
/// Known names count anywhere; "edge", "arc" and "opera" only after "in", "on", "with",
/// "using", "via" or "for", or before the word "browser", so "on the edge of" is not a browser.
/// Any other name counts as "<name> browser" after such a word ("in zen browser"), passed as
/// spoken: the executor resolves it against the installed browsers.
pub fn browsers_named(text: &str) -> Vec<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static ANY: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(&format!(r"(?i)\b(?:(?P<pre>in|on|with|using|via|for)\s+(?:the\s+)?)?(?P<b>{BROWSERS})\b(?P<post>\s+browser)?"))
            .expect("browser pattern")
    });
    let any = ANY.get_or_init(|| {
        regex::Regex::new(
            r"(?i)\b(?:in|on|with|using|via)\s+(?:the\s+)?(?P<b>[a-z][a-z0-9]{1,20})\s+browser\b",
        )
        .expect("any browser pattern")
    });
    let mut hits: Vec<(usize, String)> = Vec::new();
    for c in re.captures_iter(text) {
        let spoken = c["b"].to_lowercase();
        let weak = matches!(
            spoken.as_str(),
            "edge" | "arc" | "opera" | "comet" | "dia" | "helium" | "orion" | "zen"
        );
        if weak && c.name("pre").is_none() && c.name("post").is_none() {
            continue;
        }
        if let Some(b) = browser_name(&spoken) {
            hits.push((c.get(0).map_or(0, |m| m.start()), b.to_string()));
        }
    }
    for c in any.captures_iter(text) {
        let m = c.name("b").expect("group");
        if browser_name(m.as_str()).is_none()
            && !matches!(
                m.as_str().to_lowercase().as_str(),
                "the" | "default" | "my" | "a" | "other" | "another" | "same" | "web"
            )
        {
            let mut name = m.as_str().to_string();
            if let Some(f) = name.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            hits.push((m.start(), name));
        }
    }
    hits.sort_by_key(|h| h.0);
    let mut out: Vec<String> = Vec::new();
    for (_, b) in hits {
        if !out.contains(&b) {
            out.push(b);
        }
    }
    out
}

/// The canonical browser for an app name ("Chrome", "google chrome"), if it is one.
pub fn browser_of_app(app: &str) -> Option<&'static str> {
    browser_name(app.trim())
}

fn pct_encode(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 8);
    for b in q.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Strip a trailing "website", "site" or "web page" and say whether there was one.
fn strip_web_word(s: &str) -> (String, bool) {
    let lower = s.to_lowercase();
    for suffix in [" web page", " webpage", " website", " web site", " site"] {
        if lower.ends_with(suffix) {
            return (s[..s.len() - suffix.len()].trim().to_string(), true);
        }
    }
    (s.trim().to_string(), false)
}

/// Open `spoken` as a site in the default or the named browser. `None` when
/// it does not resolve.
pub(crate) fn open_site(spoken: &str, env: &Env<'_>, browser: Option<&str>) -> Option<Built> {
    // Hyphens are removed by normalisation, so a typed "my-site.com" cannot be
    // read back reliably.
    if env.raw.contains('-') {
        return None;
    }
    let (name, web) = strip_web_word(spoken);
    let (url, res) = env.res.site(&name, true)?;
    // An installed or aliased app of that name wins; the app rules handle it. Not when the
    // user asked for the web ("whatsapp website") or named a browser ("whatsapp in chrome"):
    // then the site is what they want, even with the app installed.
    if !web && browser.is_none() && res.tier != "site_spoken" && env.res.is_app_exactly(&name) {
        return None;
    }
    // A bare word that is not a spoken address must not be a settings word,
    // a pronoun or similar ("start bluetooth" is not bluetooth.com).
    if !res.tier.starts_with("site_spoken") && !crate::rules::valid_app_name(&name) {
        return None;
    }
    Some(Built::Rich(
        vec![browser_call(&url, browser)],
        vec![res],
        None,
    ))
}

/// Open a site in a new tab (`browser_tab_new` with a url).
fn new_tab_site(c: &Captures<'_>, env: &Env<'_>) -> Built {
    match open_site(c["s"].trim(), env, None) {
        Some(Built::Rich(mut calls, res, s)) => {
            let url = calls[0].arguments["url"].clone();
            calls[0] = call("browser_tab_new", json!({"url": url}));
            Built::Rich(calls, res, s)
        }
        _ => Built::Skip,
    }
}

/// "Go to youtube.com/@name/videos", "open Chrome and go to shop.com/find?q=red+hat": an address
/// written out with a path. It is opened as it stands; the rules on spoken words drop its marks.
pub(crate) fn written_address(raw: &str) -> Option<ToolCall> {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        let pat = r"(?i)^(?:please |can you |could you )*(?:(?:open|launch|start) (?:up )?(?P<b>{BROWSERS})(?: and then| and| then|,) )?(?:go to|open|open up|visit|browse to|navigate to|take me to|head to) (?P<a>\S+?)(?: (?:in|on|with) (?P<c>{BROWSERS}))?(?: please)?[.!?]?$"
            .replace("{BROWSERS}", BROWSERS);
        Regex::new(&pat).expect("written address pattern")
    });
    let c = re.captures(raw.trim())?;
    let said = &c["a"];
    let (scheme, rest) = match said.split_once("://") {
        Some((s, r)) if s.eq_ignore_ascii_case("http") => ("http", r),
        Some((s, r)) if s.eq_ignore_ascii_case("https") => ("https", r),
        Some(_) => return None,
        None => ("https", said),
    };
    let cut = rest.find(['/', '?', '#'])?;
    let (host, path) = rest.split_at(cut);
    // A name and a password before the host, or a port, are not for this rule.
    let plain = path.len() > 1
        && path
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"\"'<>\\`".contains(&b));
    crate::psl::registrable(&host.to_lowercase()).filter(|_| plain)?;
    let browser = c.name("b").or_else(|| c.name("c"));
    let browser = match browser {
        Some(b) => Some(browser_name(b.as_str())?),
        None => None,
    };
    let url = format!("{scheme}://{}{path}", host.to_lowercase());
    Some(browser_call(&url, browser))
}

fn browser_call(url: &str, browser: Option<&str>) -> ToolCall {
    let mut args = json!({"url": url});
    if let Some(b) = browser {
        args["browser"] = Value::String(b.to_string());
    }
    call("browser_open_url", args)
}

/// A visible web search for a name that is clearly a website but did not resolve.
fn site_search(spoken: &str, env: &Env<'_>, browser: Option<&str>) -> Built {
    let (name, _) = strip_web_word(spoken);
    let words = name.split_whitespace().count();
    if name.is_empty() || words > 6 || has_reference(&name) || env.raw.contains('-') {
        return Built::Skip;
    }
    let q = name.to_lowercase();
    let url = format!("https://duckduckgo.com/?q=%5C{}", pct_encode(&q));
    Built::Rich(
        vec![browser_call(&url, browser)],
        vec![Resolution {
            tier: "site_search",
            input: spoken.to_string(),
            output: url,
        }],
        Some(q),
    )
}

/// A captured site name that is really several steps: it joins clauses ("and", "then") or names
/// a browser before more words ("safari browser and search reddit"). Such requests go to the
/// planner. Site names that contain a verb ("play store", "brave search") stay site names.
fn is_compound(s: &str) -> bool {
    let words: Vec<String> = s.split_whitespace().map(str::to_lowercase).collect();
    words.iter().enumerate().any(|(i, w)| {
        matches!(w.as_str(), "and" | "then" | "&") || (w == "browser" && i + 1 < words.len())
    })
}

fn site_request(c: &Captures<'_>, env: &Env<'_>, clearly_web: bool) -> Built {
    let browser = c.name("b").and_then(|m| browser_name(m.as_str()));
    if c.name("b").is_some() && browser.is_none() {
        return Built::Skip;
    }
    let s = c["s"].trim();
    if is_compound(s) {
        // "safari browser and search reddit": two steps, not one site name.
        return Built::Skip;
    }
    if let Some(b) = open_site(s, env, browser) {
        return b;
    }
    let (_, has_web_word) = strip_web_word(s);
    if clearly_web || has_web_word {
        // Not an app name either: those are opened by the app rules.
        if env.res.is_app_exactly(strip_web_word(s).0.as_str()) {
            return Built::Skip;
        }
        return site_search(s, env, browser);
    }
    Built::Skip
}

fn search_url(q: &str) -> String {
    format!(
        "https://google.com/search?q={}",
        pct_encode(&q.to_lowercase())
    )
}

fn search_call(c: &Captures<'_>, env: &Env<'_>) -> Built {
    let q = c["q"].trim();
    let words: Vec<&str> = q.split_whitespace().collect();
    let first = words.first().map(|w| w.to_lowercase()).unwrap_or_default();
    if words.is_empty()
        || words.len() > 12
        || q.len() > 100
        || matches!(
            first.as_str(),
            "it" | "that" | "this" | "them" | "there" | "for" | "search" | "on" | "in"
        )
        || env.res.app(q).is_some()
        || env.res.site(q, false).is_some()
    {
        return Built::Skip;
    }
    Built::Rich(
        vec![call("browser_open_url", json!({"url": search_url(q)}))],
        Vec::new(),
        None,
    )
}

pub(crate) fn web(r: &mut Vec<Rule>) {
    let pat = |s: &str| {
        s.replace("{SITE}", SITE)
            .replace("{BROWSERS}", BROWSERS)
            .replace("{OPEN}", OPEN_VERB)
    };
    r.push(rule(
        "site.open_in_browser",
        1,
        View::Plain,
        &pat(r"{OPEN} (?:the )?(?P<s>{SITE}) (?:in|on|with|using) (?:the )?(?P<b>{BROWSERS})(?: browser)?"),
        |c, e| site_request(c, e, false),
    ));
    r.push(rule(
        "site.in_browser_open",
        1,
        View::Plain,
        &pat(r"(?:in|on) (?:the )?(?P<b>{BROWSERS})(?: browser)? {OPEN} (?:the )?(?P<s>{SITE})"),
        |c, e| site_request(c, e, false),
    ));
    r.push(rule(
        "site.use_browser_to",
        1,
        View::Plain,
        &pat(r"(?:use|using|with) (?:the )?(?P<b>{BROWSERS})(?: browser)? to {OPEN} (?:the )?(?P<s>{SITE})"),
        |c, e| site_request(c, e, false),
    ));
    r.push(rule(
        "site.launch_browser_then",
        1,
        View::Plain,
        &pat(r"(?:open|launch|start|fire up)(?: up)? (?:the )?(?P<b>{BROWSERS})(?: browser| app)? (?:and then|and|then) {OPEN} (?:the )?(?P<s>{SITE})"),
        |c, e| site_request(c, e, false),
    ));
    r.push(rule(
        "site.open_plain",
        1,
        View::Plain,
        &pat(r"(?:open|launch)(?: up)? (?:the )?(?P<s>{SITE})"),
        |c, e| site_request(c, e, false),
    ));
    r.push(rule(
        "site.go_to",
        1,
        View::Plain,
        &pat(r"(?P<v>go to|take me to|visit|browse to|navigate to|head to|head over to) (?:the )?(?P<s>{SITE})"),
        |c, e| {
            let clearly = matches!(c["v"].to_lowercase().as_str(), "visit" | "browse to");
            site_request(c, e, clearly)
        },
    ));
    r.push(rule(
        "site.new_tab_go_to",
        1,
        View::Plain,
        &pat(r"(?:open )?(?:a )?new tab(?: and then| and| then)? {OPEN} (?:the )?(?P<s>{SITE})"),
        new_tab_site,
    ));
    r.push(rule(
        "site.in_new_tab",
        1,
        View::Plain,
        &pat(r"{OPEN} (?:the )?(?P<s>{SITE}) in (?:a )?new tab"),
        new_tab_site,
    ));
    r.push(rule(
        "site.new_tab_with",
        1,
        View::Plain,
        &pat(r"open (?:a )?new tab (?:with|on|to) (?:the )?(?P<s>{SITE})"),
        new_tab_site,
    ));
    // Web search on the user's word: "google X", "search google for X".
    r.push(rule(
        "search.google_x",
        0,
        View::Plain,
        r"google (?P<q>.+)",
        search_call,
    ));
    r.push(rule(
        "search.google_for",
        0,
        View::Plain,
        r"(?:search|look up|lookup|find)(?: on)? google(?: search)? (?:for )?(?P<q>.+)",
        search_call,
    ));
    r.push(rule(
        "search.x_on_google",
        0,
        View::Plain,
        r"(?:search(?: for)?|look up|lookup|find|google) (?P<q>.+?) (?:on|in|using|with) google",
        search_call,
    ));
}

#[cfg(test)]
mod address_tests {
    use super::written_address;

    #[test]
    fn an_address_with_a_path_is_opened_as_it_stands() {
        for (said, url, browser) in [
            (
                "go to youtube.com/@name/videos",
                "https://youtube.com/@name/videos",
                None,
            ),
            (
                "Open Chrome and go to Shop.com/Find?q=red+hat&x=1",
                "https://shop.com/Find?q=red+hat&x=1",
                Some("Google Chrome"),
            ),
            (
                "visit http://my-site.co.in/a-b/c.html.",
                "http://my-site.co.in/a-b/c.html",
                None,
            ),
            (
                "please open docs.example.org/a#top in Safari",
                "https://docs.example.org/a#top",
                Some("Safari"),
            ),
        ] {
            let c = written_address(said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(c.arguments["url"], url, "{said}");
            assert_eq!(
                c.arguments.get("browser").and_then(|b| b.as_str()),
                browser,
                "{said}"
            );
        }
        for said in [
            "go to youtube.com",
            "open notes/todo.txt",
            "open ~/Downloads/report.pdf",
            "go to file:///etc/hosts",
            "go to user:pw@site.com/x",
            "go to the page and/or the tab",
            "open and/or",
            "go to site.com/a and then scroll down",
        ] {
            assert!(written_address(said).is_none(), "{said}");
        }
    }
}

//! Prompt v6 and the precedence rule (workstream prompt-v6).
//!
//! One ladder everywhere: conversation, then the front window, then other windows and tabs, then
//! installed apps and OS components, then the web. This module applies it in three places: the
//! fast path (a name rule yields to a clear match in the front window), the screen route (only a
//! single-clause click-like utterance, options from the ranker) and the planner prompt (`[focus]`,
//! `[conversation]`, dynamic tools). The ranker is `nf_digest::salience`.
//!
//! Switches: `planner.prompt_version = 6` or `NIGHTFOLL_PROMPT6=A|B` (the section order of the
//! prompt, see `docs/design/prompt-v6.md`); `NIGHTFOLL_P6_LAYOUT=0` keeps the old prompt and only
//! routes; `NIGHTFOLL_P6_ROUTING=0` keeps the old routes and only changes the prompt;
//! `NIGHTFOLL_SALIENCE=name=value,...` overrides ranker weights (grid search).

use super::*;
use nf_attention::{parse_social, parse_step};
use nf_digest::{
    focus_line, named_element, ordinal_among, ordinal_pick, parse_utterance, rank_elements,
    salience_decide, Digest, Verdict, Weights,
};
use nf_planner::Order6;
use std::collections::VecDeque;

/// One finished request, as the conversation section tells it.
struct Turn {
    request: String,
    did: String,
    entity: Option<String>,
    pending: bool,
}

/// Prompt v6 state: the switches, the weights and the last turns.
pub(crate) struct SalState {
    /// Prompt layout v6 (sections, `[focus]`, `[conversation]`, dynamic tools).
    pub(crate) layout: bool,
    /// Precedence in the routes.
    pub(crate) routing: bool,
    pub(crate) order: Order6,
    pub(crate) weights: Weights,
    turns: Mutex<VecDeque<Turn>>,
    /// The request as spoken named the OS, an app or the Mac (the device routing strips "on my
    /// Mac" from the text before the pipeline sees it).
    scoped: std::sync::atomic::AtomicBool,
}

impl SalState {
    pub(crate) fn new(cfg: &Config, platform: Platform) -> Self {
        let env = std::env::var("NIGHTFOLL_PROMPT6").unwrap_or_default();
        let forced_off = matches!(env.to_ascii_lowercase().as_str(), "off" | "0" | "3");
        // The phone agent keeps its own prompt (windows, tabs and a screen read per request do not
        // exist there); prompt v6 was built and measured on the desktop.
        let on = !forced_off
            && platform != Platform::Android
            && (cfg.planner.prompt_version == 6
                || matches!(env.as_str(), "A" | "B" | "a" | "b" | "1"));
        let off = |k: &str| std::env::var(k).is_ok_and(|v| v == "0");
        let b = env.eq_ignore_ascii_case("b")
            || (env.is_empty() && cfg.planner.prompt6_order.eq_ignore_ascii_case("b"));
        let mut weights = Weights::default();
        if let Ok(o) = std::env::var("NIGHTFOLL_SALIENCE") {
            weights = weights.with_overrides(&o);
        }
        Self {
            layout: on && !off("NIGHTFOLL_P6_LAYOUT"),
            routing: on && !off("NIGHTFOLL_P6_ROUTING"),
            order: if b { Order6::Literal } else { Order6::Near },
            weights,
            turns: Mutex::new(VecDeque::new()),
            scoped: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub(crate) fn set_scoped(&self, said: &str) {
        self.scoped.store(
            parse_utterance(said).scoped(),
            std::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Whether the request, as spoken or as the pipeline sees it, names a global place.
    pub(crate) fn is_scoped(&self, now: &str) -> bool {
        self.scoped.load(std::sync::atomic::Ordering::SeqCst) || parse_utterance(now).scoped()
    }

    /// Labels the last three turns named or acted on.
    /// Let go of what was named and pressed so far: the user said that it was wrong.
    pub(super) fn forget_named(&self) {
        let mut g = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        for t in g.iter_mut() {
            t.entity = None;
        }
    }

    pub(super) fn named(&self) -> Vec<String> {
        let g = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        g.iter()
            .filter_map(|t| {
                t.entity
                    .as_ref()
                    .map(|e| e.split(" (").next().unwrap_or(e).to_string())
            })
            .collect()
    }
}

/// What the gate decided.
pub(super) enum SalOut {
    /// Nothing clear: the old flow goes on.
    Pass,
    /// Two actions in one utterance: no click route, the planner takes it.
    Compound,
    /// Click this.
    Click(ToolCall),
    /// A question was put (or the request is finished).
    Handled,
}

/// Calls that name something global (an app, a pane, a site, a tab by title).
fn name_based(calls: &[ToolCall], ordinal: bool) -> bool {
    !calls.is_empty()
        && calls.iter().all(|c| match c.name.as_str() {
            "settings_open" | "app_open" | "app_focus" | "browser_open_url" | "file_open" => true,
            // A tab chosen by its title; "the last tab", "next tab" are positions.
            "browser_tab_switch" => !ordinal && c.arguments.get("relative").is_none(),
            _ => false,
        })
}

impl Agent {
    /// The precedence gate. `fast` is what the fast path matched (then only a clear match in the
    /// front window overrides it); `None` is the deferred path.
    pub(super) async fn salience_gate(
        &self,
        tr: &Transcript,
        fast: Option<&[ToolCall]>,
        strict: bool,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> SalOut {
        let strict = strict || fast.is_some();
        if !self.sal.routing || !self.cfg.perception.enabled || self.platform == Platform::Android {
            return SalOut::Pass;
        }
        let u = parse_utterance(&tr.text);
        if fast.is_some_and(|c| !name_based(c, u.ordinal.is_some())) {
            return SalOut::Pass;
        }
        // "open Chrome" with Chrome in front: the app, whatever the window says about it.
        if self.opens_app_in_front(&tr.text, cancel).await {
            return SalOut::Pass;
        }
        // Several acts on one form: no single press is the request, by this rule or a later one.
        if self.many_parts_of_a_form(&tr.text, cancel, rep).await {
            return SalOut::Compound;
        }
        // "Go back to the page", "take me back": the way back, whatever is called "Page" here.
        if goes_back(&tr.text) {
            return SalOut::Pass;
        }
        // "Open Calendar" with the Applications folder in front: a press on the icon there only
        // selects it.
        if self.fast.bare_app_open(&tr.text).is_some() && self.files_in_front(cancel).await {
            return SalOut::Pass;
        }
        // "Select all of it and make it bold": two acts, and the Bold button is only the second.
        let low = tr.text.to_lowercase();
        if [
            "select all",
            "select everything",
            "highlight all",
            "select the whole",
        ]
        .iter()
        .any(|p| {
            low.split_once(p)
                .is_some_and(|(_, rest)| rest.contains(" and "))
        }) {
            return SalOut::Pass;
        }
        // Long talk that asks for nothing holds names all the same.
        if self.finish_requests
            && tr.text.split_whitespace().count() > 14
            && !evidence::clearly_asks(&tr.text)
        {
            return SalOut::Pass;
        }
        // An address is gone to, and a menu is a menu: neither is a name to look for in the window.
        if self.finish_requests && (has_address(&low) || opens_a_menu(&low)) {
            return SalOut::Pass;
        }
        // "in system settings", "the settings app": the OS is named, it wins the ladder.
        if self.sal.is_scoped(&tr.text) {
            return SalOut::Pass;
        }
        // "open the chat called me in WhatsApp" with another app in front: the target is in that
        // app, not in the window in front. The deferred path brings the app up first.
        if !self.has_how() && self.names_other_app(&tr.text) {
            return SalOut::Pass;
        }
        // A like of the post in front is the like skill's: it reads the button's state first, so a
        // second "like it" never unlikes.
        if self.cfg.compose.enabled && nf_screen::parse_like(&tr.text).is_some() {
            return SalOut::Pass;
        }
        // The attention skills (a short-video step, a like, "open comments") act and verify on
        // their own; a plain click on a label of the same name would skip the check.
        if self.att_on()
            && (self.cfg.attention.social && parse_social(&tr.text).is_some()
                || self.cfg.attention.short_video && parse_step(&tr.text).is_some())
        {
            return SalOut::Pass;
        }
        // "open the docs link in a new tab": the click carries a modifier the planner adds.
        // "the other network on known networks": a relation, not a name; the label of the place
        // it is in must not be taken for it. "any chat" names none in particular.
        if u.opens_elsewhere || u.relational || u.indefinite {
            return SalOut::Pass;
        }
        if u.compound {
            return if strict {
                SalOut::Pass
            } else {
                SalOut::Compound
            };
        }
        if !u.click_like() {
            return SalOut::Pass;
        }
        // A sentence with no verb is a name only when it is short ("Me Jet"); a long one is talk.
        let bare_long = matches!(u.verbs.first(), Some(nf_digest::Verb::Bare))
            && tr.text.split_whitespace().count() > 7
            // "Alright, could you please select the third one?" opens with a word and still asks.
            && !evidence::clearly_asks(&tr.text);
        if matches!(u.verbs.first(), Some(nf_digest::Verb::Bare)) && u.words.len() > 4 {
            return SalOut::Pass;
        }
        // Before the intents, swipes and boards only an explicit click verb is ours: a bare
        // phrase ("next short") may be theirs, and the deferred gate still sees it after them.
        if fast.is_none() && strict && !matches!(u.verbs.first(), Some(nf_digest::Verb::Click)) {
            return SalOut::Pass;
        }
        let mut read = self.px_elements_req(cancel, rep, self.gate_reuse()).await;
        // "Open the first result" while the page is still coming: a moment later it is there.
        if u.ordinal.is_some()
            && !bare_long
            && nf_screen::content_kind(&tr.text).is_some()
            && nf_chains::observe::is_browser(&self.px.front().0)
        {
            for _ in 0..3 {
                if read.as_deref().is_some_and(page_is_there) || cancel.is_cancelled() {
                    break;
                }
                Self::nap(Duration::from_millis(500), cancel).await;
                self.px.bump();
                read = self.px_elements_req(cancel, rep, None).await;
            }
        }
        let Some(mut els) = read else {
            return SalOut::Pass;
        };
        // "Yeah, new card, new phone, everything is new for them": the screen is read for the
        // planner, but a name inside such a sentence is no pick.
        if bare_long {
            return SalOut::Pass;
        }
        // Whether what is left to choose from are the headlines of the page, in their order.
        let mut counted = false;
        // A result, a video or an item is looked for in the content, never in the bars.
        if let Some(kind) = nf_screen::content_kind(&tr.text) {
            // The page of a search: its box holds what was searched.
            let results = els.iter().any(|e| e.role == "WebArea")
                && nf_screen::page_search_box(&els)
                    .is_some_and(|i| !els[i].value.trim().is_empty())
                && matches!(kind, "result" | "results");
            // Headlines are what a search engine lists. A shop or a wall of pictures lists cards.
            let engine = nf_screen::spatial::is_search_page(&els);
            // "The first link" there is the first result, also while the results are still coming.
            let results = results || engine && matches!(kind, "link" | "links");
            els = nf_screen::content_elements(&els);
            let mut heads = nf_screen::headline_links(&els);
            // Videos stand below an ad and a shelf of shorts as results stand below a summary.
            let page = els.iter().any(|e| e.frame.is_some())
                && nf_chains::observe::is_browser(&self.px.front().0);
            let videos = page && matches!(kind, "video" | "videos");
            if (results && !engine || videos) && heads.is_empty() {
                let cards = nf_screen::spatial::pictures(&els);
                let n = u
                    .ordinal
                    .as_ref()
                    .and_then(|o| if o.last { Some(cards.len()) } else { o.n });
                if let Some(e) = n
                    .filter(|_| cards.len() > 2)
                    .and_then(|n| cards.get(n.checked_sub(1)?))
                {
                    let r = e.r#ref.clone();
                    return self.sal_click(rep, &els, &r, "card of the page");
                }
            }
            // The titles met on the way down. One that scrolled out at the top still counts.
            let mut met: Vec<String> = Vec::new();
            if (results && engine || videos) && u.ordinal.is_some() && heads.is_empty() {
                let top = nf_screen::in_reading_order(nf_screen::headlines_in_view(&els));
                if u.ordinal.as_ref().and_then(|o| o.n) == Some(1) && !top.is_empty() {
                    let r = top[0].r#ref.clone();
                    return self.sal_click(rep, &els, &r, "the only one in view");
                }
                nf_screen::count_on(&mut met, &top);
                heads = self
                    .scroll_to_headlines(
                        u.ordinal.as_ref().and_then(|o| o.n),
                        &mut met,
                        cancel,
                        rep,
                    )
                    .await
                    .unwrap_or_default();
                // A page of products only: its cards are the results.
                if heads.is_empty() {
                    let now = self
                        .px_elements_req(cancel, rep, self.gate_reuse())
                        .await
                        .unwrap_or_default();
                    let cards = nf_screen::spatial::pictures(&now);
                    let n =
                        u.ordinal
                            .as_ref()
                            .and_then(|o| if o.last { Some(cards.len()) } else { o.n });
                    if let Some(e) = n
                        .filter(|_| cards.len() > 2)
                        .and_then(|n| cards.get(n.checked_sub(1)?))
                    {
                        let r = e.r#ref.clone();
                        return self.sal_click(rep, &now, &r, "card of the page");
                    }
                    let said = if videos {
                        "I do not see the videos on this page.".to_string()
                    } else {
                        "I do not see the results on this page.".to_string()
                    };
                    rep.route = Route::Reply;
                    rep.message.clone_from(&said);
                    rep.reply = Some(said);
                    rep.rules.push("no_results_in_view".into());
                    return SalOut::Handled;
                }
            }
            // The first link of a results page is its first result.
            if u.ordinal.is_some()
                && !heads.is_empty()
                && (engine || !matches!(kind, "link" | "links"))
            {
                els = nf_screen::in_reading_order(heads);
                counted = true;
                // "The third video" with two titles in view: it is on the next row.
                if met.is_empty() {
                    met = els.iter().map(|e| e.label.clone()).collect();
                }
                let n = u.ordinal.as_ref().filter(|o| !o.last && o.row.is_none());
                if let Some(n) = n.and_then(|o| o.n).filter(|n| (1..=30).contains(n)) {
                    // Some of them are above what is in view now: the place on this screen is another one.
                    let above = met.len() > els.len();
                    let here = met
                        .get(n - 1)
                        .and_then(|m| els.iter().find(|e| e.label == *m));
                    if let Some(r) = here.filter(|_| above).map(|e| e.r#ref.clone()) {
                        return self.sal_click(rep, &els, &r, "counted from the top of the page");
                    }
                    if n > met.len() {
                        if let Some((now, r)) = self.scroll_to_nth(n, met, cancel, rep).await {
                            return self.sal_click(
                                rep,
                                &now,
                                &r,
                                "counted from the top of the page",
                            );
                        }
                    }
                }
            }
        }
        // "The third item" of a file window is a file, never a place in its sidebar.
        if u.ordinal.is_some() && !tr.text.to_lowercase().contains("sidebar") {
            if let Some(files) = files_of(&els) {
                els = files;
            }
        }
        // "the yellow one": a colour is only in the pixels, so unless a label says it, a name
        // match cannot tell which is meant.
        if colour_unread(&tr.text, &els) {
            return SalOut::Pass;
        }
        // "The video by Asha": the title on her card. Her name is a link to her.
        if let Some(who) = nf_screen::made_by(&tr.text).filter(|_| self.finish_requests) {
            let titles = nf_screen::titles_by(&els, |l| nf_screen::name_score(&who, l));
            if let Some(t) = titles.first() {
                let r = t.r#ref.clone();
                return self.sal_click(rep, &els, &r, "the title on the card of that name");
            }
        }
        let w = &self.sal.weights;
        let named = self.sal.named();
        let mut list = rank_elements(&u, &els, &named, w);
        // "The second video": the word says what is counted. A title that has it too ("Our video
        // studio") is not meant more than the others.
        if counted {
            let kind = nf_screen::content_kind(&tr.text).unwrap_or_default();
            let one = kind.trim_end_matches('s');
            list.retain(|c| {
                !c.span
                    .split_whitespace()
                    .all(|x| x.trim_end_matches('s').eq_ignore_ascii_case(one))
            });
        }
        // "his chat", "that one": nothing is named, the conversation names it.
        // "Open uh yeah" points at nothing: it is a sentence that was not finished.
        if let Some(c) = named_element(&u, &els, &named).filter(|_| points_back(&tr.text)) {
            return self.sal_click(rep, &els, &c.r#ref, &c.reason);
        }
        if u.ordinal.is_some() {
            if let Some(c) = ordinal_among(&u, &list, &els, w) {
                return self.sal_click(rep, &els, &c.r#ref, &c.reason);
            }
            if list.first().is_none_or(|t| f64::from(t.name) < w.ask_floor) {
                // The titles of a page are counted as they are read. Only a row that is named has
                // to be looked for among them.
                let in_a_row = u.ordinal.as_ref().is_some_and(|o| o.row.is_some());
                let grid = ordinal_pick(&u, &els).filter(|_| !counted || in_a_row);
                if let Some(c) = grid {
                    return self.sal_click(rep, &els, &c.r#ref, &c.reason);
                }
                // Two videos in view are too few for a list, and the second is still the second.
                let nth = u.ordinal.as_ref().filter(|_| counted).and_then(|o| {
                    if o.last {
                        els.last()
                    } else {
                        els.get(o.n?.checked_sub(1)?)
                    }
                });
                if let Some(r) = nth.map(|e| e.r#ref.clone()) {
                    return self.sal_click(rep, &els, &r, "counted from the top of the page");
                }
            }
        }
        // A bare phrase with no verb is a name only when it is (nearly) the whole label: "not"
        // is the start of "Notifications", not a request for it.
        let bare = matches!(u.verbs.first(), Some(nf_digest::Verb::Bare));
        match salience_decide(&list, w) {
            Verdict::Act(c) if bare && c.name < 100 && c.cover < 0.75 => SalOut::Pass,
            // "Open the third one" counts: it does not point back at what was just spoken of.
            Verdict::Act(c)
                if u.ordinal.is_some() && c.reason.starts_with("named in the conversation") =>
            {
                SalOut::Pass
            }
            Verdict::Act(c) => {
                // A global rule gives way only to a whole, clear name in the window in front:
                // "open terminal" is the app, not a file called "Terminal usage guide".
                let partial = c.name < 100 && c.cover < 0.75;
                if strict && (f64::from(c.name) < w.act_floor || partial) {
                    return SalOut::Pass;
                }
                // An app named in full beats a label that only starts with the name.
                if partial
                    && self
                        .fast
                        .resolver()
                        .apps()
                        .resolve(&c.span, false)
                        .is_some()
                {
                    return SalOut::Pass;
                }
                // "Make a new note" makes one, also when an old one is titled "New Note".
                if makes_a_new_one(&tr.text)
                    && matches!(c.role.as_str(), "Row" | "Cell" | "ListItem" | "StaticText")
                {
                    return SalOut::Pass;
                }
                // "The star icon" is a picture: a label that only sounds like it ("Start batch") is
                // not it, and the pointing model looks for the picture.
                if c.name < 100 && only_sounds_like_the_icon(&tr.text, &c.label) {
                    return SalOut::Pass;
                }
                // "Switch it back to light": "back" says how, it is not the Back button.
                if c.span.trim().eq_ignore_ascii_case("back")
                    && tr.text.to_lowercase().contains(" back to ")
                    && !tr.text.to_lowercase().trim_start().starts_with("go ")
                {
                    return SalOut::Pass;
                }
                // "open Chrome and go to wikipedia.org" in Chrome: its menu button is called
                // "Chrome" too, and it is not what they name.
                if self.is_the_front_app(&c.span, &tr.text) {
                    return SalOut::Pass;
                }
                // "close Wi-Fi" closes what is open; it is no click on the thing called Wi-Fi.
                if closes_something_else(&tr.text, &els, &c.r#ref) {
                    return SalOut::Pass;
                }
                self.sal_click(rep, &els, &c.r#ref, &c.reason)
            }
            Verdict::Ask(cs) if cs.len() >= 2 => {
                // As for a single match: texts that only hold the name of an app do not put a
                // question where a rule already knows the app.
                let apps = self.fast.resolver().apps().clone();
                if fast.is_some()
                    && cs.iter().all(|c| {
                        c.name < 100 && c.cover < 0.75 && apps.resolve(&c.span, false).is_some()
                    })
                {
                    return SalOut::Pass;
                }
                // "Open WhatsApp" is the app, whatever on the screen only sounds like it ("what
                // are the three tasks").
                // Nor a list whose lines only speak of it ("Any browser, Helium included").
                let app = self.app_named_alone(&tr.text);
                if app.is_some_and(|a| {
                    cs.iter()
                        .all(|c| c.name < 100 || !c.label.trim().eq_ignore_ascii_case(&a))
                }) {
                    return SalOut::Pass;
                }
                let refs: Vec<String> = cs.iter().map(|c| c.r#ref.clone()).collect();
                let name = cs[0].span.clone();
                let refs = nf_screen::plain_ones(&name, &refs, &els);
                if let ([r], true) = (refs.as_slice(), cs.iter().all(|c| c.span == name)) {
                    return self.sal_click(rep, &els, r, "the plain one of that name");
                }
                let choices = nf_screen::choices_of(&els, &refs);
                // The same button listed twice.
                if let ([c], true) = (choices.as_slice(), cs.iter().all(|c| c.dup)) {
                    let r = c.r#ref.clone();
                    return self.sal_click(rep, &els, &r, "one thing listed twice");
                }
                if choices.len() < 2 {
                    return SalOut::Pass;
                }
                // "Man, penguins are so weird" says something about the page; it picks nothing on it.
                if says_how_it_is(&tr.text) {
                    return SalOut::Pass;
                }
                // "Click on Asha and then Neel": two things to do, not two readings of one.
                if names_them_all(&tr.text, choices.iter().map(|c| c.label.as_str())) {
                    return SalOut::Pass;
                }
                rep.rules.push("salience_ask".into());
                Self::px_info(rep).target = Some("ambiguous".into());
                self.ask_which(rep, choices, self.px.epoch());
                SalOut::Handled
            }
            _ => SalOut::Pass,
        }
    }

    /// The app a request opens, closes or switches to, when it names nothing else.
    fn app_named_alone(&self, text: &str) -> Option<String> {
        let low = finish::asking_part(text).to_lowercase();
        let mut w: Vec<&str> = low
            .split(|c: char| !(c.is_alphanumeric() || c == '.'))
            // Speech ends with a full stop, and "browser." is no other word than "browser".
            .map(|w| w.trim_matches('.'))
            .filter(|w| !w.is_empty())
            .collect();
        let at = w.iter().position(|x| {
            matches!(
                *x,
                "open" | "launch" | "start" | "switch" | "close" | "quit" | "focus" | "bring"
            )
        })?;
        w.drain(..=at);
        while w
            .first()
            .is_some_and(|x| matches!(*x, "to" | "up" | "the" | "my" | "on"))
        {
            w.remove(0);
        }
        while w.last().is_some_and(|x| {
            matches!(
                *x,
                "please" | "app" | "browser" | "now" | "again" | "for" | "me"
            )
        }) {
            w.pop();
        }
        if w.is_empty() || w.len() > 4 {
            return None;
        }
        self.fast
            .resolver()
            .apps()
            .resolve(&w.join(" "), false)
            .map(|h| h.name.clone())
    }

    /// Whether the name said is the app in front and no kind of control goes with it.
    fn is_the_front_app(&self, name: &str, text: &str) -> bool {
        let control = text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| {
                matches!(
                    w,
                    "button" | "icon" | "menu" | "tab" | "link" | "click" | "press" | "tap"
                )
            });
        let front = self.px.front().0;
        let apps = self.fast.resolver().apps().clone();
        !control
            && !front.is_empty()
            && apps
                .names_for(&front)
                .iter()
                .any(|n| n.eq_ignore_ascii_case(name.trim()))
    }

    /// The `n`-th title of a page, counted on from those already met (`seen`) while it is scrolled
    /// down. `None` at the end of the page, or when the scrolling brings nothing new.
    async fn scroll_to_nth(
        &self,
        n: usize,
        mut seen: Vec<String>,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<(Vec<nf_screen::Element>, String)> {
        let mut nothing_new = 0;
        for _ in 0..12 {
            let out = self
                .mcp
                .call_tool(
                    "ui_scroll",
                    json!({ "dy": 360 }),
                    Self::call_opts(cancel, 2500),
                )
                .await;
            if cancel.is_cancelled() || !out.is_ok_and(|o| o.ok) {
                return None;
            }
            self.px.bump();
            Self::nap(Duration::from_millis(450), cancel).await;
            let els = self.px_elements_req(cancel, rep, None).await?;
            let now = nf_screen::in_reading_order(nf_screen::headline_links(
                &nf_screen::content_elements(&els),
            ));
            let before = seen.len();
            nf_screen::count_on(&mut seen, &now);
            if let Some(name) = seen.get(n - 1) {
                let r = now.iter().find(|e| e.label == *name)?.r#ref.clone();
                rep.rules.push("counted_on".into());
                return Some((now, r));
            }
            // One screen may show only pictures or an ad; two of them are the end.
            nothing_new = if seen.len() == before {
                nothing_new + 1
            } else {
                0
            };
            if nothing_new == 2 {
                return None;
            }
        }
        None
    }

    /// The first screen of a results page may hold no result: a summary, a map or shop tiles
    /// stand above them. It is scrolled down until headlines show, some screens at most. Those that
    /// pass one at a time are kept in `met`, and the one that is wanted ends the way.
    async fn scroll_to_headlines(
        &self,
        want: Option<usize>,
        met: &mut Vec<String>,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<nf_screen::Element>> {
        let mut down = 480;
        let mut before = String::new();
        for _ in 0..10 {
            let out = self
                .mcp
                .call_tool(
                    "ui_scroll",
                    json!({ "dy": down }),
                    Self::call_opts(cancel, 2500),
                )
                .await;
            if cancel.is_cancelled() || !out.is_ok_and(|o| o.ok) {
                return None;
            }
            self.px.bump();
            Self::nap(Duration::from_millis(450), cancel).await;
            let els = self.px_elements_req(cancel, rep, None).await?;
            let page = nf_screen::content_elements(&els);
            let heads = nf_screen::headline_links(&page);
            let alone = nf_screen::in_reading_order(nf_screen::headlines_in_view(&page));
            nf_screen::count_on(met, &alone);
            let there = want.and_then(|n| met.get(n.checked_sub(1)?));
            if heads.is_empty() && there.is_some_and(|t| alone.iter().any(|e| e.label == *t)) {
                rep.rules.push("scrolled_to_results".into());
                return Some(alone);
            }
            if !heads.is_empty() {
                rep.rules.push("scrolled_to_results".into());
                return Some(heads);
            }
            // The first one looks in at the bottom: it is brought up, not past the top.
            let area = els
                .iter()
                .find(|e| e.role == "WebArea")
                .and_then(|e| e.frame);
            down = match (area, nf_screen::first_headline(&page)) {
                (Some(a), Some(f)) => (f.1 - a.1 - a.3 / 3).clamp(120, 480),
                _ => 480,
            };
            // The end of the page.
            let now = page
                .iter()
                .map(|e| format!("{:?}{}", e.frame, e.label))
                .collect();
            if now == before {
                return None;
            }
            before = now;
        }
        None
    }

    /// Whether a window of files is in front.
    pub(super) async fn files_in_front(&self, cancel: &CancelToken) -> bool {
        self.front_app_now(cancel)
            .await
            .is_some_and(|f| matches!(f.as_str(), "Finder" | "File Explorer" | "Files"))
    }

    /// "open <app>" for the app already in front: nothing on its own screen that bears its name
    /// is meant, only "click" or a kind of control says that.
    pub(super) async fn opens_app_in_front(&self, text: &str, cancel: &CancelToken) -> bool {
        let Some(app) = self.fast.bare_app_open(text) else {
            return false;
        };
        let front = self.front_app_now(cancel).await;
        let names = self.fast.resolver().apps().names_for(&app);
        front.is_some_and(|f| names.iter().any(|n| n.eq_ignore_ascii_case(&f)))
    }

    /// The app in front, read for one question: nothing is kept, a kept front app would be stale
    /// for the step after.
    async fn front_app_now(&self, cancel: &CancelToken) -> Option<String> {
        let out = self
            .mcp
            .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 1500))
            .await;
        out.ok()
            .filter(|o| o.ok)
            .and_then(|o| super::context::front_from(&o))
    }

    /// Keep which app was in front before the first click of a request.
    pub(super) async fn note_front_before_click(&self, cancel: &CancelToken) {
        let empty = self
            .clicked_in
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none();
        if empty {
            let front = self.front_app_now(cancel).await;
            *self.clicked_in.lock().unwrap_or_else(|e| e.into_inner()) = front;
        }
    }

    /// A click that brought another app forward, when the request neither names that app nor
    /// asks to open anything, did not do what was asked: say what happened, never "Clicked X".
    pub(super) async fn say_what_came_forward(&self, said: &str, rep: &mut RequestReport) {
        let before = self
            .clicked_in
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(before) = before else { return };
        if !rep
            .calls
            .iter()
            .any(|c| c.tool == "ui_click" && c.ok == Some(true))
            || asks_to_open(said)
        {
            return;
        }
        // an app takes a moment to come up after a click
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let Some(after) = self.front_app_now(&CancelToken::new()).await else {
            return;
        };
        let words = spoken(said);
        let named = self
            .fast
            .resolver()
            .apps()
            .names_for(&after)
            .iter()
            .any(|n| spoken(n).iter().all(|w| words.contains(w)));
        if after.eq_ignore_ascii_case(&before) || named {
            return;
        }
        rep.rules.push("another_app_came_forward".into());
        let msg = format!(
            "My click brought {after} to the front instead of staying in {before}, so I do not \
             think it did what you asked."
        );
        rep.message = msg.clone();
        if rep.reply.is_some() {
            rep.reply = Some(msg);
        }
    }

    fn sal_click(
        &self,
        rep: &mut RequestReport,
        els: &[nf_screen::Element],
        r: &str,
        why: &str,
    ) -> SalOut {
        self.note_page(els, r);
        self.note_chosen(els, r, None);
        rep.rules.push(format!("salience:{why}"));
        Self::px_info(rep).target = Some("ref".into());
        SalOut::Click(ToolCall::new("ui_click", json!({ "ref": r })))
    }

    /// A request of two actions whose first one changes what is on the screen (a new tab or
    /// window, an app opened): the screen read now is stale for the second action.
    pub(super) fn screen_goes_stale(&self, text: &str) -> bool {
        if !self.sal.layout || self.platform == Platform::Android {
            return false;
        }
        let u = parse_utterance(text);
        if u.context_shift {
            return true;
        }
        // "open Preview and scroll down": the first clause names an app, not a control.
        u.compound
            && matches!(u.verbs.first(), Some(nf_digest::Verb::Click))
            && !u.words.is_empty()
            && self
                .fast
                .resolver()
                .apps()
                .resolve(&u.words.join(" "), false)
                .is_some()
            && !u.screen_scope
    }

    /// The request ends with "in <app>" / "on <app>" and that app is not the one in front.
    fn names_other_app(&self, text: &str) -> bool {
        let apps = self.fast.resolver().apps().clone();
        let Some(spoken) = super::chain::trailing_app(text, &apps) else {
            return false;
        };
        let Some(hit) = apps.resolve(&spoken, false) else {
            return false;
        };
        match self.context_snapshot().frontmost_app {
            Some(front) => {
                !(front.eq_ignore_ascii_case(&hit.name)
                    || apps
                        .names_for(&front)
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&hit.name)))
            }
            None => true,
        }
    }

    /// The `[focus]` section and whether the screen answers the request (then the OS terms are
    /// left out and `settings_open` is not offered).
    pub(super) async fn sal_focus(
        &self,
        tr: &Transcript,
        dg: Option<&Digest>,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> (Option<String>, bool) {
        if !self.sal.layout || self.platform == Platform::Android || !self.cfg.perception.enabled {
            return (None, false);
        }
        let u = parse_utterance(&tr.text);
        // Two actions in one sentence: no element is "the" target, the planner splits it.
        if u.compound {
            return (None, false);
        }
        // A request that is not about the screen gets no screen read (and no `[screen]` block).
        if !self.screen_wanted(&tr.text) {
            return (None, false);
        }
        let Some(mut els) = self.px_elements_req(cancel, rep, self.gate_reuse()).await else {
            return (None, false);
        };
        if let Some(kind) = nf_screen::content_kind(&tr.text) {
            let engine = nf_screen::spatial::is_search_page(&els);
            els = nf_screen::content_elements(&els);
            let heads = nf_screen::headline_links(&els);
            if u.ordinal.is_some()
                && !heads.is_empty()
                && (engine || !matches!(kind, "link" | "links"))
            {
                els = heads;
            }
        }
        let w = &self.sal.weights;
        let list = rank_elements(&u, &els, &self.sal.named(), w);
        let id_of = |r: &str| {
            dg.and_then(|d| d.entries.iter().find(|e| e.r#ref == r))
                .map(|e| e.id.clone())
        };
        let mut lines: Vec<String> = Vec::new();
        if u.ordinal.is_some() {
            let pick = ordinal_among(&u, &list, &els, w).or_else(|| ordinal_pick(&u, &els));
            if let Some(c) = pick {
                lines.push(focus_line(&c, id_of(&c.r#ref).as_deref()));
            }
        }
        for c in list
            .iter()
            .filter(|c| f64::from(c.name) >= w.ask_floor - 15.0)
            .take(3)
        {
            if lines
                .iter()
                .any(|l| l.contains(&format!("\"{}\"", c.label)))
            {
                continue;
            }
            lines.push(focus_line(c, id_of(&c.r#ref).as_deref()));
        }
        let wins = !u.scoped() && matches!(salience_decide(&list, w), Verdict::Act(_));
        ((!lines.is_empty()).then(|| lines.join("\n")), wins)
    }

    /// The `[conversation]` section: the last three requests in the user's words, what was done
    /// and the entities named.
    pub(super) fn sal_conversation(&self) -> Option<String> {
        if !self.sal.layout {
            return None;
        }
        let g = self.sal.turns.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for t in g.iter() {
            out.push(format!("user said: \"{}\" -> {}", t.request, t.did));
        }
        if let Some(t) = g.back().filter(|t| t.pending) {
            out.push(format!("waiting for the answer to: {}", t.did));
        }
        let ents: Vec<String> = g.iter().filter_map(|t| t.entity.clone()).collect();
        if !ents.is_empty() {
            out.push(format!("named: {}", ents.join("; ")));
        }
        Some(out.join("\n"))
    }

    /// The user's words of the last turns, oldest first.
    pub(super) fn sal_requests(&self) -> Vec<String> {
        let g = self.sal.turns.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().map(|t| t.request.clone()).collect()
    }

    /// Whether the last turn ended in a question that is still open.
    pub(super) fn sal_pending(&self) -> bool {
        let g = self.sal.turns.lock().unwrap_or_else(|e| e.into_inner());
        g.back().is_some_and(|t| t.pending)
    }

    /// Remember a finished request for the next prompt.
    pub(super) fn sal_record(&self, tr: &Transcript, rep: &RequestReport) {
        if !self.sal.layout {
            return;
        }
        let els = self.px.last_elements();
        let mut did: Vec<String> = Vec::new();
        let mut entity = None;
        for c in rep.calls.iter().filter(|c| c.ok == Some(true)).take(3) {
            if c.tool == "ui_click" {
                let label = c
                    .args
                    .get("ref")
                    .and_then(Value::as_str)
                    .and_then(|r| els.iter().find(|e| e.r#ref == r));
                // What it was called when it was pressed: the same ref is another thing on the
                // page that came up.
                if let Some(on) = c.on.as_ref().filter(|o| !o.trim().is_empty()) {
                    let on = on.split(" | ").next().unwrap_or(on).trim();
                    let role = label
                        .filter(|e| e.lead() == on)
                        .map_or("item".to_string(), |e| e.role.to_lowercase());
                    entity = Some(format!("{on} ({role})"));
                    did.push(format!("clicked \"{on}\""));
                    continue;
                }
                if let Some(e) = label {
                    entity = Some(format!("{} ({})", e.lead(), e.role.to_lowercase()));
                    did.push(format!("clicked \"{}\"", e.lead()));
                    continue;
                }
            }
            let arg = ["app", "url", "pane", "match", "text"]
                .iter()
                .find_map(|k| c.args.get(*k).and_then(Value::as_str))
                .unwrap_or("");
            if let ("app_open" | "app_focus", false) = (c.tool.as_str(), arg.is_empty()) {
                entity = Some(format!("{arg} (app)"));
            }
            did.push(format!("{} {}", c.tool, arg).trim().to_string());
        }
        let pending =
            rep.route == Route::Reply && rep.reply.as_deref().is_some_and(|r| r.contains('?'));
        let did = if !did.is_empty() {
            did.join(", ")
        } else if pending {
            format!(
                "asked \"{}\"",
                rep.reply
                    .clone()
                    .unwrap_or_default()
                    .chars()
                    .take(120)
                    .collect::<String>()
            )
        } else if rep.route == Route::Ignored {
            "nothing (not a request)".to_string()
        } else {
            "nothing done".to_string()
        };
        let mut g = self.sal.turns.lock().unwrap_or_else(|e| e.into_inner());
        g.push_back(Turn {
            request: tr.text.chars().take(160).collect(),
            did,
            entity,
            pending,
        });
        while g.len() > 3 {
            g.pop_front();
        }
    }
}

fn spoken(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_string)
        .collect()
}

/// The request asks to open or go somewhere, so another app coming forward can be the result.
fn asks_to_open(said: &str) -> bool {
    spoken(said).iter().any(|w| {
        matches!(
            w.as_str(),
            "open" | "launch" | "start" | "switch" | "go" | "show" | "play"
        )
    })
}

/// "Go to en.wikipedia.org": a word of the request is a web address.
pub(super) fn has_address(low: &str) -> bool {
    low.split_whitespace().any(|w| {
        let w = w.trim_end_matches(['.', ',', '?', '!']);
        let host = w.split_once("://").map_or(w, |(_, r)| r);
        let host = host.split('/').next().unwrap_or("");
        host.rsplit_once('.').is_some_and(|(a, tld)| {
            a.len() > 1
                && a.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                && matches!(
                    tld,
                    "com"
                        | "org"
                        | "net"
                        | "io"
                        | "ai"
                        | "in"
                        | "dev"
                        | "app"
                        | "co"
                        | "edu"
                        | "gov"
                        | "me"
                )
        })
    })
}

/// The files of a window with a sidebar of places, as rows: Finder lists them as groups that hold
/// a name. `None` when it is no such window or shows fewer than two.
fn files_of(els: &[nf_screen::Element]) -> Option<Vec<nf_screen::Element>> {
    let side = els
        .iter()
        .find(|e| e.role == "Outline" && e.label.eq_ignore_ascii_case("sidebar"))?
        .frame?;
    let beside = |f: (i64, i64, i64, i64)| f.0 >= side.0 + side.2 - 4 && f.1 + f.3 > side.1;
    let mut rows: Vec<nf_screen::Element> = Vec::new();
    for (i, e) in els.iter().enumerate() {
        let Some(f) = e.frame.filter(|f| beside(*f) && f.2 > 20 && f.3 > 8) else {
            continue;
        };
        if e.label.trim().is_empty() {
            continue;
        }
        let file = match e.role.as_str() {
            "Row" | "Cell" | "ListItem" => true,
            "Group" => els[i + 1..]
                .iter()
                .take_while(|c| c.depth > e.depth)
                .any(|c| c.is_text_input()),
            _ => false,
        };
        let inside = rows.iter().any(|r| {
            r.frame.is_some_and(|g| {
                g.0 <= f.0 && g.1 <= f.1 && g.0 + g.2 >= f.0 + f.2 && g.1 + g.3 >= f.1 + f.3
            })
        });
        if file && !inside {
            let mut row = e.clone();
            row.role = "Row".into();
            rows.push(row);
        }
    }
    (rows.len() > 1).then_some(rows)
}

/// "Go back to the page", "take me back to the results": more words than "go back" and still only
/// the way back.
fn goes_back(text: &str) -> bool {
    let low = text.to_lowercase();
    let w: Vec<&str> = low
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let verb = w
        .iter()
        .any(|x| matches!(*x, "go" | "take" | "get" | "bring" | "return"));
    w.len() > 2
        && verb
        && w.iter().any(|x| *x == "back" || *x == "return")
        && w.iter().all(|x| {
            matches!(
                *x,
                "go" | "take"
                    | "get"
                    | "bring"
                    | "return"
                    | "me"
                    | "us"
                    | "back"
                    | "to"
                    | "the"
                    | "that"
                    | "my"
                    | "previous"
                    | "last"
                    | "earlier"
                    | "old"
                    | "page"
                    | "results"
                    | "result"
                    | "site"
                    | "list"
                    | "search"
                    | "images"
                    | "image"
                    | "please"
                    | "can"
                    | "could"
                    | "you"
                    | "now"
                    | "uh"
                    | "um"
                    | "okay"
                    | "and"
                    | "just"
                    | "main"
            )
        })
}

/// Whether a request that names nothing points at what was named before: "open it", "his chat",
/// "that one", "the chat".
fn points_back(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            matches!(
                w,
                "it" | "that"
                    | "this"
                    | "them"
                    | "those"
                    | "these"
                    | "one"
                    | "there"
                    | "him"
                    | "her"
                    | "his"
                    | "their"
                    | "its"
                    | "same"
                    | "again"
                    | "chat"
                    | "conversation"
                    | "file"
                    | "email"
                    | "mail"
                    | "message"
                    | "video"
                    | "tab"
                    | "result"
                    | "link"
                    | "page"
                    | "profile"
                    | "post"
                    | "photo"
                    | "image"
                    | "picture"
                    | "item"
                    | "row"
                    | "entry"
                    | "song"
                    | "thread"
                    | "contact"
                    | "channel"
                    | "group"
                    | "folder"
                    | "button"
            )
        })
}

/// "Make a new note", "create a new list": something that is not there yet.
fn makes_a_new_one(text: &str) -> bool {
    let low = text.to_lowercase();
    let w: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    w.iter()
        .position(|x| matches!(*x, "make" | "create" | "start" | "add" | "begin"))
        .is_some_and(|i| w[i + 1..].iter().take(3).any(|x| *x == "new"))
}

/// Whether a page has more to it than its empty frame.
fn page_is_there(els: &[nf_screen::Element]) -> bool {
    let Some(area) = els
        .iter()
        .filter(|e| e.role == "WebArea")
        .find_map(|e| e.frame)
    else {
        return false;
    };
    els.iter()
        .filter(|e| matches!(e.role.as_str(), "Link" | "Button" | "Heading"))
        .filter_map(|e| e.frame)
        .filter(|f| f.1 >= area.1 && f.1 < area.1 + area.3 && f.0 >= area.0)
        .count()
        > 5
}

/// "Show me the view menu", "open the File menu".
fn opens_a_menu(low: &str) -> bool {
    let w: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    w.iter().any(|x| matches!(*x, "show" | "open"))
        && w.windows(2).any(|p| {
            p[1] == "menu"
                && matches!(
                    p[0],
                    "view"
                        | "file"
                        | "edit"
                        | "window"
                        | "help"
                        | "format"
                        | "go"
                        | "history"
                        | "tools"
                        | "insert"
                        | "apple"
                )
        })
}

/// A colour was said that no label on the screen carries.
fn colour_unread(text: &str, els: &[nf_screen::Element]) -> bool {
    const COLOURS: [&str; 11] = [
        "red", "orange", "yellow", "green", "blue", "purple", "violet", "pink", "grey", "gray",
        "brown",
    ];
    spoken(text)
        .iter()
        .filter(|w| COLOURS.contains(&w.as_str()))
        .any(|c| {
            !els.iter()
                .any(|e| e.label.to_lowercase().contains(c.as_str()))
        })
}

/// The request says close or dismiss and the element is not a thing that closes.
fn closes_something_else(text: &str, els: &[nf_screen::Element], r: &str) -> bool {
    let closing = spoken(text).iter().any(|w| w == "close" || w == "dismiss");
    closing
        && els.iter().find(|e| e.r#ref == r).is_some_and(|e| {
            let l = e.label.to_lowercase();
            !["close", "dismiss", "cross"].iter().any(|w| l.contains(w))
        })
}

/// Whether an icon is asked for by its looks and the label holds none of the words said.
fn only_sounds_like_the_icon(text: &str, label: &str) -> bool {
    const PICTURES: &[&str] = &["icon", "sign", "symbol", "gear", "cog", "logo"];
    let split = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 2)
            .map(str::to_string)
            .collect()
    };
    let said = split(text);
    said.iter().any(|w| PICTURES.contains(&w.as_str()))
        && !split(label)
            .iter()
            .any(|w| said.contains(w) && !matches!(w.as_str(), "the" | "and" | "for"))
}

/// Whether the request joins several names, each of them said in full: "Asha Pillai and then Neel".
fn names_them_all<'a>(text: &str, labels: impl Iterator<Item = &'a str>) -> bool {
    let split = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let said = split(text);
    let mut names: Vec<Vec<String>> = labels
        .map(|l| split(l.split(" | ").next().unwrap_or("")))
        .collect();
    let all = names
        .iter()
        .all(|n| !n.is_empty() && said.windows(n.len()).any(|w| w == n.as_slice()));
    let n = names.len();
    names.sort();
    names.dedup();
    all && n > 1 && names.len() == n && said.iter().any(|w| w == "and" || w == "then")
}

/// A statement about things ("penguins are so weird"), with no request and no question in it.
fn says_how_it_is(text: &str) -> bool {
    if text.contains('?') || evidence::clearly_asks(text) {
        return false;
    }
    let w: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    const TALK: &[&str] = &[
        "man", "wow", "oh", "uh", "um", "yeah", "well", "so", "okay", "ok", "dude", "bro", "haha",
        "honestly", "and", "but", "hmm",
    ];
    let rest: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .skip_while(|x| TALK.contains(x))
        .collect();
    let be = rest
        .iter()
        .position(|x| matches!(*x, "is" | "are" | "was" | "were" | "looks" | "look"));
    be.is_some_and(|i| (1..=4).contains(&i) && i + 1 < rest.len())
        && !matches!(
            rest[0],
            "what" | "which" | "who" | "where" | "when" | "how" | "why" | "the" | "it"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_not_a_label_that_sounds_like_it() {
        assert!(only_sounds_like_the_icon(
            "Click the star icon at the top right.",
            "Start batch"
        ));
        assert!(!only_sounds_like_the_icon(
            "click the settings icon",
            "Settings and more"
        ));
        assert!(!only_sounds_like_the_icon("open Asha", "Aasha"));
    }

    #[test]
    fn several_names_joined_are_several_things_to_do() {
        let two = ["Ishaan Kadam", "Sumit Tissa"];
        assert!(names_them_all(
            "Click on Ishaan Kadam and then Sumit Tissa.",
            two.into_iter()
        ));
        assert!(!names_them_all("Click on Ishaan.", two.into_iter()));
        assert!(!names_them_all(
            "open Asha and tell me",
            ["Asha", "Asha"].into_iter()
        ));
    }

    #[test]
    fn the_way_back_is_no_name() {
        for t in [
            "go back to the page",
            "Could you take me back to the results?",
            "take me back",
        ] {
            assert!(goes_back(t), "{t}");
        }
        for t in [
            "go back",
            "go back to Models",
            "go to the page",
            "get the page",
        ] {
            assert!(!goes_back(t), "{t}");
        }
    }

    #[test]
    fn a_sentence_that_was_not_finished_points_at_nothing() {
        assert!(points_back("open it"));
        assert!(points_back("open his chat"));
        assert!(!points_back("Uh could you please open uh yeah."));
    }

    #[test]
    fn a_file_is_counted_beside_the_sidebar() {
        let els = nf_screen::parse_tree(
            "e1 Window \"Applications\" @260,120,920,436\n\
             \x20 e2 Outline \"sidebar\" @267,171,120,748\n\
             \x20\x20 e3 Row \"Recents\" @268,172,118,32\n\
             \x20\x20 e7 Row \"Shared\" @268,204,118,32\n\
             \x20 e110 Group \"Books\" @419,250,190,23\n\
             \x20\x20 e111 TextField =\"Books\" @439,252,61,18\n\
             \x20 e115 Group \"Calendar\" @419,287,190,23\n\
             \x20\x20 e117 TextField =\"Calendar\" @439,289,61,18\n\
             \x20 e118 Group \"Path bar\" @419,520,400,23",
        );
        let f = files_of(&els).expect("files");
        let r: Vec<&str> = f.iter().map(|e| e.r#ref.as_str()).collect();
        assert_eq!(r, ["e110", "e115"]);
        assert!(files_of(&els[4..]).is_none());
    }

    #[test]
    fn a_new_one_is_not_an_old_one_of_that_name() {
        assert!(makes_a_new_one("Uh, make a new note please"));
        assert!(makes_a_new_one("create a new list"));
        assert!(!makes_a_new_one("open the new note"));
        assert!(!makes_a_new_one("make it bold"));
    }

    #[test]
    fn a_page_that_is_still_coming_is_not_there() {
        let bars = "e1 Toolbar @60,85,1320,46\ne2 Button \"Back\" @66,91,34,34\n";
        let empty = format!("{bars}e3 WebArea \"q\" @60,188,1320,612");
        let mut full = empty.clone();
        for i in 0..6 {
            full.push_str(&format!(
                "\n e{} Link \"Row {i}\" @90,{},300,30",
                i + 4,
                200 + 40 * i
            ));
        }
        assert!(!page_is_there(&nf_screen::parse_tree(bars)));
        assert!(!page_is_there(&nf_screen::parse_tree(&empty)));
        assert!(page_is_there(&nf_screen::parse_tree(&full)));
    }

    #[test]
    fn an_address_and_a_menu_are_not_names_of_the_window() {
        assert!(has_address("open chrome and go to en.wikipedia.org"));
        assert!(has_address("go to https://news.example.com/x."));
        assert!(!has_address("open thesis draft v3.docx") && !has_address("click it. now"));
        assert!(opens_a_menu("show me the view menu") && opens_a_menu("open the file menu"));
        assert!(!opens_a_menu("open the lunch menu"));
    }

    #[test]
    fn a_statement_picks_nothing() {
        assert!(says_how_it_is("man, penguins are so weird"));
        assert!(says_how_it_is("Honestly, humans are strange."));
        assert!(!says_how_it_is("the relationship with humans"));
        assert!(!says_how_it_is("the one I mean is the second one"));
        assert!(!says_how_it_is("which of them are open?"));
        assert!(!says_how_it_is("open the one that is blue"));
    }
}

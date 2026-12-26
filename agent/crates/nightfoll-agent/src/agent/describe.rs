//! A thing pointed at in words: "click on the openrouter link in the center", "the fourth
//! picture", "click on that open router" with three tabs of that name above the page.
//!
//! The clues are weighed in [`nf_screen::spatial`]; here it is decided when they apply, and what
//! was talked about a moment ago is added. The page comes before the tab strip: a tab is meant
//! only when "tab" is said.

use super::*;
use nf_screen::spatial;

/// Words that name a place of the machine and not of the window in front.
const ELSEWHERE: &[&str] = &[
    "control center",
    "control centre",
    "notification center",
    "menu bar",
    "dock",
    "apple logo",
    "apple menu",
    " tab ",
    " tabs ",
    "desktop",
];
/// A colour is in the pixels, not in the labels.
const COLOURS: &[&str] = &[
    "red", "yellow", "green", "blue", "orange", "purple", "pink", "black", "white", "grey", "gray",
    "brown", "colour", "color", "coloured", "colored",
];

/// Rows of a list: "the top chat" is the first row, which the rules for lists know.
const ROWS: &[&str] = &[
    "chat",
    "chats",
    "conversation",
    "email",
    "emails",
    "mail",
    "message",
    "messages",
    "result",
    "results",
    "row",
    "item",
    "file",
    "folder",
    "contact",
    "note",
    "event",
];

/// What has the colour, when it is neither a part of a window nor called so in a label.
fn thing_of_colour(colour: &str, names: &[String], els: &[nf_screen::Element]) -> Option<String> {
    const PARTS: &[&str] = &[
        "card",
        "tile",
        "square",
        "dot",
        "circle",
        "row",
        "item",
        "thing",
        "profile",
        "avatar",
        "tab",
        "text",
        "label",
        "line",
        "bar",
        "banner",
        "badge",
        "option",
        "account",
        "user",
        "folder",
        "file",
        "note",
        "event",
        "tag",
        "cell",
        "block",
        "heart",
        "star",
        "light",
        "part",
        "area",
        "bubble",
        "border",
        "background",
        "colour",
        "color",
        "coloured",
        "colored",
        "app",
    ];
    let what: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| *n != colour && n.len() > 2)
        .collect();
    let known = |n: &str| {
        PARTS.contains(&n)
            || els.iter().any(|e| {
                e.label
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == n)
            })
    };
    (what.len() == 1 && !known(what[0])).then(|| what[0].to_string())
}

fn presses(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            matches!(
                w,
                "click" | "select" | "open" | "press" | "tap" | "choose" | "pick" | "hit"
            )
        })
}

impl Agent {
    /// The press on what was described, or `None` when the words do not point like that.
    pub(super) async fn described(
        &self,
        text: &str,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        if !self.finish_requests
            || self.platform == Platform::Android
            || !self.cfg.perception.enabled
        {
            return None;
        }
        let ask = finish::asking_part(text);
        let low = format!(" {} ", ask.to_lowercase());
        if !presses(ask) || ELSEWHERE.iter().any(|w| low.contains(w)) {
            return None;
        }
        // "Go to shop.com/find?q=red+hat": what stands in an address describes nothing on the screen.
        if super::salience::has_address(&low) {
            return None;
        }
        let said = spatial::said(ask);
        let colour = said
            .names
            .iter()
            .find(|n| COLOURS.contains(&n.as_str()) && !n.starts_with("colo"));
        if let Some(c) = colour {
            return self.of_colour(c, &said, trace, cancel, rep).await;
        }
        let picture = said.kind == Some(spatial::Kind::Picture);
        if said.kind.is_none() && said.names.iter().any(|n| ROWS.contains(&n.as_str())) {
            return None;
        }
        // "The first link" of a search page is the first result, not the logo above it.
        if let (Some(n), Some(spatial::Kind::Link)) = (said.nth.filter(|n| *n > 0), said.kind) {
            let els = self.px_elements_req(cancel, rep, self.gate_reuse()).await?;
            if spatial::is_search_page(&els) {
                let heads = nf_screen::headline_links(&nf_screen::content_elements(&els));
                let e = heads.get(n - 1)?;
                rep.rules.push("described.result".into());
                return Some(vec![ToolCall::new("ui_click", json!({ "ref": e.r#ref }))]);
            }
            return None;
        }
        // "Click on images": the link called "Images".
        if spatial::says_a_kind(ask) {
            let els = self.loaded(cancel, rep).await?;
            if let Some(r) = spatial::called_by_its_kind(ask, &said, &els) {
                rep.rules.push("described".into());
                return Some(vec![ToolCall::new("ui_click", json!({ "ref": r }))]);
            }
        }
        let points = said.place.is_some() || picture;
        let named = said.names.concat().len() >= 5;
        if !points && !named {
            return None;
        }
        let mut els = self.loaded(cancel, rep).await?;
        // "Open the second image" while the pictures are still coming in.
        if let (true, Some(n)) = (picture, said.nth) {
            let web = els.iter().any(|e| e.role == "WebArea");
            for _ in 0..5 {
                if !web || spatial::pictures(&els).len() >= n.max(1) || cancel.is_cancelled() {
                    break;
                }
                Self::nap(Duration::from_millis(600), cancel).await;
                self.px.bump();
                els = self.px_elements_req(cancel, rep, None).await?;
            }
        }
        // "Instagram, at the right side": the name decides when one thing of the page is called so.
        if !points || (named && said.kind.is_none()) {
            if let Some(r) = spatial::page_link(&said.names, &els) {
                rep.rules.push("described.page_link".into());
                return Some(vec![ToolCall::new("ui_click", json!({ "ref": r }))]);
            }
        }
        if !points {
            // Only what a tab of the same name would take away, or a name written in one word.
            let r = spatial::page_link(&said.names, &els)?;
            rep.rules.push("described.page_link".into());
            return Some(vec![ToolCall::new("ui_click", json!({ "ref": r }))]);
        }
        let before = self
            .previous_text()
            .map(|t| spatial::said(&t).names)
            .unwrap_or_default();
        match spatial::find(&said, &els, &before) {
            spatial::Found::One(r) => {
                self.note_page(&els, &r);
                // In a file window or a photo app one press only selects: the look after it opens.
                let web = els.iter().any(|e| e.role == "WebArea");
                rep.rules.push(
                    if web || !low.contains(" open ") {
                        "described"
                    } else {
                        "pointed"
                    }
                    .into(),
                );
                Some(vec![ToolCall::new("ui_click", json!({ "ref": r }))])
            }
            spatial::Found::Few(refs) => {
                let choices = nf_screen::choices_of(&els, &refs);
                if choices.len() < 2 {
                    return None;
                }
                rep.rules.push("described.which".into());
                self.ask_which(rep, choices, self.px.epoch());
                Some(Vec::new())
            }
            spatial::Found::Look => {
                rep.rules.push("described.look".into());
                let what = ask.trim_end_matches(['.', '?', '!']);
                Some(vec![ToolCall::new(
                    "ui_click",
                    json!({ "ref": format!("screen: {what}") }),
                )])
            }
            // "The fourth picture" with two in view: a heading is not taken for it.
            spatial::Found::Nothing if picture && said.nth.is_some() => {
                let n = spatial::pictures(&els).len();
                rep.rules.push("described.too_few".into());
                let t = match n {
                    0 => "I do not see a picture here.".to_string(),
                    1 => "I see only one picture here.".to_string(),
                    n => format!("I see only {n} pictures here."),
                };
                rep.route = Route::Reply;
                rep.message.clone_from(&t);
                rep.reply = Some(t);
                Some(Vec::new())
            }
            spatial::Found::Nothing => None,
        }
    }

    /// The elements in front. A browser whose page is not there yet gets a moment to load it.
    async fn loaded(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<nf_screen::Element>> {
        let mut els = self.px_elements_req(cancel, rep, self.gate_reuse()).await?;
        for _ in 0..4 {
            let page = els
                .iter()
                .any(|e| e.role == "WebArea" && !e.label.trim().is_empty());
            if page || !nf_chains::observe::is_browser(&self.px.front().0) {
                break;
            }
            Self::nap(Duration::from_millis(700), cancel).await;
            self.px.bump();
            els = self.px_elements_req(cancel, rep, None).await?;
        }
        Some(els)
    }

    /// "The yellow profile": which card has the colour is measured in the screenshot. One is
    /// pressed, two or three are asked about, and with none it is left to the pointing model.
    pub(super) async fn of_colour(
        &self,
        colour: &str,
        said: &spatial::Said,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        let els = self.px_elements_req(cancel, rep, None).await?;
        // "The blue bicycle one" where something is called so: a name, not a colour.
        let titled = said.names.windows(2).any(|p| {
            p[0] == colour
                && els.iter().any(|e| {
                    e.label
                        .to_lowercase()
                        .contains(&format!("{colour} {}", p[1]))
                })
        });
        if titled {
            return None;
        }
        // "The blue ball": what is in a picture has no element of its own. The colour of the cards
        // around it says nothing, and the pointing model looks for the thing.
        if let Some(what) = thing_of_colour(colour, &said.names, &els) {
            rep.rules.push("described.look".into());
            return Some(vec![ToolCall::new(
                "ui_click",
                json!({ "ref": format!("screen: the {colour} {what}") }),
            )]);
        }
        let shot = self.capture_shot(trace, cancel).await.ok()?;
        let img = image::load_from_memory(&shot.bytes).ok()?.to_rgb8();
        let pixel = |x: i64, y: i64| {
            let p = shot.to_px((x as f64, y as f64));
            (p.x >= 0.0 && p.y >= 0.0)
                .then(|| img.get_pixel_checked(p.x as u32, p.y as u32).map(|p| p.0))
                .flatten()
        };
        // The page first: the bars of a browser have colours of their own.
        let page = els
            .iter()
            .filter(|e| e.role == "WebArea")
            .filter_map(|e| e.frame)
            .max_by_key(|f| f.2 * f.3);
        let inside: Vec<nf_screen::Element> = els
            .iter()
            .filter(|e| {
                page.zip(e.frame)
                    .is_none_or(|(p, f)| f.0 >= p.0 && f.1 >= p.1 && f.1 < p.1 + p.3)
            })
            .cloned()
            .collect();
        let mut refs = nf_screen::hue::pick(colour, &inside, pixel);
        if refs.is_empty() && inside.len() < els.len() {
            refs = nf_screen::hue::pick(colour, &els, pixel);
        }
        if refs.len() > 1 && said.place.is_some() {
            let some: Vec<nf_screen::Element> = els
                .iter()
                .filter(|e| refs.contains(&e.r#ref) || e.role == "WebArea" || e.role == "Window")
                .cloned()
                .collect();
            let bare = spatial::Said {
                names: Vec::new(),
                kind: None,
                ..said.clone()
            };
            if let spatial::Found::One(r) = spatial::find(&bare, &some, &[]) {
                refs = vec![r];
            }
        }
        // Nothing of the window has the colour at all: that is said, no other button is offered.
        if refs.is_empty() {
            let (x, y, w, h) = spatial::area_of(&els)?;
            let (mut hit, mut all) = (0u32, 0u32);
            for i in 0..160 {
                for j in 0..120 {
                    if let Some(c) = pixel(x + w * i / 160, y + h * j / 120) {
                        all += 1;
                        hit += u32::from(nf_screen::hue::is_colour(colour, c)?);
                    }
                }
            }
            if all > 5000 && f64::from(hit) / f64::from(all) < 0.0008 {
                rep.rules.push("described.no_such_colour".into());
                let t = format!("I do not see anything {colour} here.");
                rep.route = Route::Reply;
                rep.message.clone_from(&t);
                rep.reply = Some(t);
                return Some(Vec::new());
            }
        }
        match refs.as_slice() {
            [] => None,
            [r] => {
                rep.rules.push("described.colour".into());
                Some(vec![ToolCall::new("ui_click", json!({ "ref": r }))])
            }
            _ => {
                let choices = nf_screen::choices_of(&els, &refs);
                if choices.len() < 2 {
                    return None;
                }
                rep.rules.push("described.which".into());
                self.ask_which(rep, choices, self.px.epoch());
                Some(Vec::new())
            }
        }
    }
}

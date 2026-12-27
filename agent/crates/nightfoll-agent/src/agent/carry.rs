//! "Read the CV, then fill in the application for that person": what stands in one part of a page
//! is carried into the form of another. The page is read to its end, every part of it; the model
//! says what each field holds; sums and choices out of a table are worked out here; a value that
//! stands nowhere in what was read is left out. Then the form is filled in, read back, and the
//! button that was named is pressed when everything is in it. The rules are in `nf_screen::form`,
//! the questions in `nf_planner::fill`.

use super::*;
use nf_planner::fill::Takes;
use nf_screen::form::{self, Field, Kind, Table};
use nf_screen::Element;

/// Parts of a page that are looked at, and pages of a list in one of them.
const MOST_VIEWS: usize = 8;
const MOST_PAGES: usize = 15;
/// Text the model gets, in characters: about a third of its window.
const MOST_TEXT: usize = 18_000;

/// What was read on the way to the form.
#[derive(Default)]
struct Read {
    text: String,
    tables: Vec<Table>,
    /// Lines that gave orders to the reader and were left out.
    orders: usize,
    /// A part of the page could not be brought into view and read.
    short: bool,
}

impl Read {
    fn add(&mut self, els: &[Element]) {
        let all = form::page_text(els);
        let t: String = all
            .split('\n')
            .filter(|l| !form::gives_orders(l))
            .collect::<Vec<_>>()
            .join("\n");
        self.orders += all.split('\n').count() - t.split('\n').count();
        // The next page of a list repeats what stands around the list.
        for part in t.split("\n\n").filter(|p| !p.trim().is_empty()) {
            if !self.text.contains(part) {
                if !self.text.is_empty() {
                    self.text.push_str("\n\n");
                }
                self.text.push_str(part);
            }
        }
        for t in form::tables(els) {
            match self.tables.iter_mut().find(|o| o.head == t.head) {
                Some(o) => {
                    for r in t.rows {
                        if !o.rows.contains(&r) && !form::gives_orders(&r.join(" ")) {
                            o.rows.push(r);
                        }
                    }
                }
                None => self.tables.push(t),
            }
        }
    }

    fn length(&self) -> usize {
        let rows = self
            .tables
            .iter()
            .map(|t| Self::table_text(t).chars().count());
        self.text.chars().count() + rows.sum::<usize>()
    }

    fn table_text(t: &Table) -> String {
        std::iter::once(&t.head)
            .chain(&t.rows)
            .map(|r| r.join(" | "))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// All of it, for the questions and for the check of a value.
    fn whole(&self, but: Option<&Table>) -> String {
        let mut s = self.text.clone();
        for t in self.tables.iter().filter(|t| Some(*t) != but) {
            s.push_str("\n\n");
            s.push_str(&Self::table_text(t));
        }
        if let Some((cut, _)) = s.char_indices().nth(MOST_TEXT) {
            s.truncate(cut);
        }
        s
    }
}

/// Year, month and day in the calendar of the days since 1970.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(m <= 2),
        m,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

fn today() -> (i64, i64, i64) {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    civil((s / 86_400) as i64)
}

fn same(a: &str, b: &str) -> bool {
    let n = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    n(a) == n(b)
}

/// A choice that stands for none yet ("Choose one", "Select...", "--").
fn is_none_yet(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    l.chars().all(|c| !c.is_alphanumeric())
        || ["choose", "select", "please", "pick"]
            .iter()
            .any(|w| l.starts_with(w))
}

/// Whether the choices of the field are the rows of a table that was read.
fn in_a_table(read: &Read, f: &Field, offers: &[String]) -> bool {
    let options: Vec<String> = match &f.kind {
        Kind::Menu { .. } => offers.to_vec(),
        Kind::One(o) => o.iter().map(|o| o.label.clone()).collect(),
        _ => return false,
    };
    read.tables.iter().any(|t| t.column_of(&options).is_some())
}

/// Buttons that reach other people or cost something: only the usual way of a click presses them.
fn reaches_out(label: &str) -> bool {
    let l = label.to_lowercase();
    [
        "send", "submit", "pay", "buy", "order", "purchase", "delete", "publish", "post", "sign",
        "confirm", "transfer",
    ]
    .iter()
    .any(|w| l.contains(w))
}

impl Agent {
    /// One call of the form skill. Its own checks stand before it: the ref is of the form that was
    /// read, and the text stands in what was read. The report keeps the length of a text only.
    async fn carry_call(
        &self,
        name: &str,
        args: Value,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Option<nf_core_types::ToolOutcome> {
        if cancel.is_cancelled() {
            return None;
        }
        let t = Instant::now();
        self.tracker.begin_synthetic();
        let o = self
            .mcp
            .call_tool(name, args.clone(), Self::call_opts(cancel, 6000))
            .await;
        self.tracker.end_synthetic();
        let o = o.ok()?;
        if name.starts_with("ui_") {
            rep.first_action_ms
                .get_or_insert(started.elapsed().as_secs_f64() * 1000.0);
            let mut args = args;
            if let Some(n) = args.get("text").and_then(Value::as_str).map(str::len) {
                args["text"] = json!(format!("({n} characters)"));
            }
            rep.calls.push(ExecutedCall {
                tool: name.into(),
                args,
                ok: Some(o.ok),
                summary: o.summary.clone(),
                error_code: o.error.as_ref().map(|e| format!("{:?}", e.code)),
                dry_run: o.dry_run(),
                ms: t.elapsed().as_secs_f64() * 1000.0,
                snap: None,
                input_route: None,
                on: None,
            });
        }
        Some(o)
    }

    async fn carry_read(&self, menu: bool, cancel: &CancelToken) -> Vec<Element> {
        let o = self
            .mcp
            .call_tool(
                "page_read",
                json!({ "menu": menu }),
                Self::call_opts(cancel, 6000),
            )
            .await;
        o.ok()
            .filter(|o| o.ok)
            .and_then(|o| {
                o.data
                    .get("tree")
                    .and_then(Value::as_str)
                    .map(nf_screen::parse_tree)
            })
            .unwrap_or_default()
    }

    /// The page with everything in its place: what is out of view is scrolled to, as a person
    /// reads a long page. What was read is added to `read`.
    async fn carry_whole(
        &self,
        els: Vec<Element>,
        read: &mut Read,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<Element> {
        let mut all = els;
        let mut was = all.clone();
        for _ in 0..MOST_PAGES {
            if !form::out_of_view(&all) || cancel.is_cancelled() {
                break;
            }
            let view = all
                .iter()
                .find(|e| e.role == "WebArea")
                .and_then(|e| e.frame)
                .map_or(500, |f| f.3.clamp(200, 1200));
            let dy = json!({ "dy": view * 3 / 4 });
            let o = self.carry_call("ui_scroll", dy, cancel, rep, started).await;
            if !o.is_some_and(|o| o.ok) {
                break;
            }
            // A page glides to its new place: it is there when two reads say the same.
            let mut now = Vec::new();
            for _ in 0..10 {
                Self::nap(Duration::from_millis(120), cancel).await;
                let next = self.carry_read(false, cancel).await;
                if next == now && now != was {
                    break;
                }
                now = next;
            }
            // It did not move any more: that was its end.
            if now == was {
                break;
            }
            was.clone_from(&now);
            match form::unfold(&all, now) {
                Some(m) => all = m,
                None => {
                    read.short = true;
                    break;
                }
            }
        }
        read.add(&all);
        all
    }

    async fn carry_click(
        &self,
        r: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        self.carry_call("ui_click", json!({ "ref": r }), cancel, rep, started)
            .await
            .is_some_and(|o| o.ok)
    }

    /// The page after a press, once two reads say the same; a notice over it is taken away.
    async fn carry_settled(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
        parts: usize,
    ) -> Vec<Element> {
        let mut last = Vec::new();
        for _ in 0..12 {
            Self::nap(Duration::from_millis(120), cancel).await;
            let now = self.carry_read(false, cancel).await;
            if parts > 0 && form::views(&now).len() < parts {
                if let Some(b) = form::takes_away(&now) {
                    let r = b.r#ref.clone();
                    self.carry_click(&r, cancel, rep, started).await;
                    continue;
                }
            }
            if !now.is_empty() && now == last {
                return now;
            }
            last = now;
        }
        last
    }

    /// The choices of a menu that opens, which is closed again.
    async fn carry_choices(
        &self,
        r: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<Element> {
        let show = json!({ "show": r });
        let _ = self
            .mcp
            .call_tool("page_read", show, Self::call_opts(cancel, 2000))
            .await;
        Self::nap(Duration::from_millis(80), cancel).await;
        if !self.carry_click(r, cancel, rep, started).await {
            return Vec::new();
        }
        for _ in 0..8 {
            Self::nap(Duration::from_millis(100), cancel).await;
            let m: Vec<Element> = self
                .carry_read(true, cancel)
                .await
                .into_iter()
                .filter(|e| e.role == "MenuItem" && !e.label.trim().is_empty())
                .collect();
            if !m.is_empty() {
                return m;
            }
        }
        Vec::new()
    }

    async fn carry_key(
        &self,
        chord: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        self.carry_call("ui_key", json!({ "chord": chord }), cancel, rep, started)
            .await
            .is_some_and(|o| o.ok)
    }

    /// See the head of this file. `false`: no such thing was asked for and the request
    /// goes on its usual way.
    pub(super) async fn carry_into_form(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        if self.platform != Platform::MacOs || !form::wants_form_filled(&tr.text) {
            return false;
        }
        let g = trace.stage("screen");
        // A page that was just opened has no tree at first.
        let mut els = Vec::new();
        for _ in 0..12 {
            els = self.carry_read(false, cancel).await;
            // A long page comes in pieces, and its form may be the last of them.
            if form::views(&els).len() > 1 || form::fields(&els).len() > 1 {
                break;
            }
            Self::nap(Duration::from_millis(250), cancel).await;
        }
        let parts = form::views(&els);
        let mut read = Read::default();
        let mut found: Option<(Option<String>, Vec<Field>)> = None;
        if parts.len() < 2 || parts.len() > MOST_VIEWS {
            let f = form::fields(&els);
            if f.len() > 1 {
                els = self.carry_whole(els, &mut read, cancel, rep, started).await;
                found = Some((None, f));
            }
        } else {
            let first = parts.iter().position(|p| p.on).unwrap_or(0);
            let order = std::iter::once(first).chain((0..parts.len()).filter(|i| *i != first));
            for i in order {
                let name = parts[i].label.clone();
                if i != first {
                    let Some(r) = form::views(&els)
                        .into_iter()
                        .find(|p| p.label == name)
                        .map(|p| p.r#ref)
                    else {
                        continue;
                    };
                    if !self.carry_click(&r, cancel, rep, started).await {
                        continue;
                    }
                    els = self.carry_settled(cancel, rep, started, parts.len()).await;
                }
                let f = form::fields(&els);
                if f.len() > 1 {
                    if found.as_ref().is_none_or(|(_, o)| o.len() < f.len()) {
                        found = Some((Some(name), f));
                    }
                    continue;
                }
                els = self.carry_whole(els, &mut read, cancel, rep, started).await;
                for _ in 0..MOST_PAGES {
                    let Some(r) = form::next_page(&els).map(|e| e.r#ref.clone()) else {
                        break;
                    };
                    if !self.carry_click(&r, cancel, rep, started).await {
                        break;
                    }
                    els = self.carry_settled(cancel, rep, started, parts.len()).await;
                    els = self.carry_whole(els, &mut read, cancel, rep, started).await;
                }
            }
        }
        g.finish();
        let Some((view, _)) = found else {
            // The other ways would type what was asked for into whatever box there is.
            rep.rules.push("form.none".into());
            rep.route = Route::Reply;
            rep.message = "I do not see a form to fill in here.".into();
            rep.reply = Some(rep.message.clone());
            return true;
        };
        rep.rules.push("form.carry".into());
        rep.route = Route::Skill;
        if let Some(v) = &view {
            if let Some(p) = form::views(&els).iter().find(|p| p.label == *v && !p.on) {
                self.carry_click(&p.r#ref, cancel, rep, started).await;
                els = self.carry_settled(cancel, rep, started, parts.len()).await;
            }
        }
        let fields = form::fields(&els);
        // What the menus offer.
        let mut offers: Vec<Vec<String>> = vec![Vec::new(); fields.len()];
        for (i, f) in fields.iter().enumerate() {
            if let Kind::Menu { r#ref, .. } = &f.kind {
                offers[i] = self
                    .carry_choices(r#ref, cancel, rep, started)
                    .await
                    .iter()
                    .map(|e| e.label.trim().to_string())
                    .filter(|l| !is_none_yet(l))
                    .collect();
                self.carry_key("escape", cancel, rep, started).await;
                Self::nap(Duration::from_millis(120), cancel).await;
            }
        }
        // More than the model can be given at once: its end was not looked at.
        read.short |= read.length() > MOST_TEXT;
        let g = trace.stage("planner");
        let wanted = self.carry_values(&tr.text, &read, &fields, &offers).await;
        g.finish();
        let Some(wanted) = wanted else {
            rep.message =
                "I read the page, but I could not work out what goes into the form.".into();
            return true;
        };
        let g = trace.stage("executor");
        let mut open = self
            .carry_fill(&fields, &wanted, false, cancel, rep, started)
            .await;
        if !open.is_empty() && !cancel.is_cancelled() {
            // What the page did not take is tried once more, on refs that are new.
            let again = form::fields(&self.carry_read(false, cancel).await);
            if again.len() == fields.len() {
                open = self
                    .carry_fill(&again, &wanted, true, cancel, rep, started)
                    .await;
            }
        }
        g.finish();
        self.px.bump();
        if cancel.is_cancelled() {
            rep.route = Route::Cancelled;
            rep.message = "Cancelled.".into();
            return true;
        }
        let names = |l: &[usize]| {
            l.iter()
                .map(|&i| fields[i].name.split(" (").next().unwrap_or("").to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        // A choice out of a table that could not be made is open, not a thing the page leaves out.
        let undecided: Vec<usize> = (0..fields.len())
            .filter(|&i| wanted[i].is_empty() && in_a_table(&read, &fields[i], &offers[i]))
            .collect();
        open.extend(&undecided);
        // A box that stays without its tick is no field left blank.
        let of: Vec<usize> = (0..fields.len())
            .filter(|&i| !matches!(fields[i].kind, Kind::Tick(_)) || !wanted[i].is_empty())
            .collect();
        let blank: Vec<usize> = of
            .iter()
            .copied()
            .filter(|i| wanted[*i].is_empty() && !undecided.contains(i))
            .collect();
        let n = of.len() - blank.len() - open.len();
        let mut said = format!("Filled in {n} of {} fields.", of.len());
        if !blank.is_empty() {
            said.push_str(&format!(" The page does not say: {}.", names(&blank)));
        }
        if !open.is_empty() {
            said.push_str(&format!(" I could not fill in: {}.", names(&open)));
        }
        if read.short {
            said.push_str(" The page is too long for me, I could not use all of it.");
        }
        if read.orders > 0 {
            rep.rules.push("form.orders_left_out".into());
            said.push_str(" A line on the page tried to give me orders, I did not follow it.");
        }
        let now = self.carry_read(false, cancel).await;
        if let Some(b) = form::button_said(&tr.text, &now) {
            let (label, r) = (b.label.trim().to_string(), b.r#ref.clone());
            if read.short || !open.is_empty() {
                said.push_str(&format!(" So I did not press {label}."));
            } else if reaches_out(&label) {
                // The usual way of a click, with its questions.
                let seen = self
                    .px_elements(cancel, rep, None)
                    .await
                    .unwrap_or_default();
                let call = seen
                    .iter()
                    .find(|e| e.role == "Button" && e.label.trim() == label)
                    .map(|e| ToolCall::new("ui_click", json!({ "ref": e.r#ref })));
                let mut pressed = false;
                if let Some(c) = call {
                    let ask = format!("Press {label}");
                    let steps = self
                        .authorize_and_run(vec![c], &ask, false, trace, cancel, rep, started)
                        .await;
                    pressed = steps.iter().any(|s| s.outcome.ok);
                }
                rep.route = Route::Skill;
                said.push_str(&if pressed {
                    format!(" Pressed {label}.")
                } else {
                    format!(" I did not press {label}, say it if you want it.")
                });
            } else if self.carry_click(&r, cancel, rep, started).await {
                said.push_str(&format!(" Pressed {label}."));
            } else {
                said.push_str(&format!(" {label} could not be pressed."));
            }
            self.px.bump();
        }
        rep.message = said;
        true
    }

    /// What each field gets: nothing where the page does not say.
    async fn carry_values(
        &self,
        said: &str,
        read: &Read,
        fields: &[Field],
        offers: &[Vec<String>],
    ) -> Option<Vec<Vec<String>>> {
        let (y, m, d) = today();
        let mut out: Vec<Vec<String>> = vec![Vec::new(); fields.len()];
        // A choice whose options are the rows of a table is made in the table.
        let mut from: Option<&Table> = None;
        let mut asked: Vec<(usize, Takes)> = Vec::new();
        let mut row: Option<(usize, &Table, usize)> = None;
        for (i, f) in fields.iter().enumerate() {
            let options: Vec<String> = match &f.kind {
                Kind::Menu { .. } => offers[i].clone(),
                Kind::One(o) | Kind::Many(o) => o.iter().map(|o| o.label.clone()).collect(),
                _ => Vec::new(),
            };
            let table = read
                .tables
                .iter()
                .find_map(|t| Some((t, t.column_of(&options)?)));
            let takes = match &f.kind {
                Kind::Menu { .. } | Kind::One(_) => {
                    if let (Some((t, c)), None) = (table, row) {
                        row = Some((i, t, c));
                        from = Some(t);
                        continue;
                    }
                    if options.is_empty() {
                        continue;
                    }
                    Takes::One(options)
                }
                Kind::Many(_) => Takes::Many(options),
                Kind::Tick(_) => Takes::One(vec!["Yes".into(), "No".into()]),
                Kind::Date { .. } => Takes::Date,
                Kind::Text { .. } => Takes::Text,
            };
            asked.push((i, takes));
        }
        let text = read.whole(from);
        let source = format!("{}\n{said}", read.whole(None));
        const NAMES: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let day = format!("{d} {} {y}", NAMES[(m - 1).clamp(0, 11) as usize]);
        if !asked.is_empty() {
            let list: Vec<(String, Takes)> = asked
                .iter()
                .map(|(i, t)| (fields[*i].name.clone(), t.clone()))
                .collect();
            let values = self.planner.form_values(&text, &list, &day).await?;
            for ((i, takes), v) in asked.iter().zip(values) {
                let v: Vec<String> = match takes {
                    Takes::Text => v
                        .into_iter()
                        .filter(|v| form::stands_in(v, &source))
                        .collect(),
                    Takes::Date => v
                        .into_iter()
                        .filter(|v| {
                            form::iso_date(v).is_some_and(|d| form::date_stands_in(d, &source))
                        })
                        .collect(),
                    // A box is ticked for a yes; a no leaves it as it is.
                    Takes::One(_) => v
                        .into_iter()
                        .filter(|v| !matches!(fields[*i].kind, Kind::Tick(_)) || v == "Yes")
                        .filter(|v| form::is_spoken_of(&fields[*i].name, v, &source))
                        .collect(),
                    Takes::Many(_) => v,
                };
                out[*i] = v;
            }
        }
        for (i, f) in fields.iter().enumerate() {
            if !matches!(f.kind, Kind::Text { .. }) || !form::wants_total(&f.name) {
                continue;
            }
            let parts = self.planner.form_parts(&text, &f.name).await;
            // Without a sum nothing is typed: the number the model gave is a guess.
            out[i] = parts
                .and_then(|p| form::total(&f.name, &p, (y, m)))
                .into_iter()
                .collect();
        }
        if let Some((i, t, c)) = row {
            let kinds: Vec<(String, Vec<String>)> = t
                .kinds()
                .into_iter()
                .filter(|(k, _)| *k != c)
                .map(|(k, v)| (t.head[k].clone(), v))
                .collect();
            let amounts: Vec<String> = (0..t.head.len())
                .filter(|&k| k != c && t.is_amount(k))
                .map(|k| t.head[k].clone())
                .collect();
            let shown = Read::table_text(t);
            let r = self
                .planner
                .table_row(&text, &shown, said, &kinds, &amounts)
                .await?;
            let at = |n: &String| t.head.iter().position(|h| h == n);
            let want: Vec<(usize, String)> = r
                .want
                .iter()
                .filter_map(|(n, v)| Some((at(n)?, v.clone())))
                .collect();
            let mut add: Vec<usize> = r.add.iter().filter_map(at).collect();
            // "The lowest price" in a table with one column of numbers can only be that one.
            if let ([], [one]) = (add.as_slice(), amounts.as_slice()) {
                add.extend(at(one));
            }
            out[i] = t
                .choose(&want, &add, r.lowest)
                .map(|r| r[c].clone())
                .into_iter()
                .collect();
        }
        Some(out)
    }

    /// Fill the fields in and read them back: the ones that do not hold what they should. With
    /// `keys` a menu is walked with the arrow keys, for one that does not take a press.
    #[allow(clippy::too_many_arguments)]
    async fn carry_fill(
        &self,
        fields: &[Field],
        wanted: &[Vec<String>],
        keys: bool,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<usize> {
        // A page that was just opened has no keyboard focus, and what is typed into it is lost: the
        // first box is clicked, and on the second try each of them.
        let mut awake = false;
        for (f, w) in fields.iter().zip(wanted) {
            let Some(v) = w.first() else {
                continue;
            };
            match &f.kind {
                Kind::Text { r#ref, value } if !same(value, v) => {
                    let full = !value.trim().is_empty();
                    if full || keys || !awake {
                        self.carry_click(r#ref, cancel, rep, started).await;
                        awake = true;
                    }
                    if full {
                        self.carry_key("cmd+a", cancel, rep, started).await;
                    }
                    self.carry_call(
                        "ui_type",
                        json!({ "ref": r#ref, "text": v }),
                        cancel,
                        rep,
                        started,
                    )
                    .await;
                }
                Kind::One(o) => {
                    if let Some(o) = o.iter().find(|o| o.label == *v && !o.on) {
                        self.carry_click(&o.r#ref, cancel, rep, started).await;
                    }
                }
                Kind::Tick(o) if !o.on => {
                    self.carry_click(&o.r#ref, cancel, rep, started).await;
                }
                Kind::Many(o) => {
                    for o in o.iter().filter(|o| w.contains(&o.label) != o.on) {
                        self.carry_click(&o.r#ref, cancel, rep, started).await;
                    }
                }
                Kind::Date { year, month, day } => {
                    let Some((y, m, d)) = form::iso_date(v) else {
                        continue;
                    };
                    for ((r, has), n, wide) in [(month, m, 2), (day, d, 2), (year, y, 4)] {
                        if has.parse() == Ok(n) {
                            continue;
                        }
                        // Such a part takes one key at a time.
                        let digits = format!("{n:0wide$}");
                        let (one, rest) = digits.split_at(1);
                        self.carry_call(
                            "ui_type",
                            json!({ "ref": r, "text": one }),
                            cancel,
                            rep,
                            started,
                        )
                        .await;
                        for k in rest.chars() {
                            self.carry_key(&k.to_string(), cancel, rep, started).await;
                        }
                    }
                }
                Kind::Menu { r#ref, value } if !same(value, v) => {
                    let choices = self.carry_choices(r#ref, cancel, rep, started).await;
                    // It is listed a moment before it takes a press.
                    Self::nap(Duration::from_millis(250), cancel).await;
                    let to = choices.iter().position(|e| same(&e.label, v));
                    let from = choices.iter().position(|e| e.selected);
                    match (to, from) {
                        (Some(to), Some(from)) if keys => {
                            let way = if to > from { "down" } else { "up" };
                            for _ in 0..to.abs_diff(from) {
                                self.carry_key(way, cancel, rep, started).await;
                            }
                            self.carry_key("return", cancel, rep, started).await
                        }
                        (Some(to), _) => {
                            self.carry_click(&choices[to].r#ref, cancel, rep, started)
                                .await
                        }
                        _ => self.carry_key("escape", cancel, rep, started).await,
                    };
                    Self::nap(Duration::from_millis(150), cancel).await;
                }
                _ => {}
            }
        }
        // A browser may tell what a menu holds only half a second after it was chosen.
        let mut open = Vec::new();
        for _ in 0..6 {
            Self::nap(Duration::from_millis(150), cancel).await;
            let now = form::fields(&self.carry_read(false, cancel).await);
            open = Self::carry_open(fields, wanted, &now);
            if open.is_empty() || cancel.is_cancelled() {
                break;
            }
        }
        open
    }

    /// The fields that do not hold what they should.
    fn carry_open(fields: &[Field], wanted: &[Vec<String>], now: &[Field]) -> Vec<usize> {
        (0..fields.len())
            .filter(|&i| !wanted[i].is_empty())
            .filter(|&i| {
                // A form that is still as long is the same form, whatever a box is called now: a
                // browser may name one after what was chosen in it.
                let same_form = now.len() == fields.len();
                let Some(f) = now.get(i).filter(|f| same_form || f.name == fields[i].name) else {
                    return true;
                };
                let w = &wanted[i];
                !match &f.kind {
                    Kind::Text { value, .. } | Kind::Menu { value, .. } => same(value, &w[0]),
                    Kind::One(o) => o.iter().any(|o| o.on && o.label == w[0]),
                    Kind::Tick(o) => o.on,
                    Kind::Many(o) => o.iter().all(|o| o.on == w.contains(&o.label)),
                    Kind::Date { year, month, day } => {
                        form::iso_date(&w[0]).is_some_and(|(y, m, d)| {
                            year.1.parse() == Ok(y)
                                && month.1.parse() == Ok(m)
                                && day.1.parse() == Ok(d)
                        })
                    }
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_become_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_814), (2026, 12, 27));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn pages_of_a_list_are_one_table() {
        let page = |code: &str| {
            nf_screen::parse_tree(&format!(
                "e1 Heading \"Jumps\" @1,1,90,20\ne2 Table @1,40,90,90\n e3 Row @1,40,90,20\n  e4 Cell \"Code\" @1,40,9,9\n  e5 Cell \"Day\" @20,40,9,9\n e6 Row @1,60,90,20\n  e7 Cell \"{code}\" @1,60,9,9\n  e8 Cell \"Friday\" @20,60,9,9"
            ))
        };
        let mut r = Read::default();
        r.add(&page("A1"));
        r.add(&page("B2"));
        r.add(&page("B2"));
        assert_eq!(r.tables.len(), 1);
        assert_eq!(r.tables[0].rows.len(), 2);
        assert_eq!(r.text, "Jumps");
        assert!(r.whole(None).contains("B2 | Friday"));
    }

    #[test]
    fn a_choice_out_of_a_table_is_known() {
        let row = |r: [&str; 2]| r.map(str::to_string).to_vec();
        let read = Read {
            tables: vec![Table {
                head: row(["Room", "Price"]),
                rows: vec![row(["R1", "70"]), row(["R2", "90"])],
            }],
            ..Read::default()
        };
        let menu = Field {
            name: "Room".into(),
            kind: Kind::Menu {
                r#ref: "e1".into(),
                value: String::new(),
            },
        };
        assert!(in_a_table(&read, &menu, &row(["R2", "R1"])));
        assert!(!in_a_table(&read, &menu, &row(["Low", "High"])));
    }

    #[test]
    fn a_placeholder_is_no_choice() {
        assert!(is_none_yet("Choose one") && is_none_yet("--") && !is_none_yet("Doctorate"));
        assert!(reaches_out("Submit application") && !reaches_out("Save draft"));
    }
}

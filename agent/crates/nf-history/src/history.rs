//! The diary and its segmenter: feed it observations, it keeps the episodes.

use crate::clean::{
    base_name, canon_app, clean_request, clean_title, doc_names, is_denied, split_url, tokens,
};
use crate::cue;
use crate::segment::{affinity, is_done, is_pending, Ev};
use crate::store::{Result, Store};
use crate::types::{Entity, Episode, EventRow, Kind, Obs, Status};
use nf_config::HistoryConfig;
use std::path::Path;

/// Longest search text kept per episode, in characters.
const TEXT_MAX: usize = 600;

/// The long-horizon diary of one user.
pub struct History {
    pub(crate) store: Store,
    pub(crate) cfg: HistoryConfig,
    pub(crate) cur: Option<Episode>,
    prev: Option<i64>,
    /// The last question put to the user: when, and the episodes it named in order.
    pub(crate) asked: Option<(i64, Vec<i64>)>,
    last_sig: Option<String>,
    /// Local offset from UTC in seconds, for "this morning" and clock times.
    pub(crate) utc_offset_s: i64,
}

fn sig(ev: &Ev) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        ev.canon, ev.title, ev.host, ev.path, ev.file
    )
}

impl History {
    /// Open (and create) the diary at `path`.
    pub fn open(cfg: &HistoryConfig, path: &Path) -> Result<Self> {
        Self::with_store(cfg, Store::open(path)?)
    }

    /// A diary in memory (tests, evals).
    pub fn in_memory(cfg: &HistoryConfig) -> Result<Self> {
        Self::with_store(cfg, Store::memory()?)
    }

    fn with_store(cfg: &HistoryConfig, store: Store) -> Result<Self> {
        let cur = store.active_episode()?;
        Ok(Self {
            store,
            cfg: cfg.clone(),
            cur,
            prev: None,
            asked: None,
            last_sig: None,
            utc_offset_s: i64::from(cfg.utc_offset_min.unwrap_or(0)) * 60,
        })
    }

    /// Set the local offset from UTC, in seconds.
    pub fn set_utc_offset_s(&mut self, s: i64) {
        self.utc_offset_s = s;
    }

    /// The diary store, for tools and tests.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The settings in use.
    pub fn config(&self) -> &HistoryConfig {
        &self.cfg
    }

    /// Id of the episode the user is in, if any.
    pub fn current_episode(&self) -> Option<i64> {
        self.cur.as_ref().map(|e| e.id)
    }

    fn normalise(&self, o: &Obs) -> Ev {
        let (host, path) = o
            .url
            .as_deref()
            .and_then(|u| split_url(u, self.cfg.store_url_paths))
            .unwrap_or_default();
        let file = o.file.as_deref().unwrap_or("");
        let file_stored = if self.cfg.store_paths {
            clean_title(file)
        } else {
            base_name(file)
        };
        let title = clean_title(&o.title);
        let mut docs = doc_names(&title);
        for d in doc_names(&base_name(file)) {
            if !docs.contains(&d) {
                docs.push(d);
            }
        }
        Ev {
            ts: o.ts,
            kind: o.kind,
            app: clean_title(&o.app),
            canon: canon_app(&o.app),
            title,
            host,
            path,
            docs,
            file: file_stored,
            request: if self.cfg.store_requests {
                o.request.as_deref().map(clean_request).unwrap_or_default()
            } else if o.request.is_some() {
                crate::clean::HIDDEN.to_string()
            } else {
                String::new()
            },
            outcome: o.outcome.as_deref().map(clean_title).unwrap_or_default(),
        }
    }

    fn new_episode(&mut self, ts: i64) -> Result<Episode> {
        let mut e = Episode {
            start_ts: ts,
            end_ts: ts,
            status: Some(Status::Active),
            ..Episode::default()
        };
        e.id = self.store.insert_episode(&e)?;
        Ok(e)
    }

    pub(crate) fn is_substantial(&self, e: &Episode) -> bool {
        !e.pending.is_empty()
            || e.end_ts - e.start_ts >= i64::from(self.cfg.substantial_min) * 60
            || e.n_events >= 6
    }

    /// Fill in a label when the episode has no goal, then save it as suspended or abandoned.
    fn leave(&mut self, mut e: Episode) -> Result<Episode> {
        if e.goal.is_empty() {
            e.goal = label(&e);
        }
        if e.state() == Status::Active {
            if self.is_substantial(&e) {
                e.status = Some(Status::Suspended);
                e.open_loop = true;
            } else {
                e.status = Some(Status::Abandoned);
                e.open_loop = false;
            }
        }
        self.store.save_episode(&e)?;
        Ok(e)
    }

    /// Record one observation. Returns the episode it joined, or `None` when it was dropped (a
    /// denied app, an idle mark or an empty observation).
    pub fn observe(&mut self, o: &Obs) -> Result<Option<i64>> {
        let ev = self.normalise(o);
        if ev.kind == Kind::Idle {
            return Ok(self.current_episode());
        }
        if ev.is_window() && is_denied(&ev.app, &ev.title, &self.cfg.deny_apps) {
            return Ok(None);
        }
        if !ev.is_window() && ev.request.is_empty() && ev.kind != Kind::Action {
            return Ok(None);
        }
        let is_request = ev.kind == Kind::Request;
        let cue_request = is_request && cue::detect(&ev.request, ev.ts, 0).any();
        let idle = i64::from(self.cfg.idle_gap_min) * 60;

        // Same window as a moment ago: only the clock moves.
        if ev.is_window() && self.last_sig.as_deref() == Some(sig(&ev).as_str()) {
            if let Some(c) = self.cur.as_mut() {
                if c.state() == Status::Active && ev.ts - c.end_ts <= idle {
                    c.end_ts = c.end_ts.max(ev.ts);
                    let c = c.clone();
                    self.store.save_episode(&c)?;
                    return Ok(Some(c.id));
                }
            }
        }

        let mut cur = self.cur.take();
        let stay = match &cur {
            Some(c) if c.state() == Status::Active => {
                let gap = ev.ts - c.end_ts;
                gap <= idle && (!ev.is_window() || affinity(c, &ev) >= 1)
            }
            _ => false,
        };

        let mut ep = if stay {
            cur.take().unwrap_or_default()
        } else {
            self.route(&ev, cur.take())?
        };

        let kind_window = ev.is_window();
        self.add_event(&mut ep, &ev, cue_request)?;
        if kind_window {
            self.last_sig = Some(sig(&ev));
        }
        if is_request && is_done(&ev.request) {
            ep.status = Some(Status::Done);
            ep.open_loop = false;
            if ep.goal.is_empty() {
                ep.goal = label(&ep);
            }
        }
        self.store.save_episode(&ep)?;
        let id = ep.id;
        self.cur = Some(ep);
        Ok(Some(id))
    }

    /// Pick the episode an event goes to when it does not continue the current one: fold a short
    /// visit back into the task it left, resume a suspended episode that shares a document or
    /// site, or open a new one.
    fn route(&mut self, ev: &Ev, cur: Option<Episode>) -> Result<Episode> {
        if let Some(back) = self.fold_detour(cur.as_ref(), ev)? {
            return Ok(back);
        }
        let mut best: Option<(u8, Episode)> = None;
        let mut pool = self.store.resumable(40)?;
        if let Some(c) = &cur {
            if c.state() == Status::Active {
                pool.push(c.clone());
            }
        }
        if ev.is_window() {
            for c in pool {
                let a = affinity(&c, ev);
                // Sharing only the app is not enough to pick a task up again.
                if a >= 2
                    && best
                        .as_ref()
                        .is_none_or(|(b, e)| a > *b || a == *b && c.end_ts > e.end_ts)
                {
                    best = Some((a, c));
                }
            }
        }
        let old = match (cur, &best) {
            (Some(c), Some((_, b))) if c.id == b.id => None,
            (c, _) => c,
        };
        let old = match old {
            Some(c) => Some(self.leave(c)?),
            None => None,
        };
        let mut ep = match best {
            Some((_, mut r)) => {
                let same = old.is_none();
                r.status = Some(Status::Active);
                r.open_loop = false;
                if !same {
                    r.resumes += 1;
                    if let Some(o) = &old {
                        self.store.link(r.id, o.id, "resumed_from", ev.ts)?;
                    }
                }
                r
            }
            None => self.new_episode(ev.ts)?,
        };
        if let Some(o) = &old {
            self.store.link(o.id, ep.id, "interrupted_by", ev.ts)?;
            self.prev = Some(o.id);
        }
        if ep.start_ts == 0 {
            ep.start_ts = ev.ts;
        }
        Ok(ep)
    }

    /// If `cur` is a throwaway visit that began just after another episode was set aside, and the
    /// event returns to that one, merge the visit back and return the episode it left.
    fn fold_detour(&mut self, cur: Option<&Episode>, ev: &Ev) -> Result<Option<Episode>> {
        let (Some(pid), Some(c)) = (self.prev, cur) else {
            return Ok(None);
        };
        let detour = i64::from(self.cfg.detour_secs);
        if !ev.is_window()
            || c.state() != Status::Active
            || pid == c.id
            || c.n_requests > 0
            || c.n_events > 3
            || ev.ts - c.start_ts > detour
        {
            return Ok(None);
        }
        let Some(mut p) = self.store.episode(pid)? else {
            return Ok(None);
        };
        if !matches!(p.state(), Status::Suspended | Status::Abandoned)
            || p.end_ts < c.start_ts - detour
        {
            return Ok(None);
        }
        let back = affinity(&p, ev);
        if back < 1 || affinity(c, ev) >= back {
            return Ok(None);
        }
        self.store.merge_into(c.id, p.id)?;
        p.status = Some(Status::Active);
        p.open_loop = false;
        p.end_ts = p.end_ts.max(c.end_ts);
        p.n_events += c.n_events;
        self.prev = None;
        self.last_sig = None;
        Ok(Some(p))
    }

    fn add_event(&mut self, ep: &mut Episode, ev: &Ev, cue_request: bool) -> Result<()> {
        ep.end_ts = ep.end_ts.max(ev.ts);
        ep.n_events += 1;
        let ent = |kind: &str, name: &str| Entity {
            kind: kind.into(),
            name: name.into(),
        };
        let add = |e: Entity, ep: &mut Episode| {
            if !ep.entities.contains(&e) {
                ep.entities.push(e);
            }
        };
        if ev.is_window() {
            if !ep.apps.iter().any(|a| canon_app(a) == ev.canon) {
                ep.apps.push(ev.app.clone());
            }
            add(ent("app", &ev.canon), ep);
            if !ev.host.is_empty() {
                add(ent("site", &ev.host), ep);
                ep.resume_url = if ev.path.is_empty() {
                    ev.host.clone()
                } else {
                    format!("{}/{}", ev.host, ev.path)
                };
            }
            for d in &ev.docs {
                add(ent("doc", d), ep);
            }
            if !ev.file.is_empty() {
                ep.resume_file = ev.file.clone();
            } else if let Some(d) = ev.docs.first() {
                ep.resume_file = d.clone();
            }
            ep.resume_app = ev.app.clone();
            ep.resume_title = ev.title.clone();
            append_text(ep, &ev.title);
        }
        if ev.kind == Kind::Request && !ev.request.is_empty() {
            ep.n_requests += 1;
            if ev.request != crate::clean::HIDDEN {
                append_text(ep, &ev.request);
                if is_pending(&ev.request) {
                    ep.pending = ev.request.clone();
                }
            }
            if ep.goal.is_empty() && !cue_request {
                ep.goal = ev.request.clone();
            }
        }
        let row = EventRow {
            id: 0,
            ts: ev.ts,
            kind: ev.kind.as_str().into(),
            app: ev.canon.clone(),
            title: ev.title.clone(),
            host: ev.host.clone(),
            path: ev.path.clone(),
            doc: ev.docs.first().cloned().unwrap_or_default(),
            file: ev.file.clone(),
            request: ev.request.clone(),
            outcome: ev.outcome.clone(),
            episode_id: ep.id,
        };
        self.store.insert_event(&row)?;
        Ok(())
    }

    /// Record a user request after it was handled (so it never matches itself), with how it
    /// ended in a few words.
    pub fn record_request(&mut self, ts: i64, text: &str, outcome: Option<&str>) -> Result<()> {
        let mut o = Obs::request(ts, text);
        o.outcome = outcome.map(str::to_string);
        self.observe(&o)?;
        Ok(())
    }

    /// Mark an episode finished: it is not offered again unless the user names it.
    pub fn mark_done(&mut self, id: i64) -> Result<()> {
        if let Some(mut e) = self.store.episode(id)? {
            e.status = Some(Status::Done);
            e.open_loop = false;
            self.store.save_episode(&e)?;
            if self.cur.as_ref().is_some_and(|c| c.id == id) {
                self.cur = Some(e);
            }
        }
        Ok(())
    }

    /// Delete what has outlived its retention. Returns (events, episodes) removed.
    pub fn prune(&mut self, now: i64) -> Result<(usize, usize)> {
        let r = self.store.prune(now, &self.cfg)?;
        self.resync()?;
        Ok(r)
    }

    /// Forget the whole diary.
    pub fn clear(&mut self) -> Result<()> {
        self.store.clear()?;
        self.cur = None;
        self.prev = None;
        self.asked = None;
        self.last_sig = None;
        Ok(())
    }

    /// Forget the last `secs` seconds. Returns rows removed.
    pub fn forget_last(&mut self, now: i64, secs: i64) -> Result<usize> {
        let n = self.store.forget_since(now - secs)?;
        self.resync()?;
        self.last_sig = None;
        Ok(n)
    }

    fn resync(&mut self) -> Result<()> {
        self.cur = self.store.active_episode()?;
        if self.cur.is_none() {
            self.prev = None;
        }
        Ok(())
    }
}

fn append_text(ep: &mut Episode, s: &str) {
    for t in tokens(s) {
        if ep.text.chars().count() >= TEXT_MAX {
            break;
        }
        if !ep.text.split(' ').any(|w| w == t) {
            if !ep.text.is_empty() {
                ep.text.push(' ');
            }
            ep.text.push_str(&t);
        }
    }
}

/// A templated goal for an episode that never had a request.
pub(crate) fn label(e: &Episode) -> String {
    let app = if e.resume_app.is_empty() {
        e.apps.first().cloned().unwrap_or_default()
    } else {
        e.resume_app.clone()
    };
    match (app.is_empty(), e.resume_title.is_empty()) {
        (true, _) => "earlier activity".into(),
        (false, true) => app,
        (false, false) => format!("{app}: {}", e.resume_title),
    }
}

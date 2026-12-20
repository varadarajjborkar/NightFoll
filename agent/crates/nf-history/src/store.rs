//! The SQLite diary: events, episodes, entities with aliases, an FTS5 index over episode text
//! and links between episodes. One file, on the device.

use crate::types::{Entity, Episode, EventRow, Status};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use std::path::Path;

/// Errors of the diary.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// SQLite failed.
    #[error("history database: {0}")]
    Db(#[from] rusqlite::Error),
    /// The folder of the database file could not be made.
    #[error("history folder: {0}")]
    Io(#[from] std::io::Error),
}

/// Result of a diary call.
pub type Result<T> = std::result::Result<T, HistoryError>;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS episode (
    id INTEGER PRIMARY KEY,
    start_ts INTEGER NOT NULL,
    end_ts INTEGER NOT NULL,
    status TEXT NOT NULL,
    goal TEXT NOT NULL DEFAULT '',
    apps TEXT NOT NULL DEFAULT '',
    resume_app TEXT NOT NULL DEFAULT '',
    resume_title TEXT NOT NULL DEFAULT '',
    resume_url TEXT NOT NULL DEFAULT '',
    resume_file TEXT NOT NULL DEFAULT '',
    open_loop INTEGER NOT NULL DEFAULT 0,
    pending TEXT NOT NULL DEFAULT '',
    n_events INTEGER NOT NULL DEFAULT 0,
    n_requests INTEGER NOT NULL DEFAULT 0,
    text TEXT NOT NULL DEFAULT '',
    resumes INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS episode_status ON episode(status, end_ts);
CREATE TABLE IF NOT EXISTS event (
    id INTEGER PRIMARY KEY,
    ts INTEGER NOT NULL,
    kind TEXT NOT NULL,
    app TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL DEFAULT '',
    host TEXT NOT NULL DEFAULT '',
    path TEXT NOT NULL DEFAULT '',
    doc TEXT NOT NULL DEFAULT '',
    file TEXT NOT NULL DEFAULT '',
    request TEXT NOT NULL DEFAULT '',
    outcome TEXT NOT NULL DEFAULT '',
    episode_id INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS event_ts ON event(ts);
CREATE INDEX IF NOT EXISTS event_episode ON event(episode_id, ts);
CREATE TABLE IF NOT EXISTS episode_entity (
    episode_id INTEGER NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    alias TEXT NOT NULL,
    PRIMARY KEY (episode_id, kind, name, alias)
);
CREATE INDEX IF NOT EXISTS entity_alias ON episode_entity(alias);
CREATE TABLE IF NOT EXISTS link (
    src INTEGER NOT NULL,
    dst INTEGER NOT NULL,
    type TEXT NOT NULL,
    ts INTEGER NOT NULL
);
CREATE VIRTUAL TABLE IF NOT EXISTS episode_fts USING fts5(text, tokenize = 'unicode61 remove_diacritics 2');
";

const EP_COLS: &str = "id, start_ts, end_ts, status, goal, apps, resume_app, resume_title, \
resume_url, resume_file, open_loop, pending, n_events, n_requests, text, resumes";

/// The diary.
pub struct Store {
    conn: Connection,
}

/// Names a text can be found by: the name itself, its stem (`lease` for `lease.pdf`) and the
/// first label of a host (`arxiv` for `arxiv.org`), and each word of a multi-word app name.
pub fn aliases_of(e: &Entity) -> Vec<String> {
    let mut out = vec![e.name.clone()];
    match e.kind.as_str() {
        "doc" => {
            if let Some((stem, ext)) = e.name.rsplit_once('.') {
                out.push(stem.to_string());
                out.push(ext.to_string());
                out.extend(
                    stem.split(['-', '_', ' '])
                        .filter(|w| w.len() >= 3)
                        .map(String::from),
                );
            }
        }
        "site" => {
            let labels: Vec<&str> = e.name.split('.').collect();
            if labels.len() >= 2 {
                out.push(labels[labels.len() - 2].to_string());
            }
        }
        _ => out.extend(e.name.split(' ').filter(|w| w.len() >= 3).map(String::from)),
    }
    out.sort();
    out.dedup();
    out
}

fn episode_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Episode> {
    let apps: String = r.get(5)?;
    let status: String = r.get(3)?;
    Ok(Episode {
        id: r.get(0)?,
        start_ts: r.get(1)?,
        end_ts: r.get(2)?,
        status: Some(Status::parse(&status)),
        goal: r.get(4)?,
        apps: apps
            .split('\u{1f}')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        entities: Vec::new(),
        resume_app: r.get(6)?,
        resume_title: r.get(7)?,
        resume_url: r.get(8)?,
        resume_file: r.get(9)?,
        open_loop: r.get::<_, i64>(10)? != 0,
        pending: r.get(11)?,
        n_events: r.get::<_, i64>(12)? as u32,
        n_requests: r.get::<_, i64>(13)? as u32,
        text: r.get(14)?,
        resumes: r.get::<_, i64>(15)? as u32,
    })
}

fn event_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<EventRow> {
    Ok(EventRow {
        id: r.get(0)?,
        ts: r.get(1)?,
        kind: r.get(2)?,
        app: r.get(3)?,
        title: r.get(4)?,
        host: r.get(5)?,
        path: r.get(6)?,
        doc: r.get(7)?,
        file: r.get(8)?,
        request: r.get(9)?,
        outcome: r.get(10)?,
        episode_id: r.get(11)?,
    })
}

const EV_COLS: &str =
    "id, ts, kind, app, title, host, path, doc, file, request, outcome, episode_id";

impl Store {
    /// Open (and create) the diary at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// A throwaway diary in memory (tests, evals).
    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
            .or_else(|_| conn.execute_batch("PRAGMA synchronous = NORMAL;"))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Insert a new episode; returns its id.
    pub fn insert_episode(&self, e: &Episode) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO episode (start_ts, end_ts, status, goal, apps, resume_app, resume_title, \
             resume_url, resume_file, open_loop, pending, n_events, n_requests, text, resumes) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![
                e.start_ts,
                e.end_ts,
                e.state().as_str(),
                e.goal,
                e.apps.join("\u{1f}"),
                e.resume_app,
                e.resume_title,
                e.resume_url,
                e.resume_file,
                e.open_loop as i64,
                e.pending,
                e.n_events,
                e.n_requests,
                e.text,
                e.resumes
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        self.set_fts(id, &e.text, &e.goal)?;
        Ok(id)
    }

    /// Write back every field of an episode, its entities and its search text.
    pub fn save_episode(&self, e: &Episode) -> Result<()> {
        self.conn.execute(
            "UPDATE episode SET start_ts=?2, end_ts=?3, status=?4, goal=?5, apps=?6, resume_app=?7, \
             resume_title=?8, resume_url=?9, resume_file=?10, open_loop=?11, pending=?12, \
             n_events=?13, n_requests=?14, text=?15, resumes=?16 WHERE id=?1",
            params![
                e.id,
                e.start_ts,
                e.end_ts,
                e.state().as_str(),
                e.goal,
                e.apps.join("\u{1f}"),
                e.resume_app,
                e.resume_title,
                e.resume_url,
                e.resume_file,
                e.open_loop as i64,
                e.pending,
                e.n_events,
                e.n_requests,
                e.text,
                e.resumes
            ],
        )?;
        for ent in &e.entities {
            for a in aliases_of(ent) {
                self.conn.execute(
                    "INSERT OR IGNORE INTO episode_entity (episode_id, kind, name, alias) \
                     VALUES (?1,?2,?3,?4)",
                    params![e.id, ent.kind, ent.name, a],
                )?;
            }
        }
        self.set_fts(e.id, &e.text, &e.goal)
    }

    fn set_fts(&self, id: i64, text: &str, goal: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM episode_fts WHERE rowid = ?1", params![id])?;
        self.conn.execute(
            "INSERT INTO episode_fts (rowid, text) VALUES (?1, ?2)",
            params![id, format!("{goal} {text}")],
        )?;
        Ok(())
    }

    fn load_entities(&self, e: &mut Episode) -> Result<()> {
        let mut st = self.conn.prepare(
            "SELECT DISTINCT kind, name FROM episode_entity WHERE episode_id = ?1 ORDER BY kind, name",
        )?;
        e.entities = st
            .query_map(params![e.id], |r| {
                Ok(Entity {
                    kind: r.get(0)?,
                    name: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(())
    }

    fn episodes(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Episode>> {
        let mut st = self.conn.prepare(sql)?;
        let mut rows: Vec<Episode> = st
            .query_map(args, episode_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        for r in &mut rows {
            self.load_entities(r)?;
        }
        Ok(rows)
    }

    /// One episode by id.
    pub fn episode(&self, id: i64) -> Result<Option<Episode>> {
        Ok(self
            .episodes(
                &format!("SELECT {EP_COLS} FROM episode WHERE id = ?1"),
                &[&id],
            )?
            .into_iter()
            .next())
    }

    /// The newest episode still marked active.
    pub fn active_episode(&self) -> Result<Option<Episode>> {
        Ok(self
            .episodes(
                &format!(
                    "SELECT {EP_COLS} FROM episode WHERE status = 'active' \
                     ORDER BY end_ts DESC LIMIT 1"
                ),
                &[],
            )?
            .into_iter()
            .next())
    }

    /// Suspended episodes with unfinished business, newest first: the baton stack.
    pub fn stack(&self, limit: usize) -> Result<Vec<Episode>> {
        let limit = limit as i64;
        self.episodes(
            &format!(
                "SELECT {EP_COLS} FROM episode WHERE status = 'suspended' AND open_loop = 1 \
                 ORDER BY end_ts DESC LIMIT ?1"
            ),
            &[&limit],
        )
    }

    /// Episodes that are not finished (suspended or abandoned), newest first; the places a task
    /// can be picked up again.
    pub fn resumable(&self, limit: usize) -> Result<Vec<Episode>> {
        let limit = limit as i64;
        self.episodes(
            &format!(
                "SELECT {EP_COLS} FROM episode WHERE status IN ('suspended', 'abandoned') \
                 ORDER BY end_ts DESC LIMIT ?1"
            ),
            &[&limit],
        )
    }

    /// Episodes whose span overlaps `[from, to]`, newest first.
    pub fn overlapping(&self, from: i64, to: i64, limit: usize) -> Result<Vec<Episode>> {
        let limit = limit as i64;
        self.episodes(
            &format!(
                "SELECT {EP_COLS} FROM episode WHERE end_ts >= ?1 AND start_ts <= ?2 \
                 ORDER BY end_ts DESC LIMIT ?3"
            ),
            &[&from, &to, &limit],
        )
    }

    /// Episodes that touched an entity with one of these aliases, with the number of matching
    /// aliases, best first.
    pub fn by_aliases(&self, aliases: &[String], limit: usize) -> Result<Vec<(i64, usize)>> {
        if aliases.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; aliases.len()].join(",");
        let sql = format!(
            "SELECT episode_id, COUNT(DISTINCT alias) AS n FROM episode_entity \
             WHERE alias IN ({marks}) GROUP BY episode_id ORDER BY n DESC, episode_id DESC LIMIT {limit}"
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st
            .query_map(params_from_iter(aliases.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as usize))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Full-text search over episode text; the score is positive, larger is better.
    pub fn fts(&self, words: &[String], limit: usize) -> Result<Vec<(i64, f64)>> {
        let q: Vec<String> = words
            .iter()
            .filter(|w| w.chars().all(|c| c.is_alphanumeric()))
            .map(|w| format!("\"{w}\""))
            .collect();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let mut st = self.conn.prepare(
            "SELECT rowid, bm25(episode_fts) FROM episode_fts WHERE episode_fts MATCH ?1 \
             ORDER BY bm25(episode_fts) LIMIT ?2",
        )?;
        let rows = st
            .query_map(params![q.join(" OR "), limit as i64], |r| {
                Ok((r.get::<_, i64>(0)?, -r.get::<_, f64>(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Record one event.
    pub fn insert_event(&self, e: &EventRow) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO event (ts, kind, app, title, host, path, doc, file, request, outcome, episode_id) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                e.ts,
                e.kind,
                e.app,
                e.title,
                e.host,
                e.path,
                e.doc,
                e.file,
                e.request,
                e.outcome,
                e.episode_id
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Events of one episode, newest first.
    pub fn events_of(&self, episode: i64, limit: usize) -> Result<Vec<EventRow>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {EV_COLS} FROM event WHERE episode_id = ?1 ORDER BY ts DESC, id DESC LIMIT ?2"
        ))?;
        let rows = st
            .query_map(params![episode, limit as i64], event_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// The newest events of every episode, newest first.
    pub fn recent_events(&self, limit: usize) -> Result<Vec<EventRow>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {EV_COLS} FROM event ORDER BY ts DESC, id DESC LIMIT ?1"
        ))?;
        let rows = st
            .query_map(params![limit as i64], event_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// The newest requests (non-empty text), newest first.
    pub fn recent_requests(&self, limit: usize) -> Result<Vec<EventRow>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {EV_COLS} FROM event WHERE kind = 'request' AND request <> '' \
             ORDER BY ts DESC, id DESC LIMIT ?1"
        ))?;
        let rows = st
            .query_map(params![limit as i64], event_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Move every event of `from` into `to` and delete `from`.
    pub fn merge_into(&self, from: i64, to: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE event SET episode_id = ?2 WHERE episode_id = ?1",
            params![from, to],
        )?;
        self.delete_episode(from)
    }

    /// Delete an episode with its entities, index row and events.
    pub fn delete_episode(&self, id: i64) -> Result<()> {
        for sql in [
            "DELETE FROM event WHERE episode_id = ?1",
            "DELETE FROM episode_entity WHERE episode_id = ?1",
            "DELETE FROM episode_fts WHERE rowid = ?1",
            "DELETE FROM link WHERE src = ?1 OR dst = ?1",
            "DELETE FROM episode WHERE id = ?1",
        ] {
            self.conn.execute(sql, params![id])?;
        }
        Ok(())
    }

    /// Note a relation between two episodes (`resumed_from`, `interrupted_by`).
    pub fn link(&self, src: i64, dst: i64, kind: &str, ts: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO link (src, dst, type, ts) VALUES (?1,?2,?3,?4)",
            params![src, dst, kind, ts],
        )?;
        Ok(())
    }

    /// Number of links of a type that start at `src`.
    pub fn link_count(&self, src: i64, kind: &str) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM link WHERE src = ?1 AND type = ?2",
            params![src, kind],
            |r| r.get::<_, i64>(0),
        )? as usize)
    }

    /// Delete what has outlived its retention. Returns (events, episodes) removed.
    pub fn prune(&self, now: i64, cfg: &nf_config::HistoryConfig) -> Result<(usize, usize)> {
        let day = 86_400_i64;
        let ev = self.conn.execute(
            "DELETE FROM event WHERE ts < ?1",
            params![now - i64::from(cfg.event_days) * day],
        )?;
        let victims: Vec<i64> = {
            let mut st = self.conn.prepare(
                "SELECT id FROM episode WHERE end_ts < ?1 \
                 OR (status = 'done' AND end_ts < ?2) \
                 OR (status = 'abandoned' AND end_ts < ?3)",
            )?;
            let rows = st
                .query_map(
                    params![
                        now - i64::from(cfg.retention_days) * day,
                        now - i64::from(cfg.done_days) * day,
                        now - i64::from(cfg.abandoned_days) * day
                    ],
                    |r| r.get::<_, i64>(0),
                )?
                .collect::<rusqlite::Result<_>>()?;
            rows
        };
        for id in &victims {
            self.delete_episode(*id)?;
        }
        Ok((ev, victims.len()))
    }

    /// Forget everything from `ts` on. Episodes that began before it are kept up to it.
    pub fn forget_since(&self, ts: i64) -> Result<usize> {
        let n = self
            .conn
            .execute("DELETE FROM event WHERE ts >= ?1", params![ts])?;
        let starts: Vec<i64> = {
            let mut st = self
                .conn
                .prepare("SELECT id FROM episode WHERE start_ts >= ?1")?;
            let rows = st
                .query_map(params![ts], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<_>>()?;
            rows
        };
        for id in &starts {
            self.delete_episode(*id)?;
        }
        self.conn.execute(
            "UPDATE episode SET end_ts = MIN(end_ts, ?1) WHERE end_ts >= ?1",
            params![ts],
        )?;
        Ok(n + starts.len())
    }

    /// Delete the whole diary.
    pub fn clear(&self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM event; DELETE FROM episode; DELETE FROM episode_entity; \
             DELETE FROM episode_fts; DELETE FROM link; VACUUM;",
        )?;
        Ok(())
    }

    /// (events, episodes) stored.
    pub fn counts(&self) -> Result<(usize, usize)> {
        let e: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM event", [], |r| r.get(0))?;
        let p: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM episode", [], |r| r.get(0))?;
        Ok((e as usize, p as usize))
    }

    /// Whether a first event exists (used to tell a fresh diary from an old one).
    pub fn newest_event_ts(&self) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT MAX(ts) FROM event", [], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .optional()?
            .flatten())
    }
}

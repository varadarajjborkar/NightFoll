//! Plain data: what an adapter reports, what the diary stores and what retrieval decides.

use serde::{Deserialize, Serialize};

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A window or app came to the front.
    #[default]
    Focus,
    /// The title of the front window changed.
    Title,
    /// A document, file or URL was opened.
    Open,
    /// The browser moved to another page.
    Navigate,
    /// The user made a request.
    Request,
    /// The agent ran an action.
    Action,
    /// The user went quiet.
    Idle,
}

impl Kind {
    /// Name stored in the diary.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Focus => "focus",
            Kind::Title => "title",
            Kind::Open => "open",
            Kind::Navigate => "navigate",
            Kind::Request => "request",
            Kind::Action => "action",
            Kind::Idle => "idle",
        }
    }

    /// Inverse of [`Kind::as_str`]; unknown names read as a focus event.
    pub fn parse(s: &str) -> Kind {
        match s {
            "title" => Kind::Title,
            "open" => Kind::Open,
            "navigate" => Kind::Navigate,
            "request" => Kind::Request,
            "action" => Kind::Action,
            "idle" => Kind::Idle,
            _ => Kind::Focus,
        }
    }
}

/// One observation from a platform adapter or the agent. Coarse by design: the app, the window
/// title, the URL, a file path and the user's request text. No pixels, no typed text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Obs {
    /// Unix seconds.
    pub ts: i64,
    /// What happened.
    pub kind: Kind,
    /// App name as the platform reports it.
    pub app: String,
    /// Window title.
    pub title: String,
    /// Browser URL of the active tab, if any.
    pub url: Option<String>,
    /// Path of the open document, if the adapter reports one.
    pub file: Option<String>,
    /// The user's request (for `Kind::Request`).
    pub request: Option<String>,
    /// How the request ended, in a few words.
    pub outcome: Option<String>,
}

impl Obs {
    /// A focus or title observation.
    pub fn window(ts: i64, app: &str, title: &str) -> Self {
        Self {
            ts,
            kind: Kind::Focus,
            app: app.into(),
            title: title.into(),
            ..Self::default()
        }
    }

    /// The same with a URL.
    pub fn with_url(mut self, url: &str) -> Self {
        self.url = Some(url.into());
        self
    }

    /// The same with a file path.
    pub fn with_file(mut self, file: &str) -> Self {
        self.file = Some(file.into());
        self
    }

    /// A user request.
    pub fn request(ts: i64, text: &str) -> Self {
        Self {
            ts,
            kind: Kind::Request,
            request: Some(text.into()),
            ..Self::default()
        }
    }
}

/// Where an episode stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The task the user is in now.
    Active,
    /// Left for something else; may be resumed.
    Suspended,
    /// Finished (the user said so).
    Done,
    /// Left with nothing open.
    Abandoned,
}

impl Status {
    /// Name stored in the diary.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::Suspended => "suspended",
            Status::Done => "done",
            Status::Abandoned => "abandoned",
        }
    }

    /// Inverse of [`Status::as_str`].
    pub fn parse(s: &str) -> Status {
        match s {
            "suspended" => Status::Suspended,
            "done" => Status::Done,
            "abandoned" => Status::Abandoned,
            _ => Status::Active,
        }
    }
}

/// A named thing an episode touched: an app, a site or a document.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Entity {
    /// `app`, `site` or `doc`.
    pub kind: String,
    /// Canonical name (`chrome`, `arxiv.org`, `lease.pdf`).
    pub name: String,
}

/// A stretch of related activity.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Episode {
    /// Row id (0 before the first save).
    pub id: i64,
    /// First event, unix seconds.
    pub start_ts: i64,
    /// Last event, unix seconds.
    pub end_ts: i64,
    /// Where it stands.
    pub status: Option<Status>,
    /// The first request of the episode, else a templated label.
    pub goal: String,
    /// Apps seen, in order of first appearance.
    pub apps: Vec<String>,
    /// Entities touched.
    pub entities: Vec<Entity>,
    /// App of the last window event.
    pub resume_app: String,
    /// Title of the last window event.
    pub resume_title: String,
    /// `host/path` of the last URL.
    pub resume_url: String,
    /// Last file path (or its name when paths are not kept).
    pub resume_file: String,
    /// True when suspended with unfinished business.
    pub open_loop: bool,
    /// The request that said "later" (empty when none did).
    pub pending: String,
    /// Events recorded.
    pub n_events: u32,
    /// Requests recorded.
    pub n_requests: u32,
    /// Title words, for full-text search.
    pub text: String,
    /// Times it was picked up again.
    pub resumes: u32,
}

impl Episode {
    /// The status, `Active` when unset.
    pub fn state(&self) -> Status {
        self.status.unwrap_or(Status::Active)
    }
}

/// One stored event.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EventRow {
    /// Row id.
    pub id: i64,
    /// Unix seconds.
    pub ts: i64,
    /// Kind name.
    pub kind: String,
    /// Canonical app name.
    pub app: String,
    /// Cleaned title.
    pub title: String,
    /// URL host.
    pub host: String,
    /// URL path.
    pub path: String,
    /// Document name.
    pub doc: String,
    /// File path.
    pub file: String,
    /// Request text (redacted).
    pub request: String,
    /// Outcome words.
    pub outcome: String,
    /// Episode it belongs to.
    pub episode_id: i64,
}

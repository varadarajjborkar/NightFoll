//! Search-then-select: the general way to act on a request that describes its target instead of
//! naming it ("that song by X", "the cheapest charger", "the email from my professor about the
//! deadline", "the PDF I downloaded yesterday", "a cafe nearby", "the settings for night mode").
//!
//! One pipeline for every source:
//!
//! 1. [`detect`]: is the request open-ended, and what is the short query?
//! 2. [`adapters`]: pick a search source from a table (site search URL, in-app search through the
//!    accessibility tree, local files) and build the calls that show its results.
//! 3. [`read`]: read the candidates into a typed list (title, source, kind, how to open it) and drop
//!    ads and sponsored items by structure.
//! 4. [`rank`]: score candidates against the request and decide: one clear winner, the top
//!    three, or nothing.
//! 5. [`dialog`]: one yes or no for a clear winner; otherwise read the top three and accept "the
//!    second one" or a name; no match stays on the results and hands back.
//!
//! Adding a source is one entry in [`adapters::TABLE`].

pub mod adapters;
pub mod detect;
pub mod dialog;
pub mod flow;
pub mod rank;
pub mod read;

pub use adapters::{adapter_for, Adapter, Reader, Source, TABLE};
pub use detect::{detect, detect_with, Hints, OpenEnded, Verb};
pub use dialog::{parse_pick, Pick, ResultList, SelectReply, SelectSession};
pub use flow::{open_candidate, search, SearchOutcome};
pub use rank::{decide, rank, Decision};
pub use read::{read_elements, read_files};

/// What a candidate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A video.
    Video,
    /// A song, track or album.
    Song,
    /// Something to buy.
    Product,
    /// An email.
    Email,
    /// A file or folder.
    File,
    /// A photo or image.
    Photo,
    /// A place on a map.
    Place,
    /// A setting or preference pane.
    Setting,
    /// A chat or message.
    Message,
    /// A web page or article.
    Page,
}

/// How a chosen candidate is opened.
#[derive(Debug, Clone, PartialEq)]
pub enum Open {
    /// Go to this address.
    Url(String),
    /// Click this accessibility ref (valid until the next tree read).
    Click(String),
    /// Open this file path.
    Path(String),
}

/// One thing found.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// Its title.
    pub title: String,
    /// Channel, sender, shop, folder: where it comes from.
    pub source: String,
    /// What it is.
    pub kind: Kind,
    /// How to open it.
    pub open: Open,
    /// Position among the results as shown, 0-based.
    pub position: usize,
    /// Extra words used for ranking only (preview text, path, price).
    pub extra: String,
    /// Modified time in days ago, for files.
    pub age_days: Option<f64>,
}

impl Candidate {
    /// A short phrase for speech: "Speed hits 1 million, by Speed".
    pub fn spoken(&self) -> String {
        if self.source.is_empty() {
            self.title.clone()
        } else {
            format!("{}, {}", self.title, self.source)
        }
    }
}

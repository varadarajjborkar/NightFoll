//! The screen digest for the planner prompt, stable element ids and per-request tool retrieval.
//!
//! Pure logic, no I/O. The digest is a few hundred tokens built from the executor's `ui_tree`
//! text; the retriever trims the tool catalogue to the tools the request and the screen make
//! likely, so most of a small context window goes to what the user said and what is on screen.

mod digest;
mod ids;
mod mention;
mod retrieve;
mod salience;
mod vocab;

pub use digest::{
    est_tokens, Digest, DigestInput, DigestOpts, Digester, Fact, TabInfo, LEGEND, TAB_LEGEND,
};
pub use ids::{IdEntry, IdMemory};
pub use retrieve::{ScreenHints, Selection, ToolRetriever, CORE};
pub use salience::{
    decide as salience_decide, focus_line, named_element, ordinal_among, ordinal_pick,
    parse_utterance, rank_elements, Cand, Ordinal, Utterance, Verb, Verdict, Weights,
};
pub use vocab::{screen_vocabulary, VocabInput, VocabOpts};

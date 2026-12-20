//! The conversation after a search: one yes or no for a clear winner, otherwise the top three
//! read out and a pick by ordinal or name.
//!
//! [`ResultList`] is the small interface the reference store reads: the list that was last
//! presented, with its ordinals, so "the second one" binds to it. The context-latency workstream
//! owns the general entity store; this module only exposes the list and [`parse_pick`].

use super::detect::Verb;
use super::rank::Decision;
use super::Candidate;
use nf_fuzzy::{similarity, words};

/// The list last presented to the user.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultList {
    /// The short query that produced it.
    pub query: String,
    /// The source id ("youtube").
    pub source: String,
    /// The items, in the order they were read out (ordinal 1 is `items[0]`).
    pub items: Vec<Candidate>,
}

impl ResultList {
    /// The item for a 1-based ordinal.
    pub fn nth(&self, ordinal: usize) -> Option<&Candidate> {
        ordinal.checked_sub(1).and_then(|i| self.items.get(i))
    }
}

/// What the user's words picked.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// The item at this index of the list.
    Index(usize),
    /// A yes to the single offered item.
    Yes,
    /// A no or a cancel.
    No,
    /// Nothing clear.
    Unclear,
}

const ORDINALS: &[(&[&str], usize)] = &[
    (&["first", "1st", "one", "1", "number one", "top"], 1),
    (&["second", "2nd", "two", "2", "number two", "middle"], 2),
    (&["third", "3rd", "three", "3", "number three"], 3),
    (&["fourth", "4th", "four", "4"], 4),
    (&["fifth", "5th", "five", "5"], 5),
];
const YES: &[&str] = &[
    "yes",
    "yeah",
    "yep",
    "yup",
    "sure",
    "ok",
    "okay",
    "correct",
    "right",
    "do it",
    "go ahead",
    "that one",
    "that's it",
    "thats it",
    "exactly",
    "please",
    "play it",
    "open it",
];
const NO: &[&str] = &[
    "no",
    "nope",
    "nah",
    "cancel",
    "never mind",
    "nevermind",
    "stop",
    "neither",
    "none",
    "none of them",
    "forget it",
    "not that",
    "not that one",
];

/// Read the user's answer against the presented list.
pub fn parse_pick(said: &str, list: &ResultList) -> Pick {
    let ws = words(said);
    if ws.is_empty() {
        return Pick::Unclear;
    }
    let joined = ws.join(" ");
    // The last one.
    if ws.iter().any(|w| w == "last" || w == "final") && !list.items.is_empty() {
        return Pick::Index(list.items.len() - 1);
    }
    // Ordinals: "the second one", "number 2", "two".
    for (names, n) in ORDINALS {
        for name in *names {
            let hit = if name.contains(' ') {
                joined.contains(name)
            } else {
                ws.iter().any(|w| w == name)
            };
            if hit {
                // "one" in "that one" is not an ordinal: only count it with an ordinal context.
                if *name == "one"
                    && !(ws.len() == 1
                        || ws.iter().any(|w| {
                            matches!(w.as_str(), "number" | "pick" | "choose" | "take" | "option")
                        }))
                {
                    continue;
                }
                return if *n <= list.items.len() {
                    Pick::Index(n - 1)
                } else {
                    Pick::Unclear
                };
            }
        }
    }
    if NO
        .iter()
        .any(|n| joined == *n || joined.starts_with(&format!("{n} ")))
    {
        return Pick::No;
    }
    // A name: the item whose title or source shares the most of what was said.
    let stop = [
        "the", "one", "by", "from", "with", "that", "play", "open", "please", "a", "an", "of",
        "it", "this", "i", "want", "mean",
    ];
    let key: Vec<&String> = ws.iter().filter(|w| !stop.contains(&w.as_str())).collect();
    if !key.is_empty() {
        let mut best: Option<(usize, f64)> = None;
        let mut second: f64 = 0.0;
        for (i, c) in list.items.iter().enumerate() {
            let hay = words(&format!("{} {}", c.title, c.source));
            let hits = key
                .iter()
                .filter(|k| {
                    hay.iter().any(|h| {
                        h == **k || (k.len() >= 5 && h.len() >= 5 && similarity(k, h) >= 0.8)
                    })
                })
                .count() as f64;
            let s = hits / key.len() as f64;
            match best {
                Some((_, b)) if s <= b => second = second.max(s),
                _ => {
                    if let Some((_, b)) = best {
                        second = b;
                    }
                    best = Some((i, s));
                }
            }
        }
        if let Some((i, s)) = best {
            if s >= 0.5 && s - second > 0.0 {
                return Pick::Index(i);
            }
        }
    }
    if YES
        .iter()
        .any(|y| joined == *y || joined.starts_with(&format!("{y} ")))
    {
        return Pick::Yes;
    }
    Pick::Unclear
}

/// What the session does next.
#[derive(Debug, Clone, PartialEq)]
pub enum SelectReply {
    /// Open this one.
    Open(Candidate),
    /// Say this and keep listening.
    Say(String),
    /// Say this and end: nothing opened.
    Stop(String),
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    YesNo,
    Pick,
}

/// One search-then-select conversation.
#[derive(Debug, Clone)]
pub struct SelectSession {
    /// The list as presented (ordinals bind to it).
    pub list: ResultList,
    verb: Verb,
    state: State,
    /// Items not yet offered after a "no" to a single winner.
    rest: Vec<Candidate>,
    asks: u8,
}

fn verb_word(v: Verb) -> &'static str {
    match v {
        Verb::Play => "Play",
        Verb::Open | Verb::Find => "Open",
    }
}

impl SelectSession {
    /// Start from a decision. `None` for `NoMatch`: the caller says it stopped on the results.
    pub fn start(
        decision: Decision,
        verb: Verb,
        query: &str,
        source: &str,
        others: &[Candidate],
    ) -> Option<(SelectSession, String)> {
        match decision {
            Decision::NoMatch => None,
            Decision::Winner(c) => {
                let q = format!("{} {}?", verb_word(verb), c.spoken());
                let rest: Vec<Candidate> = others
                    .iter()
                    .filter(|o| o.title != c.title)
                    .take(3)
                    .cloned()
                    .collect();
                let s = SelectSession {
                    list: ResultList {
                        query: query.into(),
                        source: source.into(),
                        items: vec![c],
                    },
                    verb,
                    state: State::YesNo,
                    rest,
                    asks: 0,
                };
                Some((s, q))
            }
            Decision::Top(items) => {
                let line = read_out(&items);
                let s = SelectSession {
                    list: ResultList {
                        query: query.into(),
                        source: source.into(),
                        items,
                    },
                    verb,
                    state: State::Pick,
                    rest: vec![],
                    asks: 0,
                };
                Some((s, line))
            }
        }
    }

    /// Feed the user's next words.
    pub fn reply(&mut self, said: &str) -> SelectReply {
        let pick = parse_pick(said, &self.list);
        match (&self.state, pick) {
            (State::YesNo, Pick::Yes | Pick::Index(0)) => {
                SelectReply::Open(self.list.items[0].clone())
            }
            (State::YesNo, Pick::No) => {
                if self.rest.is_empty() {
                    return SelectReply::Stop("Okay. I left the results open.".into());
                }
                self.list.items = std::mem::take(&mut self.rest);
                self.state = State::Pick;
                self.asks = 0;
                SelectReply::Say(read_out(&self.list.items))
            }
            (State::Pick, Pick::Index(i)) => SelectReply::Open(self.list.items[i].clone()),
            (State::Pick, Pick::No) => SelectReply::Stop("Okay. I left the results open.".into()),
            (_, Pick::Yes) if self.state == State::Pick => {
                if self.list.items.len() == 1 {
                    SelectReply::Open(self.list.items[0].clone())
                } else {
                    self.unclear()
                }
            }
            _ => self.unclear(),
        }
    }

    fn unclear(&mut self) -> SelectReply {
        self.asks += 1;
        if self.asks >= 2 {
            return SelectReply::Stop(
                "I could not tell which one. I left the results open.".into(),
            );
        }
        match self.state {
            State::YesNo => SelectReply::Say(format!(
                "{} {}? Say yes or no.",
                verb_word(self.verb),
                self.list.items[0].spoken()
            )),
            State::Pick => {
                SelectReply::Say("Which one? Say first, second or third, or a name.".into())
            }
        }
    }
}

fn read_out(items: &[Candidate]) -> String {
    let names = ["First", "Second", "Third"];
    let mut s = String::from(if items.len() == 1 {
        "I found one. "
    } else {
        "I found a few. "
    });
    for (i, c) in items.iter().take(3).enumerate() {
        s.push_str(&format!("{}: {}. ", names[i], c.spoken()));
    }
    s.push_str("Which one?");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{Kind, Open};

    fn c(t: &str, s: &str, i: usize) -> Candidate {
        Candidate {
            title: t.into(),
            source: s.into(),
            kind: Kind::Video,
            open: Open::Click(format!("e{i}")),
            position: i,
            extra: String::new(),
            age_days: None,
        }
    }

    fn list() -> ResultList {
        ResultList {
            query: "q".into(),
            source: "youtube".into(),
            items: vec![
                c("Rain sounds for sleeping", "Calm Rain", 0),
                c("Thunderstorm ambience", "Nature Co", 1),
                c("Rain on a tin roof", "Cabin", 2),
            ],
        }
    }

    #[test]
    fn ordinals_bind_to_the_presented_list() {
        let l = list();
        assert_eq!(parse_pick("the second one", &l), Pick::Index(1));
        assert_eq!(parse_pick("third", &l), Pick::Index(2));
        assert_eq!(parse_pick("number one", &l), Pick::Index(0));
        assert_eq!(parse_pick("the last one", &l), Pick::Index(2));
        assert_eq!(parse_pick("fifth", &l), Pick::Unclear);
        assert_eq!(l.nth(2).unwrap().title, "Thunderstorm ambience");
    }

    #[test]
    fn names_pick_by_title_or_source() {
        let l = list();
        assert_eq!(parse_pick("the one by Nature Co", &l), Pick::Index(1));
        assert_eq!(parse_pick("tin roof", &l), Pick::Index(2));
        assert_eq!(parse_pick("banana", &l), Pick::Unclear);
    }

    #[test]
    fn yes_and_no() {
        let l = list();
        assert_eq!(parse_pick("yes please", &l), Pick::Yes);
        assert_eq!(parse_pick("no", &l), Pick::No);
        assert_eq!(parse_pick("never mind", &l), Pick::No);
    }

    #[test]
    fn a_winner_takes_one_yes() {
        let (mut s, q) = SelectSession::start(
            Decision::Winner(c("Speed hits 1 million", "Speed", 0)),
            Verb::Play,
            "q",
            "youtube",
            &[],
        )
        .unwrap();
        assert_eq!(q, "Play Speed hits 1 million, Speed?");
        assert!(matches!(s.reply("yeah"), SelectReply::Open(x) if x.position == 0));
    }

    #[test]
    fn no_to_a_winner_reads_the_next_ones() {
        let others = vec![c("A one", "x", 0), c("B two", "y", 1), c("C three", "z", 2)];
        let (mut s, _) = SelectSession::start(
            Decision::Winner(others[0].clone()),
            Verb::Open,
            "q",
            "youtube",
            &others,
        )
        .unwrap();
        match s.reply("no") {
            SelectReply::Say(t) => assert!(t.contains("First: B two")),
            r => panic!("{r:?}"),
        }
        assert!(matches!(s.reply("the second one"), SelectReply::Open(x) if x.title == "C three"));
    }

    #[test]
    fn top_three_then_a_pick_or_a_stop() {
        let l = list();
        let (mut s, q) = SelectSession::start(
            Decision::Top(l.items.clone()),
            Verb::Open,
            "q",
            "youtube",
            &[],
        )
        .unwrap();
        assert!(q.starts_with("I found a few."));
        assert!(matches!(s.reply("second"), SelectReply::Open(x) if x.source == "Nature Co"));
        let (mut s, _) = SelectSession::start(
            Decision::Top(l.items.clone()),
            Verb::Open,
            "q",
            "youtube",
            &[],
        )
        .unwrap();
        assert!(matches!(s.reply("hmm"), SelectReply::Say(_)));
        assert!(matches!(s.reply("hmm hmm"), SelectReply::Stop(_)));
        let (mut s, _) =
            SelectSession::start(Decision::Top(l.items), Verb::Open, "q", "youtube", &[]).unwrap();
        assert!(matches!(s.reply("none of them"), SelectReply::Stop(_)));
    }

    #[test]
    fn no_match_starts_no_session() {
        assert!(SelectSession::start(Decision::NoMatch, Verb::Open, "q", "youtube", &[]).is_none());
    }
}

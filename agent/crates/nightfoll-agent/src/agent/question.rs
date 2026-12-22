//! A question put to the agent gets a reply and never an action. The answer is read from the
//! window the user looks at, what the computer reports through read-only tools and what was
//! asked before. A question meant for someone else in the room stays unanswered.

use super::*;

/// The reply when the question is for the agent and nothing it can read holds the answer.
pub(crate) const NOT_SEEN: &str = "I don't see that on the screen.";

/// How long an answer stays something a follow-up can point at.
const FOLLOW_UP_TTL: Duration = Duration::from_secs(120);

/// Longest window text shown to the model, in characters (about 1500 tokens).
const WINDOW_CHARS: usize = 6000;

const WH: &[&str] = &[
    "what", "what's", "whats", "who", "who's", "whos", "whose", "whom", "when", "when's", "where",
    "where's", "why", "how", "how's", "which",
];
const AUX: &[&str] = &[
    "is", "isn't", "are", "aren't", "am", "was", "were", "do", "does", "doesn't", "did", "has",
    "have", "had", "will", "would", "can", "could", "should", "shall",
];
const FILLERS: &[&str] = &[
    "uh", "um", "uhh", "umm", "hmm", "okay", "ok", "so", "and", "but", "hey", "yeah", "well",
    "then", "now", "also", "wait", "oh", "ah",
];

/// What the computer is asked for when the question names it: words, tool.
const READINGS: &[(&[&str], &str)] = &[
    (&["volume", "loud", "sound", "mute"], "audio_get_volume"),
    (&["bright", "dim"], "display_get_brightness"),
    (&["dark mode", "light mode"], "display_get_dark_mode"),
    (
        &["wifi", "wi-fi", "wi fi", "bluetooth", "airplane", "disturb"],
        "system_get_toggle",
    ),
    (&["dock", "taskbar", "pinned"], "dock_list"),
    (&["running", "apps are open"], "app_list_running"),
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// One sentence that asks something about the world, not about the person spoken to.
fn asks_to_know(sentence: &str) -> bool {
    let w = words(sentence);
    let w: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .skip_while(|w| FILLERS.contains(w))
        .collect();
    let Some(&first) = w.first() else {
        return false;
    };
    if !(sentence.trim_end().ends_with('?') || WH.contains(&first) || AUX.contains(&first)) {
        return false;
    }
    // "did you eat?", "what do you want?": the person asked about is the listener. "Do you see",
    // "can you tell me" only frame a question about something else.
    let you = w.iter().take(3).position(|x| *x == "you" || *x == "your");
    you.is_none_or(|i| {
        AUX.contains(&first)
            && w.get(i + 1)
                .is_some_and(|v| ["see", "know", "tell", "check"].contains(v))
    })
}

/// Frames around a question: "can you tell me", "do you know". They ask for the answer, not for
/// an action.
const ASK_FRAMES: &[&str] = &[
    "can you tell me",
    "could you tell me",
    "will you tell me",
    "can you see",
    "could you see",
    "do you see",
    "do you know",
    "tell me",
    "can you check",
    "could you check",
];

/// The words without the frame, when a question is left: "what's the total, can you tell me?".
fn unframed(said: &str) -> String {
    let mut low = said.to_lowercase().replace('\u{2019}', "'");
    // "What takes the most, like which one?": the word fills a pause.
    for w in WH {
        low = low.replace(&format!(" like {w} "), &format!(" {w} "));
    }
    for f in ASK_FRAMES {
        if let Some(i) = low.find(f) {
            let rest = format!("{}{}", &low[..i], &low[i + f.len()..]);
            let q = rest.split_inclusive(['.', '?', '!', ',']).any(|c| {
                words(c)
                    .iter()
                    .find(|w| !FILLERS.contains(&w.as_str()))
                    .is_some_and(|w| WH.contains(&w.as_str()) || w == "if" || w == "whether")
            });
            if q {
                return rest;
            }
        }
    }
    low
}

/// A question put, with no request in it.
pub(crate) fn open_question(said: &str) -> bool {
    let said = &unframed(said);
    if evidence::clearly_asks(said) || nf_chains::gate::says_not_done(said) {
        return false;
    }
    // "How about closing this tab?" offers to have it done.
    if words(said)
        .windows(3)
        .any(|w| w[0] == "how" && w[1] == "about" && w[2].len() > 4 && w[2].ends_with("ing"))
    {
        return false;
    }
    // "When did they last pay us?" holds a verb the gate knows, and asks all the same. Offers
    // put as questions ("why don't you", "how about closing it") are requests.
    let w = words(said);
    let mut w = w
        .iter()
        .map(String::as_str)
        .skip_while(|w| FILLERS.contains(w));
    let wh = w.next().is_some_and(|f| WH.contains(&f))
        && !w
            .next()
            .is_some_and(|n| ["don't", "not", "about"].contains(&n))
        && !w.any(|x| x == "you");
    // "Do I need an umbrella?", "is it late?": a state asked about, whatever verb follows.
    let state =
        said.contains('?') && !words(said).iter().any(|x| x == "you" || x == "possible") && {
            let w = words(said);
            let mut w = w
                .iter()
                .map(String::as_str)
                .skip_while(|w| FILLERS.contains(w));
            w.next().is_some_and(|f| {
                [
                    "do", "does", "did", "is", "are", "was", "were", "am", "has", "have",
                ]
                .contains(&f)
            }) && w.next().is_some_and(|n| {
                [
                    "i", "it", "they", "he", "she", "we", "the", "this", "that", "there", "my",
                ]
                .contains(&n)
            })
        };
    if !wh && !state && (nf_chains::gate::has_request(said) || nf_chains::gate::is_correction(said))
    {
        return false;
    }
    said.split_inclusive(['.', '?', '!']).any(asks_to_know)
}

/// Every number in `text`, with the commas that group thousands removed.
fn numbers(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &x) in c.iter().enumerate() {
        if x.is_ascii_digit() {
            cur.push(x);
        } else if !(x == ',' && !cur.is_empty() && c.get(i + 1).is_some_and(char::is_ascii_digit))
            && !cur.is_empty()
        {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    // "06:45" and "6:45" are the same time.
    out.iter()
        .map(|n| match n.trim_start_matches('0') {
            "" => "0".to_string(),
            t => t.to_string(),
        })
        .collect()
}

/// Whether an answer rests on what was read: the line it quotes is there, every number in it is
/// there exactly, and so is every name (a capitalised word inside a sentence).
fn sourced(reply: &str, line: &str, evidence: &str) -> bool {
    let ev = words(evidence);
    let nums = numbers(evidence);
    let quoted = words(line);
    let hit = quoted.iter().filter(|w| ev.contains(w)).count();
    if quoted.is_empty() || hit * 100 < quoted.len() * 60 {
        return false;
    }
    if !numbers(reply).iter().all(|n| nums.contains(n)) {
        return false;
    }
    let mut start = true;
    for tok in reply.split_whitespace() {
        let name = tok
            .chars()
            .find(|c| c.is_alphanumeric())
            .is_some_and(char::is_uppercase);
        if name && !start && !words(tok).iter().all(|w| w == "i" || ev.contains(w)) {
            return false;
        }
        start = tok.ends_with(['.', '?', '!', ':']);
    }
    true
}

/// The text of a window as lines: what sits side by side is one line, so a name keeps its value.
pub(crate) fn window_text(els: &[nf_screen::Element]) -> String {
    let mut lines: Vec<(Option<i64>, String)> = Vec::new();
    for e in els {
        let mut text = e.label.trim().to_string();
        let v = e.value.trim();
        if !v.is_empty() && v != text {
            text = format!("{text} {v}").trim().to_string();
        }
        if text.is_empty() {
            continue;
        }
        let mid = e.frame.map(|(_, y, _, h)| y + h / 2);
        match lines.last_mut() {
            Some((m, line)) if mid.zip(*m).is_some_and(|(a, b)| (a - b).abs() <= 8) => {
                if !line.contains(&text) {
                    line.push_str(" | ");
                    line.push_str(&text);
                }
            }
            _ => lines.push((mid, text)),
        }
    }
    let mut out = String::new();
    for (_, l) in lines {
        if out.len() + l.len() > WINDOW_CHARS {
            break;
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

impl Agent {
    /// Turn answering on (the binary does; tests with a scripted model leave it off).
    pub fn set_answer_questions(&mut self, on: bool) {
        self.answer_questions = on;
    }

    pub(super) fn answers(&self, said: &str) -> bool {
        self.answer_questions && open_question(said)
    }

    /// What the computer reports about the things the question names.
    async fn readings(&self, said: &str, cancel: &CancelToken) -> String {
        let said = said.to_lowercase();
        let mut out = String::new();
        for (names, tool) in READINGS {
            if !names.iter().any(|n| said.contains(n)) {
                continue;
            }
            let o = self
                .mcp
                .call_tool(tool, json!({}), Self::call_opts(cancel, 1500))
                .await;
            if let Ok(o) = o {
                if o.ok {
                    out.push_str(&o.summary);
                    // "3 apps pinned to the Dock." has the names in its data only.
                    let list = o.data.get("apps").or_else(|| o.data.get("items"));
                    let names: Vec<&str> = list
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().or_else(|| v.get("name")?.as_str()))
                        .collect();
                    if !names.is_empty() {
                        out.push_str(&format!(" They are: {}.", names.join(", ")));
                    }
                    out.push('\n');
                }
            }
        }
        out
    }

    /// Answer the question, or leave it. `false` when the words want something done after all,
    /// or the model gave no judgement: the request then goes the ordinary way.
    pub(super) async fn answer_question(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        let els = self
            .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
            .await
            .unwrap_or_default();
        let window = window_text(&els);
        let block = self.context_block(cancel, &tr.text).await.text;
        let readings = self.readings(&tr.text, cancel).await;
        let earlier = self
            .answered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(at, _, _)| at.elapsed() < FOLLOW_UP_TTL)
            .map(|(_, q, a)| format!("They asked before: \"{q}\" You answered: \"{a}\"\n"))
            .collect::<String>();
        let evidence = format!("{window}\n{readings}\n{block}\n{earlier}");
        let shown = format!(
            "Text of the window they are looking at:\n{window}\n\
             What the computer reports:\n{readings}{block}\n\n{earlier}They now say: {}",
            tr.text
        );
        let g = trace.stage("answer");
        let answer = self.planner.answer(&shown).await;
        g.finish();
        let Some(a) = answer else {
            return false;
        };
        match a.meant_for.as_str() {
            "action" => return false,
            // A question whose answer stands in the window is not left unanswered.
            "person" if a.reply.trim().is_empty() || !sourced(&a.reply, &a.line, &evidence) => {
                rep.rules.push("question.not_for_me".into());
                rep.route = Route::Ignored;
                return true;
            }
            _ => {}
        }
        let text = if !a.reply.trim().is_empty() && sourced(&a.reply, &a.line, &evidence) {
            rep.rules.push("question.answered".into());
            let text = a.reply.trim().to_string();
            let mut seen = self.answered.lock().unwrap_or_else(|e| e.into_inner());
            seen.push((Instant::now(), tr.text.clone(), text.clone()));
            let extra = seen.len().saturating_sub(3);
            seen.drain(..extra);
            text
        } else {
            rep.rules.push("question.not_seen".into());
            NOT_SEEN.to_string()
        };
        rep.route = Route::Reply;
        rep.message = text.clone();
        rep.reply = Some(text);
        self.record_reply(tr, rep);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_told_from_a_request_and_from_talk_about_the_listener() {
        for said in [
            "How much free space is there on this thing?",
            "And what's taking the most, like which one?",
            "Who set it up, uh, do you see?",
            "Where is it happening?",
            "Is the charger plugged in or not?",
            "What's my volume at right now?",
            "And the brightness?",
            "Uh, when is this thing arriving?",
            "Who's the seller of this, can you tell me?",
            "Is it running late?",
            "Do I need an umbrella, what's the chance of rain?",
            "when do I have to hand this in",
            "What's the total, can you tell me?",
            "And when did they last pay us?",
            "can you tell me who sent this",
            "And how about tonight?",
        ] {
            assert!(open_question(said), "{said}");
        }
        for said in [
            "Could you open the invoice?",
            "Can you close this window?",
            "Why don't you open Notes?",
            "Did you pack the chargers, or should I?",
            "What do you want for dinner tomorrow?",
            "How are you doing, long time no see?",
            "Are you coming to the match on Sunday?",
            "Ugh, that many. I'm not dealing with it now.",
            "Open the second one",
            "How about closing this tab?",
            "What's this, close it.",
            "Can you check the box for the newsletter?",
        ] {
            assert!(!open_question(said), "{said}");
        }
    }

    #[test]
    fn an_answer_needs_its_source_and_exact_numbers() {
        let ev = "Total | Rs 12,450\nClient | Marigold Traders\nDeparts | 06:45 AM";
        assert!(sourced("The total is Rs 12450.", "Total | Rs 12,450", ev));
        assert!(sourced(
            "It is for Marigold Traders.",
            "Client | Marigold Traders",
            ev
        ));
        assert!(sourced("It leaves at 6:45.", "Departs | 06:45 AM", ev));
        assert!(!sourced("The total is Rs 12,540.", "Total | Rs 12,450", ev));
        assert!(!sourced(
            "It is for Orchid Traders.",
            "Client | Marigold Traders",
            ev
        ));
        assert!(!sourced("Yes.", "", ev));
        assert!(!sourced("Yes.", "The meeting moved to Friday", ev));
    }
}

use async_trait::async_trait;
use nf_core_types::{CancelToken, SourceError, Transcript, TranscriptSource};
use nf_safety::{Answer, ConfirmPrompt, Confirmer};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

/// Reads utterances from standard input, one per line. Used by the REPL.
/// Lines starting with `:` are returned as-is for the caller to interpret.
pub struct StdinSource {
    lines: tokio::io::Lines<BufReader<tokio::io::Stdin>>,
}

impl StdinSource {
    /// Attach to stdin.
    pub fn new() -> Self {
        Self {
            lines: BufReader::new(tokio::io::stdin()).lines(),
        }
    }
}

impl Default for StdinSource {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl TranscriptSource for StdinSource {
    async fn next_transcript(&mut self) -> Result<Option<Transcript>, SourceError> {
        loop {
            match self.lines.next_line().await {
                Ok(Some(l)) if l.trim().is_empty() => continue,
                Ok(Some(l)) => return Ok(Some(Transcript::from_text(l.trim()))),
                Ok(None) => return Ok(None),
                Err(e) => return Err(SourceError::Failed(e.to_string())),
            }
        }
    }
}

/// Asks for confirmation on the terminal.
pub struct StdinConfirmer;

fn parse_answer(line: &str) -> Answer {
    let l = line.trim().to_lowercase();
    match l.as_str() {
        "y" | "yes" | "yeah" | "yep" | "yup" | "sure" | "ok" | "okay" | "confirm" | "go ahead"
        | "do it" => Answer::Yes,
        _ => Answer::No,
    }
}

#[async_trait]
impl Confirmer for StdinConfirmer {
    async fn confirm(
        &self,
        prompt: &ConfirmPrompt,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Answer {
        eprintln!("? {} [y/N] ", prompt.text);
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        tokio::select! {
            r = tokio::time::timeout(timeout, lines.next_line()) => match r {
                Ok(Ok(Some(l))) => parse_answer(&l),
                Ok(_) => Answer::No,
                Err(_) => Answer::Timeout,
            },
            _ = cancel.cancelled() => Answer::No,
        }
    }
}

/// How a spoken reply to a question reads. `None`: it is neither a yes nor a no.
pub fn spoken_answer(text: &str) -> Option<Answer> {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(&w.as_str()));
    if has(&[
        "no", "nope", "don't", "dont", "not", "cancel", "stop", "never", "wait", "nah",
    ]) {
        return Some(Answer::No);
    }
    if words.len() <= 6
        && has(&[
            "yes", "yeah", "yep", "yup", "sure", "okay", "ok", "confirm", "go", "send", "do",
            "correct", "right",
        ])
    {
        return Some(Answer::Yes);
    }
    None
}

/// Asks by voice: the question shows on screen and the next thing the user says is the answer
/// ("yes" or "no"). The listen loop feeds it with [`VoiceConfirmer::hear`] while the request that
/// asked is still waiting. Nothing is read from the keyboard.
pub struct VoiceConfirmer {
    slot: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<Answer>>>,
}

impl VoiceConfirmer {
    /// The one confirmer of this process (the listen loop and the agent share it).
    pub fn global() -> std::sync::Arc<VoiceConfirmer> {
        static G: std::sync::OnceLock<std::sync::Arc<VoiceConfirmer>> = std::sync::OnceLock::new();
        G.get_or_init(|| {
            std::sync::Arc::new(VoiceConfirmer {
                slot: std::sync::Mutex::new(None),
            })
        })
        .clone()
    }

    /// Whether a question is waiting for an answer.
    pub fn is_waiting(&self) -> bool {
        self.slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Offer a spoken utterance as the answer. `true` when it was a yes or a no and is used up;
    /// `false` when it was something else: the question is dropped as a no and the words are
    /// then a new request.
    pub fn hear(&self, text: &str) -> bool {
        let Some(tx) = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return false;
        };
        match spoken_answer(text) {
            Some(a) => {
                let _ = tx.send(a);
                true
            }
            None => {
                let _ = tx.send(Answer::No);
                false
            }
        }
    }
}

#[async_trait]
impl Confirmer for VoiceConfirmer {
    async fn confirm(
        &self,
        prompt: &ConfirmPrompt,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Answer {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        eprintln!("? {} Say yes or no.", prompt.text);
        let a = tokio::select! {
            r = tokio::time::timeout(timeout, rx) => match r {
                Ok(Ok(a)) => a,
                Ok(Err(_)) => Answer::No,
                Err(_) => Answer::Timeout,
            },
            _ = cancel.cancelled() => Answer::No,
        };
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_answers() {
        for y in ["yes", "Yes, send it.", "yeah go ahead", "okay", "send it"] {
            assert_eq!(spoken_answer(y), Some(Answer::Yes), "{y}");
        }
        for n in ["no", "No don't send it", "cancel", "stop", "not yet"] {
            assert_eq!(spoken_answer(n), Some(Answer::No), "{n}");
        }
        assert_eq!(spoken_answer("open Chrome"), None);
    }

    #[tokio::test]
    async fn a_spoken_yes_answers_a_waiting_question() {
        let c = VoiceConfirmer::global();
        let cancel = CancelToken::new();
        let p = ConfirmPrompt {
            text: "Send it?".into(),
            items: vec![],
        };
        let asked = tokio::spawn({
            let c = c.clone();
            let cancel = cancel.clone();
            async move { c.confirm(&p, Duration::from_secs(5), &cancel).await }
        });
        while !c.is_waiting() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(c.hear("yes please"));
        assert_eq!(asked.await.unwrap(), Answer::Yes);
        assert!(!c.hear("yes"), "nothing is waiting any more");
    }

    #[test]
    fn answers_parse_conservatively() {
        assert_eq!(parse_answer("Yes"), Answer::Yes);
        assert_eq!(parse_answer(" y "), Answer::Yes);
        assert_eq!(parse_answer("no"), Answer::No);
        assert_eq!(parse_answer("maybe"), Answer::No);
        assert_eq!(parse_answer(""), Answer::No);
    }
}

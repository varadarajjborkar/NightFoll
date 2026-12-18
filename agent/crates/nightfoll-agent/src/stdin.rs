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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_parse_conservatively() {
        assert_eq!(parse_answer("Yes"), Answer::Yes);
        assert_eq!(parse_answer(" y "), Answer::Yes);
        assert_eq!(parse_answer("no"), Answer::No);
        assert_eq!(parse_answer("maybe"), Answer::No);
        assert_eq!(parse_answer(""), Answer::No);
    }
}

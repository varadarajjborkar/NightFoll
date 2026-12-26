//! Keeps the first part of every planner prompt read on the server.
//!
//! The chat template puts the tools before everything else, and the tools that are offered change
//! from request to request, so a prompt seldom begins like the one before it and was read from its
//! first word: about two thousand tokens a second, half of the time a request takes. The same few
//! tools always come first. That part is sent alone, in the background, and the next prompt goes
//! on from it. The model reads the same words as before, so its answers stay the same.
//!
//! This is for a llama.cpp server. One that does not know the calls is left alone after the first try.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::sync::OnceCell;

use crate::client::ChatClient;

/// The part all prompts share, and whether it is being read right now.
#[derive(Debug)]
pub struct Warm {
    client: ChatClient,
    system: String,
    always: Vec<Value>,
    another: Value,
    prefix: OnceCell<Vec<i64>>,
    off: AtomicBool,
    busy: AtomicBool,
}

/// How many tokens two lists have in common from their start.
fn shared(a: &[i64], b: &[i64]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

impl Warm {
    /// `always` are the tools every request begins with, `another` one that is not among them.
    pub fn new(
        client: ChatClient,
        system: String,
        always: Vec<Value>,
        another: Value,
    ) -> Arc<Self> {
        Arc::new(Self {
            client,
            system,
            always,
            another,
            prefix: OnceCell::new(),
            off: AtomicBool::new(false),
            busy: AtomicBool::new(false),
        })
    }

    /// The tokens of a prompt with these tools, as the server's own template writes it.
    async fn tokens(&self, tools: &[Value]) -> Option<Vec<i64>> {
        let messages = [
            json!({"role": "system", "content": self.system}),
            json!({"role": "user", "content": "x"}),
        ];
        let mut body = self.client.build_request(&messages, tools);
        body["stream"] = json!(false);
        let prompt = self.client.post_root("apply-template", &body).await?;
        let prompt = prompt.get("prompt")?.as_str()?;
        let body = json!({"content": prompt, "parse_special": true, "add_special": true});
        let t = self.client.post_root("tokenize", &body).await?;
        t.get("tokens")?
            .as_array()?
            .iter()
            .map(Value::as_i64)
            .collect()
    }

    async fn common(&self) -> Option<Vec<i64>> {
        let a = self.tokens(&self.always).await?;
        let mut more = self.always.clone();
        more.push(self.another.clone());
        let b = self.tokens(&more).await?;
        let n = shared(&a, &b);
        // Less than this is read in no time.
        (n > 200).then(|| a[..n].to_vec())
    }

    /// Have the shared part read, unless that is under way. Returns how many tokens it has.
    pub async fn keep(&self) -> Option<usize> {
        if self.off.load(Ordering::SeqCst) || self.busy.swap(true, Ordering::SeqCst) {
            return None;
        }
        let n = self.read().await;
        self.busy.store(false, Ordering::SeqCst);
        n
    }

    async fn read(&self) -> Option<usize> {
        let prefix = self
            .prefix
            .get_or_try_init(|| async { self.common().await.ok_or(()) })
            .await;
        let Ok(prefix) = prefix else {
            self.off.store(true, Ordering::SeqCst);
            tracing::debug!("this model server keeps no prompt parts");
            return None;
        };
        let body = json!({
            "prompt": prefix, "n_predict": 1, "temperature": 0, "cache_prompt": true,
        });
        self.client.post_root("completion", &body).await?;
        Some(prefix.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_part_ends_where_the_prompts_differ() {
        assert_eq!(shared(&[1, 2, 3, 4], &[1, 2, 9, 4]), 2);
        assert_eq!(shared(&[1, 2], &[1, 2, 3]), 2);
        assert_eq!(shared(&[], &[1]), 0);
    }
}

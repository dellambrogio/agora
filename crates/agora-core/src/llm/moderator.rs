//! Who takes the floor in a group call when I didn't address anyone: a quick Claude Haiku call that picks every persona
//! with something useful to add, in a sensible order.

use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use tokio::sync::mpsc;
use serde_json::{Value, json};

use super::LlmError;
use super::sse::{Assembler, SseParser, Step};
use crate::secrets::SecretStore;

pub const MODERATOR_MODEL: &str = "claude-haiku-5-5";

/// What the moderator sees: the personas (name, role) and the end of the conversation (speaker, text).
#[derive(Clone, Debug, PartialEq)]
pub struct ModeratorRequest {
    pub personas: Vec<(String, String)>,
    pub recent: Vec<(String, String)>,
}

pub trait Moderator: Send + Sync {
    /// Names of the personas that should answer, in order, each as soon as it is known (so the first speaker can
    /// start before the whole list is decided). May yield nothing.
    fn choose(&self, request: ModeratorRequest) -> BoxStream<'static, Result<String, LlmError>>;
}

const SYSTEM: &str = "You moderate a voice call between a user and several AI personas with different expertise. \
Given the personas and the latest messages, decide who should answer the user's last message, and in what order. \
Include every persona that has something genuinely useful to add from its own expertise; leave out a persona that \
would only repeat the others or has nothing relevant to say. Put first the persona whose expertise fits best. If the \
message is small talk or meant for the group, pick one or two. Pick at least one. Answer with the chosen names only, \
exactly as written, separated by commas, best first: no other words.";

impl ModeratorRequest {
    pub fn body(&self) -> Value {
        let personas: Vec<String> = self.personas.iter().map(|(n, r)| format!("- {n}: {r}")).collect();
        let recent: Vec<String> = self.recent.iter().map(|(who, text)| format!("[{who}]: {text}")).collect();
        let prompt = format!(
            "Personas in the call:\n{}\n\nLatest messages (the last one is the user's):\n{}\n\nWho should answer?",
            personas.join("\n"),
            recent.join("\n")
        );
        json!({
            "model": MODERATOR_MODEL,
            "max_tokens": 100,
            "stream": true,
            "system": SYSTEM,
            "messages": [{ "role": "user", "content": prompt }],
            "thinking": { "type": "disabled" },
            "output_config": { "effort": "low" },
        })
    }

    /// The persona name `raw` refers to (exact, or case-insensitive), if any.
    pub fn resolve(&self, raw: &str) -> Option<String> {
        let raw = raw.trim().trim_matches(|c: char| !c.is_alphanumeric());
        self.personas.iter().map(|(n, _)| n).find(|n| n.eq_ignore_ascii_case(raw)).cloned()
    }
}

/// Splits streamed text into complete comma-separated names.
#[derive(Default)]
pub struct NameSplitter {
    buf: String,
}

impl NameSplitter {
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut out = Vec::new();
        while let Some(i) = self.buf.find([',', '\n']) {
            let name: String = self.buf.drain(..=i).collect();
            out.push(name[..name.len() - 1].trim().to_string());
        }
        out
    }
    pub fn finish(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.buf).trim().to_string();
        (!rest.is_empty()).then_some(rest)
    }
}

pub struct ClaudeModerator {
    http: reqwest::Client,
    secrets: Arc<dyn SecretStore>,
    url: String,
}

impl ClaudeModerator {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_url(secrets, super::claude::API_URL)
    }

    pub fn with_url(secrets: Arc<dyn SecretStore>, url: &str) -> Self {
        let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(10)).build().expect("HTTP client");
        Self { http, secrets, url: url.into() }
    }
}

impl Moderator for ClaudeModerator {
    fn choose(&self, request: ModeratorRequest) -> BoxStream<'static, Result<String, LlmError>> {
        let (tx, rx) = mpsc::channel(8);
        let key = self.secrets.api_key();
        let call = self.http.post(&self.url).header("anthropic-version", super::claude::API_VERSION).json(&request.body());
        tokio::spawn(async move {
            let result = async {
                let Ok(Some(key)) = key else { return Err(LlmError::NoKey) };
                let mut resp = call.header("x-api-key", key).send().await.map_err(|e| LlmError::Network(e.without_url().to_string()))?;
                let status = resp.status().as_u16();
                if status != 200 {
                    return Err(LlmError::Api { status, message: resp.text().await.unwrap_or_default() });
                }
                let (mut sse, mut asm, mut names) = (SseParser::default(), Assembler::default(), NameSplitter::default());
                let mut sent = Vec::new();
                let send = |raw: String, sent: &mut Vec<String>| {
                    let name = request.resolve(&raw).filter(|n| !sent.contains(n));
                    if let Some(n) = &name {
                        sent.push(n.clone());
                    }
                    name
                };
                while let Some(chunk) = resp.chunk().await.map_err(|e| LlmError::Network(e.without_url().to_string()))? {
                    for ev in sse.push(&String::from_utf8_lossy(&chunk)) {
                        match asm.apply(&ev) {
                            Step::Text(t) => {
                                for raw in names.push(&t) {
                                    if let Some(n) = send(raw, &mut sent) {
                                        let _ = tx.send(Ok(n)).await;
                                    }
                                }
                            }
                            Step::Finished => {
                                if let Some(raw) = names.finish()
                                    && let Some(n) = send(raw, &mut sent)
                                {
                                    let _ = tx.send(Ok(n)).await;
                                }
                                return Ok(());
                            }
                            Step::Error { kind, message } => return Err(LlmError::Api { status: 200, message: format!("{kind}: {message}") }),
                            Step::Nothing => {}
                        }
                    }
                }
                Ok(())
            }
            .await;
            if let Err(e) = result {
                let _ = tx.send(Err(e)).await;
            }
        });
        futures_util::stream::unfold(rx, |mut rx| async { rx.recv().await.map(|i| (i, rx)) }).boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req() -> ModeratorRequest {
        ModeratorRequest {
            personas: vec![("Architect".into(), "Designs systems.".into()), ("Therapist".into(), "Listens.".into())],
            recent: vec![("User".into(), "I'm stressed about this rewrite.".into())],
        }
    }

    #[test]
    fn body_is_a_small_streamed_haiku_call() {
        let b = req().body();
        assert_eq!(b["model"], "claude-haiku-5-5");
        assert_eq!(b["stream"], true);
        assert_eq!(b["thinking"], json!({ "type": "disabled" }));
        assert_eq!(b["output_config"], json!({ "effort": "low" }));
        let prompt = b["messages"][0]["content"].as_str().unwrap();
        assert!(prompt.contains("- Architect: Designs systems.") && prompt.contains("[User]: I'm stressed"));
    }

    #[test]
    fn names_are_split_as_they_stream_and_resolved() {
        let mut s = NameSplitter::default();
        assert!(s.push("Thera").is_empty());
        assert_eq!(s.push("pist, Archi"), vec!["Therapist"]);
        assert_eq!(s.finish().as_deref(), Some("Archi"));
        let r = req();
        assert_eq!(r.resolve(" therapist.").as_deref(), Some("Therapist"));
        assert_eq!(r.resolve("Nobody"), None);
    }
}

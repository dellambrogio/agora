//! Claude over the Messages API (raw HTTPS + SSE: there is no official Rust SDK).

use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use tokio::sync::mpsc;

use super::sse::{Assembler, SseParser, Step};
use super::{ChatRequest, Completion, LlmClient, LlmError, LlmEvent};
use crate::secrets::SecretStore;

pub const API_URL: &str = "https://api.anthropic.com/v1/messages";
pub const API_VERSION: &str = "2026-10-21";
/// Server-side refusal fallback (`fallbacks: "default"` in the body).
const BETA: &str = "server-side-fallback-2026-07-01";

pub struct ClaudeClient {
    http: reqwest::Client,
    secrets: Arc<dyn SecretStore>,
    url: String,
}

impl ClaudeClient {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_url(secrets, API_URL)
    }

    /// Same client against another endpoint (tests).
    pub fn with_url(secrets: Arc<dyn SecretStore>, url: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("HTTP client");
        Self { http, secrets, url: url.into() }
    }
}

impl LlmClient for ClaudeClient {
    fn stream(&self, request: ChatRequest) -> BoxStream<'static, Result<LlmEvent, LlmError>> {
        let (tx, rx) = mpsc::channel(64);
        let key = self.secrets.api_key();
        let call = self
            .http
            .post(&self.url)
            .header("anthropic-version", API_VERSION)
            .header("anthropic-beta", BETA)
            .json(&request.body());
        tokio::spawn(async move {
            let result = match key {
                Ok(Some(key)) => run(call.header("x-api-key", key), &tx).await,
                _ => Err(LlmError::NoKey),
            };
            if let Err(e) = result {
                let _ = tx.send(Err(e)).await;
            }
        });
        futures_util::stream::unfold(rx, |mut rx| async { rx.recv().await.map(|item| (item, rx)) }).boxed()
    }
}

type Tx = mpsc::Sender<Result<LlmEvent, LlmError>>;

/// Sends the request and forwards its events until the reply is complete or the receiver is dropped.
async fn run(call: reqwest::RequestBuilder, tx: &Tx) -> Result<(), LlmError> {
    let mut resp = call.send().await.map_err(|e| LlmError::Network(e.without_url().to_string()))?;
    let status = resp.status().as_u16();
    if status != 200 {
        let body = resp.text().await.unwrap_or_default();
        return Err(http_error(status, &body));
    }
    let (mut parser, mut asm) = (SseParser::default(), Assembler::default());
    let mut pending = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = tx.closed() => return Ok(()), // cancelled: dropping `resp` closes the connection
            c = resp.chunk() => c.map_err(|e| LlmError::Network(e.without_url().to_string()))?,
        };
        let Some(chunk) = chunk else {
            return Err(LlmError::Network("the connection closed before the reply finished".into()));
        };
        // UTF-8 can split across chunks: keep incomplete bytes for the next round.
        pending.extend_from_slice(&chunk);
        let valid = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(e) => e.valid_up_to(),
        };
        let text = String::from_utf8(pending.drain(..valid).collect()).expect("checked UTF-8");
        for ev in parser.push(&text) {
            match asm.apply(&ev) {
                Step::Text(t) => {
                    if tx.send(Ok(LlmEvent::TextDelta(t))).await.is_err() {
                        return Ok(());
                    }
                }
                Step::Finished => return finish(asm, tx).await,
                Step::Error { kind, message } => return Err(stream_error(&kind, message)),
                Step::Nothing => {}
            }
        }
    }
}

async fn finish(asm: Assembler, tx: &Tx) -> Result<(), LlmError> {
    let stop_reason = asm.stop_reason.clone().unwrap_or_default();
    if stop_reason == "refusal" {
        let category = asm.stop_details.as_ref().and_then(|d| d["category"].as_str()).map(String::from);
        return Err(LlmError::Refused { category });
    }
    let done = Completion {
        content: asm.content_for_history(),
        text: asm.text(),
        stop_reason,
        model: asm.model.clone().unwrap_or_default(),
        usage: asm.usage.clone(),
    };
    let _ = tx.send(Ok(LlmEvent::Done(done))).await;
    Ok(())
}

fn http_error(status: u16, body: &str) -> LlmError {
    let parsed: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let message = parsed["error"]["message"].as_str().unwrap_or("").to_string();
    match status {
        401 | 403 => LlmError::BadKey,
        429 => LlmError::RateLimited,
        529 => LlmError::Overloaded,
        _ => LlmError::Api { status, message },
    }
}

fn stream_error(kind: &str, message: String) -> LlmError {
    match kind {
        "overloaded_error" => LlmError::Overloaded,
        "rate_limit_error" => LlmError::RateLimited,
        "authentication_error" | "permission_error" => LlmError::BadKey,
        _ => LlmError::Api { status: 200, message: format!("{kind}: {message}") },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LlmModel;
    use crate::secrets::MemoryStore;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A one-shot local HTTP server that answers with `status` and `body`, and hands back the request it got.
    async fn serve_once(status: &'static str, body: String) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1/messages", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 8192];
            // Read until the whole JSON body has arrived (headers end with a blank line; body length from header).
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                req.extend_from_slice(&buf[..n]);
                let s = String::from_utf8_lossy(&req);
                if let Some(h) = s.find("\r\n\r\n") {
                    let len = s[..h]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if req.len() >= h + 4 + len {
                        break;
                    }
                }
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(reply.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&req).into_owned()
        });
        (url, handle)
    }

    fn request() -> ChatRequest {
        ChatRequest {
            model: LlmModel::Sonnet55,
            system: "sys".into(),
            messages: vec![serde_json::json!({ "role": "user", "content": [{ "type": "text", "text": "Hi" }] })],
        }
    }

    fn key() -> Arc<dyn SecretStore> {
        let s = MemoryStore::default();
        s.set_api_key("sk-ant-test-key").unwrap();
        Arc::new(s)
    }

    async fn collect(client: &ClaudeClient) -> Vec<Result<LlmEvent, LlmError>> {
        client.stream(request()).collect().await
    }

    #[tokio::test]
    async fn streams_text_then_done_with_right_headers() {
        let (url, server) = serve_once("200 OK", include_str!("../../tests/fixtures/thinking_text.sse").into()).await;
        let events = collect(&ClaudeClient::with_url(key(), &url)).await;
        let req = server.await.unwrap().to_ascii_lowercase();
        assert!(req.contains("x-api-key: sk-ant-test-key"));
        assert!(req.contains("anthropic-version: 2026-10-21"));
        assert!(req.contains("anthropic-beta: server-side-fallback-2026-07-01"));
        assert_eq!(events[0], Ok(LlmEvent::TextDelta("Hello! ".into())));
        let Some(Ok(LlmEvent::Done(done))) = events.last() else { panic!("{events:?}") };
        assert_eq!(done.text, "Hello! Rank 16 is a good start.");
        assert_eq!(done.stop_reason, "end_turn");
    }

    #[tokio::test]
    async fn maps_errors() {
        let (url, _s) = serve_once("401 Unauthorized", r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#.into()).await;
        assert_eq!(collect(&ClaudeClient::with_url(key(), &url)).await, vec![Err(LlmError::BadKey)]);

        let (url, _s) = serve_once("529 Overloaded", r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#.into()).await;
        assert_eq!(collect(&ClaudeClient::with_url(key(), &url)).await, vec![Err(LlmError::Overloaded)]);

        let (url, _s) = serve_once("200 OK", include_str!("../../tests/fixtures/refusal.sse").into()).await;
        assert_eq!(
            collect(&ClaudeClient::with_url(key(), &url)).await,
            vec![Err(LlmError::Refused { category: Some("cyber".into()) })]
        );

        let no_key: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
        assert_eq!(collect(&ClaudeClient::with_url(no_key, "http://127.0.0.1:9")).await, vec![Err(LlmError::NoKey)]);
    }
}

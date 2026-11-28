//! Server-Sent Events parsing and reassembly of a streamed Messages API response.

use serde_json::{Value, json};

/// Splits a byte stream into SSE events (`event:` / `data:` lines ended by a blank line).
#[derive(Default)]
pub struct SseParser {
    buf: String,
}

#[derive(Debug, PartialEq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

impl SseParser {
    pub fn push(&mut self, chunk: &str) -> Vec<SseEvent> {
        self.buf.push_str(&chunk.replace("\r\n", "\n"));
        let mut out = Vec::new();
        while let Some(end) = self.buf.find("\n\n") {
            let raw: String = self.buf.drain(..end + 2).collect();
            let (mut event, mut data) = (String::new(), Vec::new());
            for line in raw.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    event = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("data:") {
                    data.push(v.strip_prefix(' ').unwrap_or(v).to_string());
                }
            }
            if !event.is_empty() || !data.is_empty() {
                out.push(SseEvent { event, data: data.join("\n") });
            }
        }
        out
    }
}

/// What one SSE event means for the caller.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Visible answer text to show and speak.
    Text(String),
    /// The stream finished; reassembled message is ready.
    Finished,
    /// An `error` event from the API.
    Error { kind: String, message: String },
    Nothing,
}

/// Rebuilds the full message (all content blocks, thinking included) from stream events.
#[derive(Debug, Default)]
pub struct Assembler {
    pub blocks: Vec<Value>,
    pub stop_reason: Option<String>,
    pub stop_details: Option<Value>,
    pub model: Option<String>,
    pub usage: Value,
}

impl Assembler {
    pub fn apply(&mut self, ev: &SseEvent) -> Step {
        let Ok(data) = serde_json::from_str::<Value>(&ev.data) else { return Step::Nothing };
        match data["type"].as_str().unwrap_or(&ev.event) {
            "message_start" => {
                self.model = data["message"]["model"].as_str().map(String::from);
                self.usage = data["message"]["usage"].clone();
                Step::Nothing
            }
            "content_block_start" => {
                let i = data["index"].as_u64().unwrap_or(0) as usize;
                if self.blocks.len() <= i {
                    self.blocks.resize(i + 1, Value::Null);
                }
                let block = data["content_block"].clone();
                let text = (block["type"] == "text").then(|| block["text"].as_str().unwrap_or("").to_string());
                self.blocks[i] = block;
                match text {
                    Some(t) if !t.is_empty() => Step::Text(t),
                    _ => Step::Nothing,
                }
            }
            "content_block_delta" => {
                let i = data["index"].as_u64().unwrap_or(0) as usize;
                let Some(block) = self.blocks.get_mut(i) else { return Step::Nothing };
                let d = &data["delta"];
                let append = |block: &mut Value, field: &str, add: &str| {
                    let cur = block[field].as_str().unwrap_or("").to_string();
                    block[field] = json!(cur + add);
                };
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let t = d["text"].as_str().unwrap_or("");
                        append(block, "text", t);
                        Step::Text(t.to_string())
                    }
                    "thinking_delta" => {
                        append(block, "thinking", d["thinking"].as_str().unwrap_or(""));
                        Step::Nothing
                    }
                    "signature_delta" => {
                        block["signature"] = d["signature"].clone();
                        Step::Nothing
                    }
                    "citations_delta" => {
                        let mut cites = block["citations"].as_array().cloned().unwrap_or_default();
                        cites.push(d["citation"].clone());
                        block["citations"] = json!(cites);
                        Step::Nothing
                    }
                    "input_json_delta" => {
                        append(block, "partial_json", d["partial_json"].as_str().unwrap_or(""));
                        Step::Nothing
                    }
                    _ => Step::Nothing,
                }
            }
            "message_delta" => {
                if let Some(r) = data["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(r.into());
                }
                if !data["delta"]["stop_details"].is_null() {
                    self.stop_details = Some(data["delta"]["stop_details"].clone());
                }
                if let Some(u) = data["usage"].as_object() {
                    for (k, v) in u {
                        self.usage[k] = v.clone();
                    }
                }
                Step::Nothing
            }
            "message_stop" => Step::Finished,
            "error" => Step::Error {
                kind: data["error"]["type"].as_str().unwrap_or("error").into(),
                message: data["error"]["message"].as_str().unwrap_or("").into(),
            },
            _ => Step::Nothing,
        }
    }

    /// The answer's visible text: text blocks joined.
    pub fn text(&self) -> String {
        self.blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect()
    }

    /// Content blocks as they must be sent back on the next request. After a mid-answer fallback, blocks other than
    /// text before the last `fallback` block are dropped (the fallback block itself stays where it is), as the API
    /// requires.
    pub fn content_for_history(&self) -> Value {
        let blocks: Vec<&Value> = self.blocks.iter().filter(|b| !b.is_null()).collect();
        let boundary = blocks.iter().rposition(|b| b["type"] == "fallback");
        let kept: Vec<Value> = blocks
            .iter()
            .enumerate()
            .filter(|(i, b)| match boundary {
                Some(f) if *i < f => b["type"] == "text",
                _ => true,
            })
            .map(|(_, b)| (*b).clone())
            .collect();
        Value::Array(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(fixture: &str) -> (Assembler, String) {
        let mut p = SseParser::default();
        let mut a = Assembler::default();
        let mut text = String::new();
        // Feed in small pieces to exercise events split across chunks.
        for chunk in fixture.as_bytes().chunks(7) {
            for ev in p.push(std::str::from_utf8(chunk).unwrap()) {
                if let Step::Text(t) = a.apply(&ev) {
                    text.push_str(&t);
                }
            }
        }
        (a, text)
    }

    #[test]
    fn reassembles_thinking_and_text() {
        let (a, streamed) = run(include_str!("../../tests/fixtures/thinking_text.sse"));
        assert_eq!(streamed, "Hello! Rank 16 is a good start.");
        assert_eq!(a.text(), streamed);
        assert_eq!(a.stop_reason.as_deref(), Some("end_turn"));
        assert_eq!(a.model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(a.usage["output_tokens"], 42);
        assert_eq!(
            a.content_for_history(),
            json!([
                { "type": "thinking", "thinking": "", "signature": "EqQBCkgIARABGAIi" },
                { "type": "text", "text": "Hello! Rank 16 is a good start." }
            ])
        );
    }

    #[test]
    fn mid_answer_fallback_drops_thinking_before_boundary() {
        let (a, streamed) = run(include_str!("../../tests/fixtures/fallback.sse"));
        assert_eq!(streamed, "Sure. Here is the rest.");
        let types: Vec<_> = a.content_for_history().as_array().unwrap().iter().map(|b| b["type"].clone()).collect();
        assert_eq!(types, vec![json!("text"), json!("fallback"), json!("thinking"), json!("text")]);
    }

    #[test]
    fn refusal_and_error_events() {
        let (a, _) = run(include_str!("../../tests/fixtures/refusal.sse"));
        assert_eq!(a.stop_reason.as_deref(), Some("refusal"));
        assert_eq!(a.stop_details.as_ref().unwrap()["category"], "cyber");

        let mut p = SseParser::default();
        let evs = p.push("event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n");
        let step = Assembler::default().apply(&evs[0]);
        assert_eq!(step, Step::Error { kind: "overloaded_error".into(), message: "Overloaded".into() });
    }

    #[test]
    fn ignores_unknown_events() {
        let mut p = SseParser::default();
        let evs = p.push("event: ping\ndata: {\"type\": \"ping\"}\n\nevent: something_new\ndata: {\"type\":\"something_new\"}\n\n");
        let mut a = Assembler::default();
        assert!(evs.iter().all(|e| a.apply(e) == Step::Nothing));
    }
}

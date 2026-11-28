//! One real Claude call, streamed: cargo run -p agora-core --example chat -- "your question"
//! Uses the key saved by tools/set-key.sh. Prints time to first text and token usage.
use std::sync::Arc;
use std::time::Instant;

use agora_core::llm::{ChatRequest, ClaudeClient, LlmClient, LlmEvent};
use agora_core::model::{LlmModel, Persona, VoiceRef};
use agora_core::secrets::KeyringStore;
use futures_util::StreamExt;
use std::io::Write;

#[tokio::main]
async fn main() {
    let question = std::env::args().nth(1).unwrap_or_else(|| "In two sentences: what is LoRA?".into());
    let persona = Persona {
        id: 1,
        name: "ML expert".into(),
        system_prompt: "You are a friendly machine learning expert.".into(),
        voice: VoiceRef::default(),
        model: LlmModel::Sonnet55,
        topic_words: String::new(),
        created_at: 0,
        updated_at: 0,
    };
    let mut req = ChatRequest::new(&persona, &[]);
    req.messages.push(serde_json::json!({ "role": "user", "content": [{ "type": "text", "text": question }] }));
    let client = ClaudeClient::new(Arc::new(KeyringStore::new().expect("keyring")));
    let t = Instant::now();
    let mut first = None;
    let mut stream = client.stream(req);
    while let Some(ev) = stream.next().await {
        match ev {
            Ok(LlmEvent::TextDelta(t2)) => {
                first.get_or_insert(t.elapsed());
                print!("{t2}");
                std::io::stdout().flush().ok();
            }
            Ok(LlmEvent::Done(done)) => {
                println!("\n\nfirst text after {:?}, total {:?}", first.unwrap_or_default(), t.elapsed());
                println!("model {}, stop {}, usage {}", done.model, done.stop_reason, done.usage);
            }
            Err(e) => println!("\nerror: {e}"),
        }
    }
}

//! One real moderator call: cargo run -p agora-core --example moderate -- "your message"
use std::sync::Arc;
use std::time::Instant;

use agora_core::llm::{ClaudeModerator, Moderator, ModeratorRequest};
use agora_core::secrets::KeyringStore;

#[tokio::main]
async fn main() {
    let msg = std::env::args().nth(1).unwrap_or_else(|| "I'm stressed about rewriting the backend.".into());
    let m = ClaudeModerator::new(Arc::new(KeyringStore::new().expect("keyring")));
    let req = ModeratorRequest {
        personas: vec![
            ("Software architect".into(), "You are a senior software architect.".into()),
            ("Therapist".into(), "You are a warm, calm conversation partner trained in CBT.".into()),
            ("ML expert".into(), "You are an experienced machine learning engineer.".into()),
        ],
        recent: vec![("User".into(), msg)],
    };
    use futures_util::StreamExt;
    for _ in 0..4 {
        let t = Instant::now();
        let mut names = m.choose(req.clone());
        let mut line = String::new();
        while let Some(n) = names.next().await {
            line.push_str(&format!("{n:?} at {:?}  ", t.elapsed()));
        }
        println!("{line}");
    }
}

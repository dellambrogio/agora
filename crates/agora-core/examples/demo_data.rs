//! Writes a database of made-up demo data (gallery personas, a few chats dated July 1969) for the screenshots in the
//! README: `cargo run -p agora-core --example demo_data -- <out/agora.db>`. Nobody's real conversations.
use std::sync::atomic::{AtomicI64, Ordering};

use agora_core::gallery::gallery;
use agora_core::model::NewMessage;
use agora_core::settings::Settings;
use agora_core::store::Store;
use serde_json::json;

/// 20 July 1969, 20:17 UTC; every stored row is a minute later than the one before.
static NOW: AtomicI64 = AtomicI64::new(-14_182_940_000);

fn main() {
    let path = std::env::args().nth(1).expect("usage: demo_data <out/agora.db>");
    let _ = std::fs::remove_file(&path);
    let store = Store::open_with_clock(path.as_ref(), || NOW.fetch_add(60_000, Ordering::SeqCst)).expect("database");
    let add = |name: &str| {
        let g = gallery().iter().find(|g| g.name == name).expect("gallery persona");
        g.add_to(&store).expect("persona").id
    };
    let (ml, mobile, architect, pm) = (add("ML expert"), add("Mobile developer"), add("Software architect"), add("Product manager"));
    let (progressive, conservative) = (add("Progressive"), add("Conservative"));
    let _ = (add("Therapist"), add("Language tutor"));

    let chat = |personas: &[i64], turns: &[(Option<i64>, &str)]| {
        let c = store.create_conversation(personas).expect("chat");
        for (who, text) in turns {
            let m = match who {
                None => NewMessage::user(text),
                Some(p) => NewMessage::assistant(*p, json!([{ "type": "text", "text": text }]), text),
            };
            store.append_message(c.id, &m).expect("message");
        }
    };
    chat(
        &[pm],
        &[
            (None, "How should we price the beta?"),
            (Some(pm), "Free for the beta, but ask every user what they would pay. Ten real answers beat any spreadsheet."),
        ],
    );
    chat(
        &[progressive, conservative],
        &[
            (None, "Should cities ban cars from the centre?"),
            (Some(progressive), "Mostly yes: cleaner air, safer streets, and buses that actually run on time. Shops worry, but foot traffic usually rises."),
            (Some(conservative), "I'd let each city decide and start small. A ban hits delivery drivers and older people hardest, so try car-free days first."),
        ],
    );
    chat(
        &[architect, ml, mobile],
        &[
            (None, "We want to rewrite our backend in Rust. Good idea?"),
            (Some(architect), "Maybe, but not all at once. Find the one service where speed or memory really hurts, rewrite that, and measure."),
            (Some(ml), "Agreed. And keep the model serving in Python behind an API: that's where the tooling is."),
            (Some(mobile), "From the app side, nothing changes as long as the API stays the same. Keep the contract and version it."),
            (None, "Architect, which service first?"),
            (Some(architect), "The image resizer. It's small, it's slow today, and you can run both versions side by side to compare."),
        ],
    );
    let settings = Settings { hands_free: false, muted: true, ..Settings::load(&store).unwrap() };
    settings.save(&store).expect("settings");
    println!("demo data written to {path}");
}

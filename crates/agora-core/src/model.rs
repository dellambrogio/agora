//! Data the app stores: personas, conversations and their messages.

use serde::{Deserialize, Serialize};

pub type PersonaId = i64;
pub type ConversationId = i64;
pub type MessageId = i64;

/// Milliseconds since the Unix epoch.
pub type Millis = i64;

/// Which Claude model a persona talks with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LlmModel {
    #[default]
    Sonnet55,
    Opus55,
}

impl LlmModel {
    pub const ALL: [LlmModel; 2] = [LlmModel::Sonnet55, LlmModel::Opus55];

    /// The model ID sent to the Claude API.
    pub fn api_id(self) -> &'static str {
        match self {
            LlmModel::Sonnet55 => "claude-sonnet-5-5",
            LlmModel::Opus55 => "claude-opus-5-5",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LlmModel::Sonnet55 => "Claude Sonnet 5.5",
            LlmModel::Opus55 => "Claude Opus 5.5",
        }
    }

    pub fn from_api_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.api_id() == id)
    }
}

/// A persona's voice: engine ("kokoro", "piper", "espeak"), model within the engine, and speaker within the model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRef {
    pub engine: String,
    pub model: String,
    pub speaker: i32,
}

impl Default for VoiceRef {
    fn default() -> Self {
        Self { engine: "kokoro".into(), model: "kokoro-multi-lang-v1_0".into(), speaker: 3 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Persona {
    pub id: PersonaId,
    pub name: String,
    pub system_prompt: String,
    pub voice: VoiceRef,
    pub model: LlmModel,
    /// Comma-separated words that help speech recognition (e.g. "LoRA, PyTorch").
    pub topic_words: String,
    pub created_at: Millis,
    pub updated_at: Millis,
}

/// What the caller fills in to create or update a persona.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PersonaDraft {
    pub name: String,
    pub system_prompt: String,
    pub voice: VoiceRef,
    pub model: LlmModel,
    pub topic_words: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub id: ConversationId,
    pub title: String,
    /// Personas taking part, in order. v1 always has exactly one.
    pub participants: Vec<PersonaId>,
    pub created_at: Millis,
    pub updated_at: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

/// One stored turn. Messages are never edited once stored (the Claude API requires the history to be append-only
/// when it carries thinking blocks).
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: MessageId,
    pub conversation_id: ConversationId,
    pub role: Role,
    /// The persona that spoke (assistant turns), or None for me.
    pub speaker: Option<PersonaId>,
    /// The content blocks exactly as sent to / received from the API (JSON array).
    pub content: serde_json::Value,
    /// Plain text shown in the transcript.
    pub text: String,
    pub interrupted: bool,
    pub created_at: Millis,
}

/// What the caller fills in to append a message.
#[derive(Clone, Debug, PartialEq)]
pub struct NewMessage {
    pub role: Role,
    pub speaker: Option<PersonaId>,
    pub content: serde_json::Value,
    pub text: String,
    pub interrupted: bool,
}

/// Marker appended to an answer I cut off, so Claude knows I didn't hear the rest.
pub const INTERRUPTED_MARKER: &str = "[interrupted by user]";

impl NewMessage {
    /// A message I typed or said.
    pub fn user(text: &str) -> Self {
        Self {
            role: Role::User,
            speaker: None,
            content: serde_json::json!([{ "type": "text", "text": text }]),
            text: text.into(),
            interrupted: false,
        }
    }

    /// A completed answer, with the API's content blocks kept unchanged (thinking blocks included).
    pub fn assistant(speaker: PersonaId, content: serde_json::Value, text: &str) -> Self {
        Self { role: Role::Assistant, speaker: Some(speaker), content, text: text.into(), interrupted: false }
    }

    /// An answer I interrupted: only what was spoken, plain text, no thinking blocks.
    pub fn interrupted(speaker: PersonaId, spoken: &str) -> Self {
        let text = if spoken.trim().is_empty() {
            INTERRUPTED_MARKER.to_string()
        } else {
            format!("{} {INTERRUPTED_MARKER}", spoken.trim_end())
        };
        Self {
            role: Role::Assistant,
            speaker: Some(speaker),
            content: serde_json::json!([{ "type": "text", "text": text }]),
            text,
            interrupted: true,
        }
    }
}

/// A conversation title from my first message: its first six words.
pub fn title_from(text: &str) -> String {
    const WORDS: usize = 6;
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut title = words.iter().take(WORDS).copied().collect::<Vec<_>>().join(" ");
    title = title.trim_end_matches(|c: char| c.is_ascii_punctuation()).to_string();
    if words.len() > WORDS {
        title.push('…');
    }
    if title.is_empty() { "New conversation".into() } else { title }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_is_first_six_words() {
        assert_eq!(title_from("How should I fine tune a small transformer model?"), "How should I fine tune a…");
        assert_eq!(title_from("  Hello there!  "), "Hello there");
        assert_eq!(title_from(""), "New conversation");
    }

    #[test]
    fn interrupted_keeps_spoken_text_and_marker() {
        let m = NewMessage::interrupted(1, "First sentence. ");
        assert_eq!(m.text, "First sentence. [interrupted by user]");
        assert_eq!(m.content, serde_json::json!([{ "type": "text", "text": m.text }]));
        assert_eq!(NewMessage::interrupted(1, "").text, INTERRUPTED_MARKER);
    }

    #[test]
    fn model_ids_round_trip() {
        for m in LlmModel::ALL {
            assert_eq!(LlmModel::from_api_id(m.api_id()), Some(m));
        }
    }
}

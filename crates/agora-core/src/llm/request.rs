//! Builds the Messages API request body from a persona and the stored history.

use serde_json::{Value, json};

use crate::model::{LlmModel, Message, Persona, PersonaId, Role};

/// Added after every persona's own prompt: how to talk when the reply is read aloud.
pub const SPEAKING_BLOCK: &str = "\
You are in a spoken conversation. Your replies are read aloud by a text-to-speech voice, and the user talks to you \
through speech recognition, so their words may contain recognition mistakes: read them charitably, and ask if \
something is unclear.

Talk the way you would out loud: plain sentences, no markdown, headings, tables, bullet lists or emoji. Keep answers \
short, a few sentences, unless the user asks you to go deeper. Don't read code out; describe what it does in words, \
and offer to write it out if that would help.

If one of your earlier replies ends with \"[interrupted by user]\", the user stopped you there and did not hear the \
rest of it.";

/// Upper bound on one reply. Replies are short by instruction; this only prevents runaway output.
pub const MAX_TOKENS: u32 = 16_000;

/// The system prompt for a persona: its own prompt, then the speaking block.
pub fn system_prompt(persona: &Persona) -> String {
    let own = persona.system_prompt.trim();
    if own.is_empty() { SPEAKING_BLOCK.to_string() } else { format!("{own}\n\n{SPEAKING_BLOCK}") }
}

/// A persona's role in a few words: the first sentence of its prompt.
pub fn role_summary(p: &Persona) -> String {
    let first = p.system_prompt.split_inclusive(['.', '\n']).next().unwrap_or("").trim();
    let short: String = first.chars().take(160).collect();
    if short.is_empty() { "no description".into() } else { short }
}

/// What a persona is told about a group call: who else is in it and how to take part.
pub fn group_block(persona: &Persona, call: &[Persona]) -> String {
    let others: Vec<String> =
        call.iter().filter(|p| p.id != persona.id).map(|p| format!("- {}: {}", p.name, role_summary(p))).collect();
    format!(
        "You are {name}, in a group voice call with the user and:\n{others}\n\n\
         Messages from the others reach you as \"[Name]: ...\" and the user's as \"[User]: ...\". Speak only as \
         yourself: never write lines for the others, and don't start your reply with your name or a label in brackets. \
         Keep it brief. If someone already made a point, don't repeat it: agree, disagree or build on it, and say who \
         you are answering when it helps.",
        name = persona.name,
        others = others.join("\n"),
    )
}

/// Answers of earlier speakers in the current turn, not stored yet: (who, text).
pub type Pending<'a> = &'a [(PersonaId, String)];

/// Everything needed for one request.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatRequest {
    pub model: LlmModel,
    pub system: String,
    /// `{"role", "content"}` objects, oldest first, starting with a user turn.
    pub messages: Vec<Value>,
}

impl ChatRequest {
    /// Builds the request for `persona` from the stored history (which must end with my message).
    ///
    /// Stored content goes out unchanged, so earlier turns are byte-identical from request to request (prompt caching
    /// and the API's check on replayed thinking both depend on that). Consecutive turns of the same role (e.g. two of
    /// my messages after a failed reply) are merged into one turn.
    pub fn new(persona: &Persona, history: &[Message]) -> Self {
        Self::for_call(persona, std::slice::from_ref(persona), history, &[])
    }

    /// The request for `persona` in a call with `call` (all personas in it, `persona` included).
    ///
    /// With one persona this is the plain conversation. In a group call, the persona's own answers are its turns
    /// (text only: thinking blocks are left out, as the roster in the system prompt can change when someone joins),
    /// and everyone else's messages, plus `pending` answers given earlier in this turn, reach it as "[Name]: text".
    pub fn for_call(persona: &Persona, call: &[Persona], history: &[Message], pending: Pending) -> Self {
        let group = call.len() > 1;
        let name_of = |id: Option<PersonaId>| match id {
            None => "User".to_string(),
            Some(id) => call.iter().find(|p| p.id == id).map_or_else(|| "Someone".into(), |p| p.name.clone()),
        };
        let mut items: Vec<(&str, Vec<Value>)> = Vec::new();
        for m in history {
            let own = m.role == Role::Assistant && (!group || m.speaker == Some(persona.id));
            let (role, blocks) = if !group {
                (m.role.as_str(), m.content.as_array().cloned().unwrap_or_default())
            } else if own {
                let text: Vec<Value> =
                    m.content.as_array().into_iter().flatten().filter(|b| b["type"] == "text").cloned().collect();
                let text = if text.is_empty() { vec![json!({ "type": "text", "text": m.text })] } else { text };
                ("assistant", text)
            } else {
                let who = if m.role == Role::User { None } else { m.speaker };
                ("user", vec![json!({ "type": "text", "text": format!("[{}]: {}", name_of(who), m.text) })])
            };
            items.push((role, blocks));
        }
        for (who, text) in pending {
            items.push(("user", vec![json!({ "type": "text", "text": format!("[{}]: {text}", name_of(Some(*who))) })]));
        }
        let mut messages: Vec<Value> = Vec::new();
        for (role, blocks) in items {
            match messages.last_mut() {
                Some(last) if last["role"] == role => {
                    last["content"].as_array_mut().expect("content is an array").extend(blocks);
                }
                _ => messages.push(json!({ "role": role, "content": blocks })),
            }
        }
        // The API needs the first turn to be mine.
        while messages.first().is_some_and(|m| m["role"] != Role::User.as_str()) {
            messages.remove(0);
        }
        let system = if group { format!("{}\n\n{}", system_prompt(persona), group_block(persona, call)) } else { system_prompt(persona) };
        Self { model: persona.model, system, messages }
    }

    /// The JSON body: streaming, low effort (chat), caching, and server-side refusal fallback. Sonnet answers without
    /// thinking first (`between_tools`, Sonnet 5.5 only), which roughly halves the wait before the first word; Opus
    /// can't turn thinking off, so it thinks adaptively.
    pub fn body(&self) -> Value {
        let thinking = match self.model {
            LlmModel::Sonnet55 => json!({ "type": "between_tools" }),
            LlmModel::Opus55 => json!({ "type": "adaptive" }),
        };
        json!({
            "model": self.model.api_id(),
            "max_tokens": MAX_TOKENS,
            "stream": true,
            "system": self.system,
            "messages": self.messages,
            "thinking": thinking,
            "output_config": { "effort": "low" },
            "cache_control": { "type": "ephemeral" },
            "fallbacks": "default",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{NewMessage, PersonaDraft, VoiceRef};

    fn persona() -> Persona {
        let d = PersonaDraft { name: "ML expert".into(), system_prompt: "You are an ML expert.".into(), ..Default::default() };
        Persona {
            id: 1,
            name: d.name,
            system_prompt: d.system_prompt,
            voice: VoiceRef::default(),
            model: d.model,
            topic_words: String::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn msg(id: i64, m: NewMessage) -> Message {
        Message {
            id,
            conversation_id: 1,
            role: m.role,
            speaker: m.speaker,
            content: m.content,
            text: m.text,
            interrupted: m.interrupted,
            created_at: 0,
        }
    }

    #[test]
    fn body_has_the_agreed_settings() {
        let history = [msg(1, NewMessage::user("Hi"))];
        let body = ChatRequest::new(&persona(), &history).body();
        assert_eq!(body["model"], "claude-sonnet-5-5");
        assert_eq!(body["stream"], true);
        assert_eq!(body["thinking"], json!({ "type": "between_tools" }));
        assert_eq!(body["output_config"], json!({ "effort": "low" }));
        assert_eq!(body["cache_control"], json!({ "type": "ephemeral" }));
        assert_eq!(body["fallbacks"], "default");
        assert!(body.get("temperature").is_none());
        let system = body["system"].as_str().unwrap();
        assert!(system.starts_with("You are an ML expert.\n\n"));
        assert!(system.ends_with("did not hear the rest of it."));
        assert_eq!(body["messages"], json!([{ "role": "user", "content": [{ "type": "text", "text": "Hi" }] }]));
    }

    #[test]
    fn history_goes_out_unchanged_and_interrupted_turns_are_plain_text() {
        let answer = json!([{ "type": "thinking", "thinking": "", "signature": "s" }, { "type": "text", "text": "A." }]);
        let history = [
            msg(1, NewMessage::user("Q1")),
            msg(2, NewMessage::assistant(1, answer.clone(), "A.")),
            msg(3, NewMessage::user("Q2")),
            msg(4, NewMessage::interrupted(1, "First part.")),
            msg(5, NewMessage::user("Q3")),
        ];
        let r = ChatRequest::new(&persona(), &history);
        assert_eq!(r.messages[1]["content"], answer);
        assert_eq!(r.messages[3]["content"], json!([{ "type": "text", "text": "First part. [interrupted by user]" }]));
        assert_eq!(r.messages.len(), 5);

        // The next request starts with exactly the same turns (append-only, cache-friendly).
        let mut longer = history.to_vec();
        longer.push(msg(6, NewMessage::assistant(1, json!([{ "type": "text", "text": "B." }]), "B.")));
        longer.push(msg(7, NewMessage::user("Q4")));
        assert_eq!(ChatRequest::new(&persona(), &longer).messages[..5], r.messages[..]);
    }

    fn named(id: i64, name: &str, prompt: &str) -> Persona {
        Persona { id, name: name.into(), system_prompt: prompt.into(), ..persona() }
    }

    #[test]
    fn group_call_labels_others_and_keeps_own_turns() {
        let arch = named(1, "Architect", "You are a software architect. You like simple designs.");
        let ther = named(2, "Therapist", "You are a calm listener.");
        let call = [arch.clone(), ther.clone()];
        let thinking = json!([{ "type": "thinking", "thinking": "", "signature": "s" }, { "type": "text", "text": "Keep it simple." }]);
        let history = [
            msg(1, NewMessage::user("Should I rewrite it?")),
            msg(2, NewMessage::assistant(1, thinking, "Keep it simple.")),
            msg(3, NewMessage::assistant(2, json!([{ "type": "text", "text": "How do you feel about it?" }]), "How do you feel about it?")),
            msg(4, NewMessage::user("Tired.")),
        ];
        let r = ChatRequest::for_call(&ther, &call, &history, &[(1, "Take a break first.".into())]);
        assert_eq!(
            r.messages,
            vec![
                json!({ "role": "user", "content": [
                    { "type": "text", "text": "[User]: Should I rewrite it?" },
                    { "type": "text", "text": "[Architect]: Keep it simple." }] }),
                json!({ "role": "assistant", "content": [{ "type": "text", "text": "How do you feel about it?" }] }),
                json!({ "role": "user", "content": [
                    { "type": "text", "text": "[User]: Tired." },
                    { "type": "text", "text": "[Architect]: Take a break first." }] }),
            ]
        );
        assert!(r.system.starts_with("You are a calm listener."));
        assert!(r.system.contains("You are Therapist, in a group voice call with the user and:\n- Architect: You are a software architect."));

        // The architect's own turn goes back as text only (no thinking blocks in group calls).
        let a = ChatRequest::for_call(&arch, &call, &history, &[]);
        assert_eq!(a.messages[1], json!({ "role": "assistant", "content": [{ "type": "text", "text": "Keep it simple." }] }));
    }

    #[test]
    fn group_history_is_append_only() {
        let (arch, ther) = (named(1, "Architect", "A."), named(2, "Therapist", "T."));
        let call = [arch, ther.clone()];
        let mut history = vec![msg(1, NewMessage::user("Q1"))];
        let first = ChatRequest::for_call(&ther, &call, &history, &[(1, "A1".into())]);
        // Later, the architect's answer is stored and the therapist answers: earlier content is unchanged.
        history.push(msg(2, NewMessage::assistant(1, json!([{ "type": "text", "text": "A1" }]), "A1")));
        history.push(msg(3, NewMessage::assistant(2, json!([{ "type": "text", "text": "T1" }]), "T1")));
        history.push(msg(4, NewMessage::user("Q2")));
        let later = ChatRequest::for_call(&ther, &call, &history, &[]);
        assert_eq!(later.messages[0], first.messages[0]);
        assert_eq!(later.system, first.system);
    }

    #[test]
    fn opus_thinks_adaptively() {
        let mut p = persona();
        p.model = LlmModel::Opus55;
        let body = ChatRequest::new(&p, &[msg(1, NewMessage::user("Hi"))]).body();
        assert_eq!(body["thinking"], json!({ "type": "adaptive" }));
    }

    #[test]
    fn consecutive_user_turns_are_merged() {
        let history = [msg(1, NewMessage::user("Q1")), msg(2, NewMessage::user("Q1 again"))];
        let r = ChatRequest::new(&persona(), &history);
        assert_eq!(
            r.messages,
            vec![json!({ "role": "user", "content": [{ "type": "text", "text": "Q1" }, { "type": "text", "text": "Q1 again" }] })]
        );
    }

    #[test]
    fn empty_persona_prompt_still_gets_speaking_block() {
        let mut p = persona();
        p.system_prompt = "  ".into();
        assert_eq!(system_prompt(&p), SPEAKING_BLOCK);
    }
}

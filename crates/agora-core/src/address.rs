//! Who my message speaks to in a group call, by name ("Architect, what do you think?") or as a group ("both of you").

use regex::Regex;

use crate::model::{Persona, PersonaId};

/// Words too common to identify a persona on their own.
const COMMON: &[&str] = &["expert", "the", "and", "senior", "my", "your", "agent", "assistant"];

/// Personas my text addresses, in the order they are first mentioned. Empty if none is named.
pub fn addressed(text: &str, personas: &[Persona]) -> Vec<PersonaId> {
    let lower = text.to_lowercase();
    let everyone = Regex::new(r"\b(everyone|everybody|all of you|both of you|you all|you both|you two|guys)\b").unwrap();
    if everyone.is_match(&lower) {
        return personas.iter().map(|p| p.id).collect();
    }
    let mut found: Vec<(usize, PersonaId)> = Vec::new();
    for p in personas {
        let mut keys = vec![p.name.to_lowercase()];
        keys.extend(
            p.name
                .split(|c: char| !c.is_alphanumeric())
                .map(str::to_lowercase)
                .filter(|w| w.len() >= 4 && !COMMON.contains(&w.as_str())),
        );
        // ML-style short names count only as a whole name ("ML expert"), not as a word.
        let first = keys
            .iter()
            .filter_map(|k| Regex::new(&format!(r"\b{}\b", regex::escape(k))).ok()?.find(&lower).map(|m| m.start()))
            .min();
        if let Some(pos) = first {
            found.push((pos, p.id));
        }
    }
    found.sort();
    found.into_iter().map(|(_, id)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LlmModel, VoiceRef};

    fn p(id: i64, name: &str) -> Persona {
        Persona {
            id,
            name: name.into(),
            system_prompt: String::new(),
            voice: VoiceRef::default(),
            model: LlmModel::default(),
            topic_words: String::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn call() -> Vec<Persona> {
        vec![p(1, "Software architect"), p(2, "Therapist"), p(3, "ML expert")]
    }

    #[test]
    fn by_name_in_order_of_mention() {
        assert_eq!(addressed("Architect, what do you think?", &call()), vec![1]);
        assert_eq!(addressed("What would the therapist and the architect say?", &call()), vec![2, 1]);
        assert_eq!(addressed("ML expert: is LoRA enough?", &call()), vec![3]);
        assert_eq!(addressed("software architect please", &call()), vec![1]);
    }

    #[test]
    fn group_words_address_everyone() {
        assert_eq!(addressed("What do you both of you think?", &call()), vec![1, 2, 3]);
        assert_eq!(addressed("Everyone: one sentence each.", &call()), vec![1, 2, 3]);
    }

    #[test]
    fn no_name_no_one() {
        assert!(addressed("How should I store the audio?", &call()).is_empty());
        assert!(addressed("Is this an expert system?", &call()).is_empty(), "'expert' alone is too common");
        assert!(addressed("The architecture is fine", &call()).is_empty(), "whole words only");
    }
}

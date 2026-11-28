//! Prompt text kept in Markdown files in `personas/` at the repo root: `app.md`, added to every persona's prompt,
//! and the gallery's `<name>/persona.md` files. Lines are wrapped in the files for reading; the model gets one line
//! per paragraph.

use std::sync::OnceLock;

/// How every persona should behave in Agora (a spoken conversation): `personas/app.md`.
pub fn app() -> &'static str {
    static APP: OnceLock<String> = OnceLock::new();
    APP.get_or_init(|| unwrap_paragraphs(include_str!("../../../personas/app.md")))
}

/// Joins wrapped lines into one line per paragraph; paragraphs stay separated by a blank line.
pub fn unwrap_paragraphs(text: &str) -> String {
    text.split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_are_unwrapped() {
        assert_eq!(unwrap_paragraphs("One\ntwo.\n\n\nThree\n  four.\n"), "One two.\n\nThree four.");
    }

    #[test]
    fn app_prompt_is_loaded() {
        let app = app();
        assert!(app.starts_with("You are in a spoken conversation.") && app.contains("[interrupted by user]"));
        assert_eq!(app.matches("\n\n").count(), 3);
        assert!(app.contains("Be concise and quick."));
    }
}

//! Local storage in one SQLite file: personas, conversations, messages, settings.
//!
//! Messages can only be appended or deleted together with their conversation, never edited: the Claude API rejects a
//! history whose earlier turns (with thinking blocks) have changed.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::model::*;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("stored data is invalid: {0}")]
    Corrupt(String),
    #[error("not found")]
    NotFound,
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Schema versions, applied in order; the index + 1 is stored in `PRAGMA user_version`.
const MIGRATIONS: &[&str] = &[include_str!("store/001_init.sql"), include_str!("store/002_avatars.sql")];

pub struct Store {
    db: Connection,
    clock: Box<dyn Fn() -> Millis + Send>,
}

fn now_millis() -> Millis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as Millis)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?, Box::new(now_millis))
    }

    /// A database file with its own clock (demo data with made-up dates).
    pub fn open_with_clock(path: &Path, clock: impl Fn() -> Millis + Send + 'static) -> Result<Self> {
        Self::init(Connection::open(path)?, Box::new(clock))
    }

    /// An in-memory database with a fixed clock, for tests.
    pub fn in_memory(clock: impl Fn() -> Millis + Send + 'static) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, Box::new(clock))
    }

    fn init(db: Connection, clock: Box<dyn Fn() -> Millis + Send>) -> Result<Self> {
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        let version: usize = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            db.execute_batch(&format!("BEGIN; {sql}; PRAGMA user_version = {}; COMMIT;", i + 1))?;
        }
        Ok(Self { db, clock })
    }

    fn now(&self) -> Millis {
        (self.clock)()
    }

    // --- personas ---

    pub fn create_persona(&self, d: &PersonaDraft) -> Result<Persona> {
        let now = self.now();
        self.db.execute(
            "INSERT INTO personas (name, system_prompt, voice_engine, voice_model, voice_speaker, llm_model,
                                   topic_words, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![d.name, d.system_prompt, d.voice.engine, d.voice.model, d.voice.speaker, d.model.api_id(),
                    d.topic_words, now],
        )?;
        self.persona(self.db.last_insert_rowid())
    }

    pub fn update_persona(&self, id: PersonaId, d: &PersonaDraft) -> Result<Persona> {
        let n = self.db.execute(
            "UPDATE personas SET name = ?2, system_prompt = ?3, voice_engine = ?4, voice_model = ?5,
                    voice_speaker = ?6, llm_model = ?7, topic_words = ?8, updated_at = ?9 WHERE id = ?1",
            params![id, d.name, d.system_prompt, d.voice.engine, d.voice.model, d.voice.speaker, d.model.api_id(),
                    d.topic_words, self.now()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound);
        }
        self.persona(id)
    }

    /// Deletes a persona and every conversation it takes part in.
    pub fn delete_persona(&self, id: PersonaId) -> Result<()> {
        self.db.execute(
            "DELETE FROM conversations WHERE id IN (SELECT conversation_id FROM participants WHERE persona_id = ?1)",
            [id],
        )?;
        self.db.execute("DELETE FROM personas WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn persona(&self, id: PersonaId) -> Result<Persona> {
        self.db
            .query_row(&format!("{PERSONA_SELECT} WHERE id = ?1"), [id], persona_row)
            .optional()?
            .ok_or(StoreError::NotFound)?
    }

    pub fn personas(&self) -> Result<Vec<Persona>> {
        let mut st = self.db.prepare(&format!("{PERSONA_SELECT} ORDER BY name COLLATE NOCASE"))?;
        let rows = st.query_map([], persona_row)?;
        rows.map(|r| r?).collect()
    }

    /// A persona's picture (PNG, see `avatar`), if it has one.
    pub fn avatar(&self, id: PersonaId) -> Result<Option<Vec<u8>>> {
        let found: Option<Option<Vec<u8>>> =
            self.db.query_row("SELECT avatar FROM personas WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        found.ok_or(StoreError::NotFound)
    }

    /// Every persona's picture, by persona.
    pub fn avatars(&self) -> Result<std::collections::HashMap<PersonaId, Vec<u8>>> {
        let mut st = self.db.prepare("SELECT id, avatar FROM personas WHERE avatar IS NOT NULL")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Sets (a PNG) or removes (`None`) a persona's picture.
    pub fn set_avatar(&self, id: PersonaId, png: Option<&[u8]>) -> Result<()> {
        let n = self.db.execute("UPDATE personas SET avatar = ?2 WHERE id = ?1", params![id, png])?;
        if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
    }

    // --- conversations ---

    pub fn create_conversation(&self, participants: &[PersonaId]) -> Result<Conversation> {
        let now = self.now();
        let tx = self.db.unchecked_transaction()?;
        tx.execute("INSERT INTO conversations (title, created_at, updated_at) VALUES ('', ?1, ?1)", [now])?;
        let id = tx.last_insert_rowid();
        for (pos, p) in participants.iter().enumerate() {
            tx.execute(
                "INSERT INTO participants (conversation_id, persona_id, position) VALUES (?1, ?2, ?3)",
                params![id, p, pos as i64],
            )?;
        }
        tx.commit()?;
        self.conversation(id)
    }

    pub fn conversation(&self, id: ConversationId) -> Result<Conversation> {
        let (title, created_at, updated_at) = self
            .db
            .query_row("SELECT title, created_at, updated_at FROM conversations WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?
            .ok_or(StoreError::NotFound)?;
        Ok(Conversation { id, title, participants: self.participants(id)?, created_at, updated_at })
    }

    /// All conversations, most recently active first.
    pub fn conversations(&self) -> Result<Vec<Conversation>> {
        let ids: Vec<ConversationId> = {
            let mut st = self.db.prepare("SELECT id FROM conversations ORDER BY updated_at DESC, id DESC")?;
            st.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
        };
        ids.into_iter().map(|id| self.conversation(id)).collect()
    }

    /// Adds a persona to a conversation, after the others. Adding one that is already in it does nothing.
    pub fn add_participant(&self, id: ConversationId, persona: PersonaId) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO participants (conversation_id, persona_id, position)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM participants WHERE conversation_id = ?1))",
            params![id, persona],
        )?;
        Ok(())
    }

    pub fn rename_conversation(&self, id: ConversationId, title: &str) -> Result<()> {
        self.db.execute("UPDATE conversations SET title = ?2 WHERE id = ?1", params![id, title.trim()])?;
        Ok(())
    }

    pub fn delete_conversation(&self, id: ConversationId) -> Result<()> {
        self.db.execute("DELETE FROM conversations WHERE id = ?1", [id])?;
        Ok(())
    }

    fn participants(&self, id: ConversationId) -> Result<Vec<PersonaId>> {
        let mut st =
            self.db.prepare("SELECT persona_id FROM participants WHERE conversation_id = ?1 ORDER BY position")?;
        Ok(st.query_map([id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
    }

    // --- messages ---

    /// Appends a message. My first message also gives an untitled conversation its title.
    pub fn append_message(&self, conversation: ConversationId, m: &NewMessage) -> Result<Message> {
        let now = self.now();
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO messages (conversation_id, role, speaker, content_json, text, interrupted, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![conversation, m.role.as_str(), m.speaker, m.content.to_string(), m.text, m.interrupted, now],
        )?;
        let id = tx.last_insert_rowid();
        if m.role == Role::User {
            tx.execute(
                "UPDATE conversations SET title = ?2 WHERE id = ?1 AND title = ''",
                params![conversation, title_from(&m.text)],
            )?;
        }
        tx.execute("UPDATE conversations SET updated_at = ?2 WHERE id = ?1", params![conversation, now])?;
        tx.commit()?;
        self.message(id)
    }

    pub fn messages(&self, conversation: ConversationId) -> Result<Vec<Message>> {
        let mut st = self.db.prepare(&format!("{MESSAGE_SELECT} WHERE conversation_id = ?1 ORDER BY id"))?;
        let rows = st.query_map([conversation], message_row)?;
        rows.map(|r| r?).collect()
    }

    fn message(&self, id: MessageId) -> Result<Message> {
        self.db.query_row(&format!("{MESSAGE_SELECT} WHERE id = ?1"), [id], message_row)?
    }

    // --- settings ---

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

const PERSONA_SELECT: &str = "SELECT id, name, system_prompt, voice_engine, voice_model, voice_speaker, llm_model,
                                     topic_words, created_at, updated_at FROM personas";

fn persona_row(r: &rusqlite::Row) -> rusqlite::Result<Result<Persona>> {
    let model: String = r.get(6)?;
    let Some(model) = LlmModel::from_api_id(&model) else {
        return Ok(Err(StoreError::Corrupt(format!("unknown model {model}"))));
    };
    Ok(Ok(Persona {
        id: r.get(0)?,
        name: r.get(1)?,
        system_prompt: r.get(2)?,
        voice: VoiceRef { engine: r.get(3)?, model: r.get(4)?, speaker: r.get(5)? },
        model,
        topic_words: r.get(7)?,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    }))
}

const MESSAGE_SELECT: &str =
    "SELECT id, conversation_id, role, speaker, content_json, text, interrupted, created_at FROM messages";

fn message_row(r: &rusqlite::Row) -> rusqlite::Result<Result<Message>> {
    let role = match r.get::<_, String>(2)?.as_str() {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        other => return Ok(Err(StoreError::Corrupt(format!("unknown role {other}")))),
    };
    let content: String = r.get(4)?;
    let content = match serde_json::from_str(&content) {
        Ok(c) => c,
        Err(e) => return Ok(Err(StoreError::Corrupt(format!("message content: {e}")))),
    };
    Ok(Ok(Message {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        role,
        speaker: r.get(3)?,
        content,
        text: r.get(5)?,
        interrupted: r.get(6)?,
        created_at: r.get(7)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 20 July 1969, 20:17 UTC, in milliseconds.
    const T: Millis = -14_182_940_000;

    fn store() -> Store {
        Store::in_memory(|| T).unwrap()
    }

    fn ml_expert() -> PersonaDraft {
        PersonaDraft {
            name: "ML expert".into(),
            system_prompt: "You are a machine learning expert.".into(),
            topic_words: "LoRA, PyTorch".into(),
            ..Default::default()
        }
    }

    #[test]
    fn persona_crud() {
        let s = store();
        let p = s.create_persona(&ml_expert()).unwrap();
        assert_eq!((p.name.as_str(), p.created_at, p.model), ("ML expert", T, LlmModel::Sonnet55));
        assert_eq!(p.voice, VoiceRef::default());

        let mut d = ml_expert();
        d.model = LlmModel::Opus55;
        d.voice.speaker = 11;
        let p2 = s.update_persona(p.id, &d).unwrap();
        assert_eq!((p2.model, p2.voice.speaker), (LlmModel::Opus55, 11));
        assert_eq!(s.personas().unwrap(), vec![p2]);

        s.delete_persona(p.id).unwrap();
        assert!(s.personas().unwrap().is_empty());
        assert!(matches!(s.update_persona(p.id, &d), Err(StoreError::NotFound)));
    }

    #[test]
    fn conversation_keeps_history_and_gets_title() {
        let s = store();
        let p = s.create_persona(&ml_expert()).unwrap();
        let c = s.create_conversation(&[p.id]).unwrap();
        assert_eq!((c.title.as_str(), c.participants.clone()), ("", vec![p.id]));

        let thinking = json!([{ "type": "thinking", "thinking": "", "signature": "sig" },
                              { "type": "text", "text": "Use a learning rate of 2e-4." }]);
        s.append_message(c.id, &NewMessage::user("What learning rate for LoRA fine tuning?")).unwrap();
        s.append_message(c.id, &NewMessage::assistant(p.id, thinking.clone(), "Use a learning rate of 2e-4."))
            .unwrap();
        s.append_message(c.id, &NewMessage::user("And the rank?")).unwrap();

        let c = s.conversation(c.id).unwrap();
        assert_eq!(c.title, "What learning rate for LoRA fine…");
        let ms = s.messages(c.id).unwrap();
        assert_eq!(ms.len(), 3);
        assert_eq!(ms[1].content, thinking, "content blocks come back byte-identical");
        assert_eq!((ms[1].role, ms[1].speaker), (Role::Assistant, Some(p.id)));
    }

    #[test]
    fn data_survives_reopening_the_file() {
        let dir = std::env::temp_dir().join(format!("agora-store-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agora.db");
        let c = {
            let s = Store::open(&path).unwrap();
            let p = s.create_persona(&ml_expert()).unwrap();
            let c = s.create_conversation(&[p.id]).unwrap();
            s.append_message(c.id, &NewMessage::user("Hello")).unwrap();
            s.set_setting("stt_model", "small.en").unwrap();
            c.id
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(s.messages(c).unwrap()[0].text, "Hello");
        assert_eq!(s.setting("stt_model").unwrap().as_deref(), Some("small.en"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rename_delete_and_order() {
        let s = store();
        let p = s.create_persona(&ml_expert()).unwrap();
        let a = s.create_conversation(&[p.id]).unwrap();
        let b = s.create_conversation(&[p.id]).unwrap();
        s.rename_conversation(a.id, " Rank choice ").unwrap();
        assert_eq!(s.conversation(a.id).unwrap().title, "Rank choice");
        assert_eq!(s.conversations().unwrap().iter().map(|c| c.id).collect::<Vec<_>>(), vec![b.id, a.id]);
        s.delete_conversation(a.id).unwrap();
        assert_eq!(s.conversations().unwrap().len(), 1);
        s.delete_persona(p.id).unwrap();
        assert!(s.conversations().unwrap().is_empty(), "deleting a persona deletes its conversations");
    }

    #[test]
    fn two_personas_in_one_conversation() {
        let s = store();
        let ml = s.create_persona(&ml_expert()).unwrap();
        let arch = s.create_persona(&PersonaDraft { name: "Architect".into(), ..ml_expert() }).unwrap();
        let c = s.create_conversation(&[ml.id, arch.id]).unwrap();
        s.append_message(c.id, &NewMessage::user("Thoughts?")).unwrap();
        s.append_message(c.id, &NewMessage::assistant(ml.id, json!([]), "a")).unwrap();
        s.append_message(c.id, &NewMessage::assistant(arch.id, json!([]), "b")).unwrap();
        assert_eq!(s.conversation(c.id).unwrap().participants, vec![ml.id, arch.id]);
        let third = s.create_persona(&PersonaDraft { name: "Therapist".into(), ..ml_expert() }).unwrap();
        s.add_participant(c.id, third.id).unwrap();
        s.add_participant(c.id, ml.id).unwrap(); // already in: no change
        assert_eq!(s.conversation(c.id).unwrap().participants, vec![ml.id, arch.id, third.id]);
        let speakers: Vec<_> = s.messages(c.id).unwrap().iter().map(|m| m.speaker).collect();
        assert_eq!(speakers, vec![None, Some(ml.id), Some(arch.id)]);
    }
}

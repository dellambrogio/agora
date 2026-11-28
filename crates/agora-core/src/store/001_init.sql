CREATE TABLE personas (
    id            INTEGER PRIMARY KEY,
    name          TEXT NOT NULL,
    system_prompt TEXT NOT NULL,
    voice_engine  TEXT NOT NULL,
    voice_model   TEXT NOT NULL,
    voice_speaker INTEGER NOT NULL,
    llm_model     TEXT NOT NULL,
    topic_words   TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);

CREATE TABLE conversations (
    id         INTEGER PRIMARY KEY,
    title      TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

-- Personas in a conversation, in order (v1: exactly one).
CREATE TABLE participants (
    conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    persona_id      INTEGER NOT NULL REFERENCES personas(id) ON DELETE CASCADE,
    position        INTEGER NOT NULL,
    PRIMARY KEY (conversation_id, persona_id)
);

-- Append-only: rows are inserted, or deleted with their conversation; never updated.
CREATE TABLE messages (
    id              INTEGER PRIMARY KEY,
    conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    role            TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    speaker         INTEGER REFERENCES personas(id) ON DELETE SET NULL,
    content_json    TEXT NOT NULL,
    text            TEXT NOT NULL,
    interrupted     INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL
);
CREATE INDEX messages_by_conversation ON messages (conversation_id, id);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

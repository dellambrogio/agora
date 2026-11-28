-- A persona's picture: a square PNG (see avatar.rs), or NULL for initials.
ALTER TABLE personas ADD COLUMN avatar BLOB;

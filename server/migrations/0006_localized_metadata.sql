-- Existing aliases have unknown provenance. Treat them as user-managed.
ALTER TABLE title_aliases ADD COLUMN language TEXT;
ALTER TABLE title_aliases ADD COLUMN source TEXT;
ALTER TABLE title_aliases ADD COLUMN is_original INTEGER NOT NULL DEFAULT 0;
ALTER TABLE title_aliases ADD COLUMN user_managed INTEGER NOT NULL DEFAULT 1;

CREATE TABLE user_metadata_preferences (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    preferred_metadata_language TEXT,
    metadata_language_priority TEXT NOT NULL
);

CREATE TABLE user_title_display (
    user_id TEXT NOT NULL,
    title_id TEXT NOT NULL,
    alias_id TEXT REFERENCES title_aliases(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, title_id),
    FOREIGN KEY (user_id, title_id) REFERENCES user_titles(user_id, title_id) ON DELETE CASCADE
);

CREATE INDEX idx_user_title_display_alias ON user_title_display(alias_id);

ALTER TABLE external_sources ADD COLUMN content_languages TEXT;
ALTER TABLE external_sources ADD COLUMN metadata_languages TEXT;
ALTER TABLE user_metadata_preferences ADD COLUMN rating_source_priority TEXT NOT NULL DEFAULT '[]';
ALTER TABLE title_aliases ADD COLUMN external_id TEXT;
ALTER TABLE title_aliases ADD COLUMN updated_at TEXT;

CREATE TABLE title_source_metadata (
    title_id TEXT NOT NULL REFERENCES titles(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    external_id TEXT NOT NULL,
    descriptions TEXT NOT NULL,
    rating TEXT,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    checked_at TEXT,
    PRIMARY KEY (title_id, source, external_id)
);

CREATE INDEX idx_title_source_metadata_identity ON title_source_metadata(source, external_id);
CREATE TABLE source_match_cache (
    title_id TEXT NOT NULL REFERENCES titles(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    query TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (title_id, source, query)
);

CREATE TABLE metadata_search_cache (
    source TEXT NOT NULL,
    query TEXT NOT NULL,
    results TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (source, query)
);

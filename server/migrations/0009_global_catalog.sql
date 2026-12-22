CREATE TABLE catalog_items (
    source TEXT NOT NULL,
    external_id TEXT NOT NULL,
    seed TEXT NOT NULL,
    checked_until INTEGER NOT NULL DEFAULT 0,
    source_config TEXT,
    PRIMARY KEY (source, external_id)
);

CREATE TABLE catalog_source_metadata (
    catalog_source TEXT NOT NULL,
    catalog_external_id TEXT NOT NULL,
    source TEXT NOT NULL,
    external_id TEXT NOT NULL,
    metadata TEXT NOT NULL,
    PRIMARY KEY (catalog_source, catalog_external_id, source),
    FOREIGN KEY (catalog_source, catalog_external_id)
        REFERENCES catalog_items(source, external_id) ON DELETE CASCADE
);
CREATE INDEX idx_catalog_source_identity ON catalog_source_metadata(source, external_id);

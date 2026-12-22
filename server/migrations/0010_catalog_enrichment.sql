ALTER TABLE catalog_items ADD COLUMN retry_pending INTEGER NOT NULL DEFAULT 0;

CREATE TABLE catalog_cover_signatures (
    url TEXT PRIMARY KEY,
    signature TEXT NOT NULL,
    expires_at INTEGER NOT NULL
);

CREATE TABLE catalog_provider_checks (
    catalog_source TEXT NOT NULL,
    catalog_external_id TEXT NOT NULL,
    provider TEXT NOT NULL,
    configuration TEXT NOT NULL,
    next_query INTEGER NOT NULL DEFAULT 0,
    retry_at INTEGER NOT NULL,
    PRIMARY KEY (catalog_source, catalog_external_id, provider, configuration),
    FOREIGN KEY (catalog_source, catalog_external_id)
        REFERENCES catalog_items(source, external_id) ON DELETE CASCADE
);

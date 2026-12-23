-- Register the ReManga bundle already loaded by the local Docker Compose Plugin Host.
-- Existing source settings are preserved on repeat runs.
PRAGMA busy_timeout = 5000;
BEGIN IMMEDIATE;
WITH plugins(source_key, name) AS (
    VALUES ('remanga', 'ReManga')
)
INSERT INTO external_sources (
    id, name, base_url, content_types, enabled, created_at,
    is_community, priority, source_key, default_explicit
)
SELECT lower(hex(randomblob(16))), name, 'http://plugin-host:4000/' || source_key,
       'manga,manhwa,manhua,one-shot', 1, datetime('now'), 1, 100, source_key, 0
FROM plugins AS plugin
WHERE NOT EXISTS (
    SELECT 1 FROM external_sources AS existing WHERE existing.source_key = plugin.source_key
);
-- A disabled or removed source leaves negative cache entries behind; drop them so
-- re-enabling the source immediately allows fresh matches and metadata lookups.
DELETE FROM source_match_cache WHERE source = 'remanga';
DELETE FROM metadata_search_cache
WHERE source IN ('source:remanga', 'catalog:source:remanga') AND results = '[]';
COMMIT;

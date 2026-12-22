use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Description {
    #[serde(alias = "description")]
    pub text: String,
    pub language: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rating {
    #[serde(default)]
    pub source: String,
    #[serde(alias = "original_value")]
    pub value: f64,
    #[serde(alias = "original_scale")]
    pub scale: f64,
    pub votes: Option<u64>,
    #[serde(default)]
    pub normalized: f64,
}

impl Rating {
    pub fn new(source: &str, value: f64, scale: f64, votes: Option<u64>) -> Option<Self> {
        (scale.is_finite() && scale > 0.0 && value.is_finite() && value >= 0.0 && value <= scale)
            .then(|| Self {
                source: source.into(),
                value,
                scale,
                votes,
                normalized: value / scale * 10.0,
            })
    }
}

#[derive(Debug, Default)]
pub struct Payload {
    pub titles: Vec<crate::localization::ImportedTitle>,
    pub descriptions: Vec<Description>,
    pub rating: Option<Rating>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Record {
    #[serde(skip)]
    pub title_id: String,
    pub source: String,
    pub external_id: String,
    pub updated_at: String,
    #[sqlx(json)]
    pub descriptions: Vec<Description>,
    #[sqlx(json(nullable))]
    pub rating: Option<Rating>,
}

pub async fn load(pool: &SqlitePool, ids: &str) -> sqlx::Result<Vec<Record>> {
    sqlx::query_as(
        "SELECT m.* FROM title_source_metadata m
         LEFT JOIN external_sources s ON s.source_key = m.source
         WHERE m.title_id IN (SELECT value FROM json_each(?))
           AND COALESCE(s.enabled, 1) = 1
         ORDER BY COALESCE(s.priority, 100), m.source, m.updated_at DESC, m.external_id",
    )
    .bind(ids)
    .fetch_all(pool)
    .await
}

pub async fn save(
    pool: &SqlitePool,
    title_id: &str,
    source: &str,
    external_id: &str,
    payload: Payload,
) -> sqlx::Result<()> {
    store(pool, title_id, source, external_id, payload, false).await
}

pub async fn save_search(
    pool: &SqlitePool,
    title_id: &str,
    source: &str,
    external_id: &str,
    payload: Payload,
) -> sqlx::Result<()> {
    store(pool, title_id, source, external_id, payload, true).await
}

async fn store(
    pool: &SqlitePool,
    title_id: &str,
    source: &str,
    external_id: &str,
    payload: Payload,
    from_search: bool,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    crate::localization::import_into(&mut tx, title_id, source, Some(external_id), payload.titles)
        .await?;
    sqlx::query(
        "INSERT INTO title_source_metadata (title_id, source, external_id, descriptions, rating, checked_at)
         VALUES (?, ?, ?, ?, ?, CASE WHEN ? THEN NULL ELSE CURRENT_TIMESTAMP END)
         ON CONFLICT(title_id, source, external_id) DO UPDATE SET
           descriptions = CASE WHEN excluded.checked_at IS NULL AND title_source_metadata.checked_at IS NOT NULL
             THEN title_source_metadata.descriptions
             ELSE (SELECT json_group_array(json(value)) FROM (
               SELECT value FROM json_each(excluded.descriptions)
               UNION ALL
               SELECT old.value FROM json_each(title_source_metadata.descriptions) old
               WHERE NOT EXISTS (
                 SELECT 1 FROM json_each(excluded.descriptions) new
                 WHERE json_extract(new.value, '$.language') IS json_extract(old.value, '$.language')
               )
             )) END,
           rating = CASE WHEN excluded.checked_at IS NULL AND title_source_metadata.checked_at IS NOT NULL
                         THEN COALESCE(title_source_metadata.rating, excluded.rating)
                         WHEN ? THEN COALESCE(excluded.rating, title_source_metadata.rating)
                         ELSE excluded.rating END,
           updated_at = CURRENT_TIMESTAMP,
           checked_at = COALESCE(excluded.checked_at, title_source_metadata.checked_at)",
    )
    .bind(title_id)
    .bind(source)
    .bind(external_id)
    .bind(sqlx::types::Json(payload.descriptions))
    .bind(payload.rating.map(sqlx::types::Json))
    .bind(from_search)
    .bind(from_search || !matches!(source, "anilist" | "mangadex" | "mangaupdates"))
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

pub fn descriptions(value: &serde_json::Value) -> Vec<Description> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(language, text)| {
            Some(Description {
                text: text.as_str()?.trim().to_owned(),
                language: crate::localization::language(language),
            })
            .filter(|value| !value.text.is_empty())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_provider_scores_and_rejects_invalid_scales() {
        let rating = Rating::new("anilist", 85.0, 100.0, None).unwrap();
        assert_eq!(rating.normalized, 8.5);
        assert!(Rating::new("invalid", 85.0, 10.0, None).is_none());
        assert!(Rating::new("invalid", 0.0, 0.0, None).is_none());
    }
}

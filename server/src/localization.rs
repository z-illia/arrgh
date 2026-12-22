use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};

use crate::error::{AppError, AppResult};

#[derive(Debug, Serialize, Deserialize)]
pub struct Preferences {
    pub preferred_metadata_language: Option<String>,
    pub metadata_language_priority: Vec<String>,
    #[serde(default)]
    pub rating_source_priority: Option<Vec<String>>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            preferred_metadata_language: None,
            rating_source_priority: Some(Vec::new()),
            metadata_language_priority: ["uk", "ru", "en", "ja"].map(String::from).to_vec(),
        }
    }
}

pub fn language(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_lowercase();
    let mut parts = value.split('-');
    let first = parts.next()?;
    if !(2..=8).contains(&first.len())
        || !first.bytes().all(|b| b.is_ascii_alphabetic())
        || !parts
            .all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
        || value.len() > 35
    {
        return None;
    }
    Some(value)
}

pub fn validate_language(value: &str) -> AppResult<String> {
    language(value)
        .ok_or_else(|| AppError::UnprocessableEntity("Invalid metadata language code".into()))
}

impl Preferences {
    pub fn languages(&self) -> impl Iterator<Item = &str> {
        self.preferred_metadata_language
            .iter()
            .chain(&self.metadata_language_priority)
            .map(String::as_str)
    }

    pub fn sort_ratings(&self, ratings: &mut [crate::metadata::values::Rating]) {
        ratings.sort_by_key(|rating| {
            self.rating_source_priority
                .iter()
                .flatten()
                .position(|source| source == &rating.source)
                .unwrap_or(usize::MAX)
        });
    }

    pub async fn load(pool: &SqlitePool, user_id: &str) -> sqlx::Result<Self> {
        let row: Option<(Option<String>, String, String)> = sqlx::query_as(
            "SELECT preferred_metadata_language, metadata_language_priority, rating_source_priority
             FROM user_metadata_preferences WHERE user_id = ?",
        )
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
        Ok(
            row.map_or_else(Self::default, |(preferred, priority, ratings)| Self {
                rating_source_priority: Some(serde_json::from_str(&ratings).unwrap_or_default()),
                preferred_metadata_language: preferred,
                metadata_language_priority: serde_json::from_str(&priority)
                    .unwrap_or_else(|_| Self::default().metadata_language_priority),
            }),
        )
    }

    pub async fn save(mut self, pool: &SqlitePool, user_id: &str) -> AppResult<Self> {
        if !(1..=20).contains(&self.metadata_language_priority.len()) {
            return Err(AppError::UnprocessableEntity(
                "Enter 1 to 20 priority languages".into(),
            ));
        }
        self.preferred_metadata_language = self
            .preferred_metadata_language
            .as_deref()
            .map(validate_language)
            .transpose()?;
        let mut priority = Vec::new();
        for code in &self.metadata_language_priority {
            let code = validate_language(code)?;
            if !priority.contains(&code) {
                priority.push(code);
            }
        }
        self.metadata_language_priority = priority;
        if let Some(ratings) = &mut self.rating_source_priority {
            ratings.retain(|source| !source.trim().is_empty());
            if ratings.len() > 50 || ratings.iter().any(|source| source.len() > 100) {
                return Err(AppError::UnprocessableEntity(
                    "Invalid rating source priority".into(),
                ));
            }
        }
        sqlx::query(
            "INSERT INTO user_metadata_preferences
             (user_id, preferred_metadata_language, metadata_language_priority, rating_source_priority)
             VALUES (?, ?, ?, COALESCE(?, '[]'))
             ON CONFLICT(user_id) DO UPDATE SET
             preferred_metadata_language = excluded.preferred_metadata_language,
             metadata_language_priority = excluded.metadata_language_priority,
             rating_source_priority = COALESCE(?, user_metadata_preferences.rating_source_priority)",
        )
        .bind(user_id)
        .bind(&self.preferred_metadata_language)
        .bind(serde_json::json!(self.metadata_language_priority).to_string())
        .bind(self.rating_source_priority.as_ref().map(|ratings| serde_json::json!(ratings).to_string()))
        .bind(self.rating_source_priority.as_ref().map(|ratings| serde_json::json!(ratings).to_string()))
        .execute(pool)
        .await?;
        Self::load(pool, user_id).await.map_err(Into::into)
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct LocalizedTitle {
    pub id: String,
    pub alias: String,
    pub language: Option<String>,
    pub source: Option<String>,
    pub is_original: bool,
    pub user_managed: bool,
    pub external_id: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportedTitle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub title: String,
    pub language: Option<String>,
    #[serde(default)]
    pub is_original: bool,
}

pub async fn import(
    pool: &SqlitePool,
    title_id: &str,
    source: &str,
    candidates: Vec<ImportedTitle>,
) -> sqlx::Result<()> {
    import_external(pool, title_id, source, None, candidates).await
}

pub async fn import_external(
    pool: &SqlitePool,
    title_id: &str,
    source: &str,
    external_id: Option<&str>,
    candidates: Vec<ImportedTitle>,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    import_into(&mut tx, title_id, source, external_id, candidates).await?;
    tx.commit().await
}

pub(crate) async fn import_into(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    title_id: &str,
    source: &str,
    external_id: Option<&str>,
    candidates: Vec<ImportedTitle>,
) -> sqlx::Result<()> {
    for candidate in candidates {
        let alias = candidate.title.trim();
        if alias.is_empty() {
            continue;
        }
        let code = candidate.language.as_deref().and_then(language);
        // Acquire the write lock and check for existing data in the same statement.
        // The explicit language comparison allows identical spellings in distinct languages.
        sqlx::query(
            "INSERT INTO title_aliases (id, title_id, alias, language, source, is_original, user_managed)
             SELECT ?, ?, ?, ?, ?, ?, 0 WHERE NOT EXISTS (
                 SELECT 1 FROM title_aliases WHERE title_id = ? AND alias = ? COLLATE NOCASE
                 AND source = ? AND (external_id IS ? OR external_id IS NULL)
                 AND (user_managed = 1 OR language IS ? OR language IS NULL)
             )",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(title_id)
        .bind(alias)
        .bind(&code)
        .bind(source)
        .bind(candidate.is_original)
        .bind(title_id)
        .bind(alias)
        .bind(source)
        .bind(external_id)
        .bind(&code)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
                "UPDATE title_aliases SET language = COALESCE(language, ?),
                 is_original = MAX(is_original, ?), external_id = COALESCE(external_id, ?),
                 updated_at = CURRENT_TIMESTAMP
                 WHERE title_id = ? AND alias = ? COLLATE NOCASE AND user_managed = 0
                 AND source = ? AND (external_id IS ? OR external_id IS NULL) AND (language IS NULL OR language IS ?)",
            )
            .bind(&code)
            .bind(candidate.is_original)
            .bind(external_id)
            .bind(title_id)
            .bind(alias)
            .bind(source)
            .bind(external_id)
            .bind(&code)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

#[derive(Default)]
pub struct TitleNames {
    pub aliases: Vec<LocalizedTitle>,
    pub selection: Option<Option<String>>,
    pub metadata: Vec<crate::metadata::values::Record>,
}

impl TitleNames {
    pub fn display<'a>(&'a self, canonical: &'a str, preferences: &Preferences) -> &'a str {
        match &self.selection {
            Some(None) => return canonical,
            Some(Some(id)) => {
                if let Some(alias) = self.aliases.iter().find(|alias| alias.id == *id) {
                    return &alias.alias;
                }
            }
            None => {}
        }
        preferences
            .languages()
            .find_map(|code| {
                self.aliases
                    .iter()
                    .find(|a| a.language.as_deref() == Some(code))
            })
            .map_or(canonical, |a| &a.alias)
    }

    pub fn description(&self, preferences: &Preferences) -> Option<&str> {
        let values = || self.metadata.iter().flat_map(|record| &record.descriptions);
        preferences
            .languages()
            .find_map(|code| values().find(|value| value.language.as_deref() == Some(code)))
            .or_else(|| values().next())
            .map(|value| value.text.as_str())
    }

    pub fn ratings(&self, preferences: &Preferences) -> Vec<crate::metadata::values::Rating> {
        let mut seen = std::collections::HashSet::new();
        let mut ratings: Vec<_> = self
            .metadata
            .iter()
            .filter_map(|record| record.rating.as_ref())
            .filter(|rating| seen.insert(&rating.source))
            .cloned()
            .collect();
        preferences.sort_ratings(&mut ratings);
        ratings
    }

    pub fn original(&self) -> Option<&str> {
        self.aliases
            .iter()
            .find(|a| a.is_original)
            .map(|a| a.alias.as_str())
    }
}

pub async fn load_names(
    pool: &SqlitePool,
    user_id: &str,
    title_ids: &[&str],
) -> sqlx::Result<HashMap<String, TitleNames>> {
    let ids = serde_json::json!(title_ids).to_string();
    let mut names = HashMap::<String, TitleNames>::new();
    let rows: Vec<(
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        bool,
        bool,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT a.title_id, a.id, a.alias, a.language, a.source, a.is_original,
                    a.user_managed, a.external_id, a.updated_at
             FROM title_aliases a LEFT JOIN external_sources s ON s.source_key = a.source
             WHERE a.title_id IN (SELECT value FROM json_each(?))
             AND (a.user_managed = 1 OR COALESCE(s.enabled, 1) = 1)
             ORDER BY a.user_managed DESC, COALESCE(s.priority, 100),
             CASE a.source WHEN 'mangadex' THEN 0 WHEN 'anilist' THEN 1 ELSE 2 END,
             a.source, a.updated_at DESC, a.alias COLLATE BINARY, a.id",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    for (
        title_id,
        id,
        alias,
        language,
        source,
        is_original,
        user_managed,
        external_id,
        updated_at,
    ) in rows
    {
        names
            .entry(title_id)
            .or_default()
            .aliases
            .push(LocalizedTitle {
                id,
                alias,
                language,
                source,
                is_original,
                user_managed,
                external_id,
                updated_at,
            });
    }
    for record in crate::metadata::values::load(pool, &ids).await? {
        names
            .entry(record.title_id.clone())
            .or_default()
            .metadata
            .push(record);
    }
    let selections: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT title_id, alias_id FROM user_title_display
         WHERE user_id = ? AND title_id IN (SELECT value FROM json_each(?))",
    )
    .bind(user_id)
    .bind(ids)
    .fetch_all(pool)
    .await?;
    for (title_id, alias_id) in selections {
        names.entry(title_id).or_default().selection = Some(alias_id);
    }
    Ok(names)
}

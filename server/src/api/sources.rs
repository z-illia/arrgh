//! `/api/sources` — port of `Api/Sources.cs` (ADR 0033, S3 #125). List is
//! auth-only; add/patch/delete are admin-gated. `POST` stays a 502 stub
//! until the plugin system is ported (ADR 0030) — matches .NET exactly.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::auth::Claims;
use crate::error::{AppError, AppResult};
use crate::sources;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/", get(list).post(add)).route(
        "/{id}",
        axum::routing::patch(patch_source).delete(delete_source),
    )
}

#[derive(Serialize)]
struct SourceRowDto {
    id: String,
    name: String,
    base_url: String,
    has_api_key: bool,
    content_types: Vec<String>,
    enabled: bool,
    is_community: bool,
    priority: i64,
    content_languages: Option<Vec<String>>,
    metadata_languages: Option<Vec<String>>,
    manifest_content_languages: Vec<String>,
    manifest_metadata_languages: Vec<String>,
}

impl From<sources::SourceRow> for SourceRowDto {
    fn from(s: sources::SourceRow) -> Self {
        Self {
            id: s.id,
            name: s.name,
            base_url: s.base_url,
            has_api_key: s.api_key.is_some(),
            content_types: s
                .content_types
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect(),
            enabled: s.enabled,
            is_community: s.is_community,
            priority: s.priority,
            content_languages: s
                .content_languages
                .and_then(|value| serde_json::from_str(&value).ok()),
            metadata_languages: s
                .metadata_languages
                .and_then(|value| serde_json::from_str(&value).ok()),
            manifest_content_languages: Vec::new(),
            manifest_metadata_languages: Vec::new(),
        }
    }
}

async fn list(
    _claims: Claims,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<SourceRowDto>>> {
    let rows = sources::list_ordered_by_created_at(&state.db).await?;
    let manifests = sources::manifest_languages(&state.http, &state.config.plugin_host_url).await;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                let manifest = manifests
                    .iter()
                    .find(|item| Some(item.id.as_str()) == row.source_key.as_deref());
                let mut dto = SourceRowDto::from(row);
                if let Some(manifest) = manifest {
                    dto.manifest_content_languages =
                        sources::language_codes(&manifest.content_languages);
                    dto.manifest_metadata_languages =
                        sources::language_codes(&manifest.metadata_languages);
                }
                dto
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct AddSourceBody {
    #[allow(dead_code)]
    base_url: String,
    #[allow(dead_code)]
    api_key: Option<String>,
}

/// Stub — must probe the plugin host to get name/content_types/default_explicit.
/// Wired when the plugin system is ported (ADR 0030).
async fn add(claims: Claims, Json(_body): Json<AddSourceBody>) -> AppResult<StatusCode> {
    claims.require_admin()?;
    Ok(StatusCode::BAD_GATEWAY)
}

#[derive(Deserialize)]
struct PatchSourceBody {
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    content_languages: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "present")]
    metadata_languages: Option<Option<Vec<String>>>,
    priority: Option<i64>,
}

async fn patch_source(
    claims: Claims,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PatchSourceBody>,
) -> AppResult<StatusCode> {
    claims.require_admin()?;
    let content = encode_languages(body.content_languages)?;
    let metadata = encode_languages(body.metadata_languages)?;
    let invalidate = body.enabled == Some(true) || content.is_some() || metadata.is_some();
    let mut tx = state.db.begin().await?;
    let updated: Option<(Option<String>,)> = sqlx::query_as(
        "UPDATE external_sources SET enabled = COALESCE(?, enabled), priority = COALESCE(?, priority),
           content_languages = CASE WHEN ? THEN ? ELSE content_languages END,
           metadata_languages = CASE WHEN ? THEN ? ELSE metadata_languages END WHERE id = ?
           RETURNING source_key",
    )
    .bind(body.enabled)
    .bind(body.priority)
    .bind(content.is_some())
    .bind(content.flatten())
    .bind(metadata.is_some())
    .bind(metadata.flatten())
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (source_key,) = updated.ok_or(AppError::NotFound)?;
    if let Some(source_key) = source_key.filter(|_| invalidate) {
        sqlx::query("DELETE FROM source_match_cache WHERE source = ?")
            .bind(&source_key)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM metadata_search_cache WHERE source IN (?, ?) AND results = '[]'")
            .bind(format!("source:{source_key}"))
            .bind(format!("catalog:source:{source_key}"))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn delete_source(
    claims: Claims,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    claims.require_admin()?;
    if !sources::delete(&state.db, &id).await? {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

fn encode_languages(value: Option<Option<Vec<String>>>) -> AppResult<Option<Option<String>>> {
    value
        .map(|value| {
            value
                .map(|codes| {
                    if codes.len() > 50 {
                        return Err(AppError::UnprocessableEntity(
                            "Too many source languages".into(),
                        ));
                    }
                    for code in &codes {
                        crate::localization::validate_language(code)?;
                    }
                    Ok(serde_json::json!(sources::language_codes(&codes)).to_string())
                })
                .transpose()
        })
        .transpose()
}

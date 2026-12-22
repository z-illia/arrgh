//! Metadata authority clients for Discover fan-out (ADR 0031, S6 #128).
//!
//! ponytail: the ADR floats splitting this into an `arrgh-metadata` crate
//! once there's "a second crate's worth of code to move" — six thin HTTP
//! clients with no reuse target outside `arrgh-server` don't clear that bar
//! (workspace ceremony with zero functional benefit for a single-binary
//! deployment), so this stays a module. Revisit if a second consumer shows up.
//!
//! E-Hentai (`Services/EHentaiService.cs`) is dead code in .NET — zero
//! references outside its own file, superseded by nhentai (queried directly
//! via plugin-host in `crate::discover`, not a metadata-authority client).
//! Not ported.

pub mod anilist;
pub mod language;
pub mod mangadex;
pub mod mangaupdates;
pub mod novelupdates;
pub mod royalroad;
pub mod values;
pub mod wuxiaworld;

use std::collections::HashSet;
use std::time::Duration;

use crate::localization::ImportedTitle;
use crate::state::AppState;
use crate::titles;
use values::{Description, Payload};

pub async fn enrich_titles(state: &AppState, title_id: &str, seen: &mut HashSet<(String, String)>) {
    let _guard = state.enrich_metadata.lock().await;
    if let Err(error) = enrich_known_sources(state, title_id, seen).await {
        tracing::warn!(%title_id, %error, "Could not store localized title metadata");
    }
}

async fn enrich_known_sources(
    state: &AppState,
    title_id: &str,
    seen: &mut HashSet<(String, String)>,
) -> anyhow::Result<()> {
    let mut targets: std::collections::VecDeque<_> =
        titles::title_source_links(&state.db, title_id)
            .await?
            .into();
    let identities: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT metadata_source, metadata_source_id, mangaupdates_id FROM titles WHERE id = ?",
    )
    .bind(title_id)
    .fetch_optional(&state.db)
    .await?;
    if let Some((source, external_id, mu_id)) = identities {
        if let (Some(source), Some(id)) = (source, external_id) {
            targets.push_back((source, id));
        }
        if let Some(mu_id) = mu_id {
            targets.push_back(("mangaupdates".into(), mu_id));
        }
    }

    let stored: Vec<(String, String)> =
        sqlx::query_as("SELECT source, external_id FROM title_source_metadata WHERE title_id = ?")
            .bind(title_id)
            .fetch_all(&state.db)
            .await?;
    targets.extend(stored);
    let enabled: std::collections::HashMap<String, bool> = sqlx::query_as::<_, (String, bool)>(
        "SELECT source_key, enabled FROM external_sources WHERE source_key IS NOT NULL",
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .collect();

    // Process MangaDex first so its explicit AniList cross-reference can be used
    // when ARRgh has no direct AniList identity for this title.
    targets
        .make_contiguous()
        .sort_by_key(|(source, _)| source != "mangadex");
    let known_anilist = targets.iter().any(|(source, _)| source == "anilist");
    while let Some((source, id)) = targets.pop_front() {
        if enabled.get(&source) == Some(&false) {
            continue;
        }
        if !seen.insert((source.clone(), id.clone())) {
            continue;
        }
        let fresh: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM title_source_metadata WHERE title_id = ? AND source = ?
              AND external_id = ? AND checked_at > datetime('now', '-1 day'))",
        )
        .bind(title_id)
        .bind(&source)
        .bind(&id)
        .fetch_one(&state.db)
        .await?;
        if fresh {
            continue;
        }
        let _permit = state.metadata_requests.acquire().await?;
        let result = fetch_payload(state, Some(title_id), &source, &id).await;
        match result {
            Ok((candidates, links)) => {
                targets.extend(
                    links
                        .into_iter()
                        .filter(|(source, _)| source != "anilist" || !known_anilist),
                );
                values::save(&state.db, title_id, &source, &id, candidates).await?;
                if !targets.is_empty() {
                    tokio::time::sleep(Duration::from_millis(750)).await;
                }
            }
            Err(error) => {
                tracing::warn!(%title_id, %source, %error, "Could not fetch localized titles")
            }
        }
    }
    Ok(())
}

/// Fetch metadata for an established provider identity. Library callers may
/// additionally update their canonical record with cover and bibliographic data.
pub async fn fetch_payload(
    state: &AppState,
    title_id: Option<&str>,
    source: &str,
    id: &str,
) -> anyhow::Result<(Payload, Vec<(String, String)>)> {
    let mut links = Vec::new();
    let payload = match source {
        "mangadex" => {
            let (payload, anilist) =
                mangadex::detail(&state.http, &state.config.mangadex_meta_url, id).await?;
            links.extend(anilist.map(|id| ("anilist".into(), id)));
            payload
        }
        "anilist" => anilist::detail(&state.http, &state.config.anilist_url, id).await?,
        "mangaupdates" => import_mangaupdates(state, title_id, id).await?,
        _ => import_plugin(state, title_id, source, id).await?,
    };
    Ok((payload, links))
}

async fn import_mangaupdates(
    state: &AppState,
    title_id: Option<&str>,
    id: &str,
) -> anyhow::Result<Payload> {
    let id = id.parse()?;
    let response = tokio::time::timeout(
        Duration::from_secs(15),
        mangaupdates::series_detail(&state.http, &state.config.mangaupdates_url, id),
    )
    .await??;
    let Some(series) = response else {
        return Ok(Payload::default());
    };
    if let (Some(title_id), Some(cover)) = (title_id, &series.cover_url) {
        titles::set_cover_url_if_absent(&state.db, title_id, cover).await?;
    }
    Ok(Payload {
        titles: series
            .associated_names
            .into_iter()
            .map(|title| ImportedTitle {
                source: None,
                title,
                language: None,
                is_original: false,
            })
            .collect(),
        descriptions: series
            .description
            .map(|text| Description {
                text,
                language: Some("en".into()),
            })
            .into_iter()
            .collect(),
        rating: series.rating,
    })
}

async fn import_plugin(
    state: &AppState,
    title_id: Option<&str>,
    source: &str,
    id: &str,
) -> anyhow::Result<Payload> {
    let Some(mut metadata) = plugin_metadata(state, source, id).await? else {
        return Ok(Payload::default());
    };
    if let Some(title_id) = title_id {
        if let Some(cover) = metadata.cover_url.as_deref().map(str::trim) {
            if reqwest::Url::parse(cover)
                .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
            {
                titles::set_cover_url_if_absent(&state.db, title_id, cover).await?;
            }
        }
        if metadata.author.is_some() || metadata.tags.is_some() {
            titles::coalesce_update_title(
                &state.db,
                title_id,
                None,
                metadata.author.as_deref(),
                metadata.year.map(i64::from),
                metadata.tags.as_deref(),
            )
            .await?;
        }
    }
    let fallback = crate::sources::metadata_language(
        &state.db,
        &state.http,
        &state.config.plugin_host_url,
        source,
    )
    .await;
    // Legacy Com-X metadata used a Russian catalog heading with untagged alternates.
    if metadata.title_language.is_none()
        && matches!(source, "comx" | "com-x")
        && fallback.is_none()
        && crate::sources::configured_languages(&state.db, source, true)
            .await?
            .is_none()
        && metadata.localized_titles.is_empty()
    {
        metadata.title_language = Some("ru".into());
    }
    Ok(metadata.into_metadata(source, fallback.as_deref()))
}

pub(crate) async fn plugin_metadata(
    state: &AppState,
    source: &str,
    id: &str,
) -> anyhow::Result<Option<crate::discover::SourceSearchHit>> {
    let source_languages = crate::sources::configured_languages(&state.db, source, true).await?;
    let url = format!(
        "{}/{}/manga/{}/meta",
        state.config.plugin_host_url.trim_end_matches('/'),
        urlencoding::encode(source),
        urlencoding::encode(id)
    );
    let mut request = state.http.get(url);
    if let Some(languages) = source_languages {
        request = request.query(&[("languages", languages.join(","))]);
    }
    let response = request.timeout(Duration::from_secs(42)).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let metadata = response
        .error_for_status()?
        .json::<crate::discover::SourceSearchHit>()
        .await?;
    Ok(Some(metadata))
}

pub async fn refresh_loop(state: AppState) {
    tokio::time::sleep(Duration::from_secs(30)).await;
    loop {
        let _ = sqlx::query("DELETE FROM metadata_search_cache WHERE expires_at <= unixepoch()")
            .execute(&state.db)
            .await;
        let _ = sqlx::query("DELETE FROM source_match_cache WHERE expires_at <= unixepoch()")
            .execute(&state.db)
            .await;
        let ids = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT title_id FROM user_titles ORDER BY title_id",
        )
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
        for id in ids {
            if let Err(error) = crate::api::discover::enrich_library_matches(&state, &id).await {
                tracing::warn!(title_id = %id, %error, "Could not match metadata providers");
            }
            let mut seen = HashSet::new();
            enrich_titles(&state, &id, &mut seen).await;
            if let Ok(Some(title)) = titles::fetch_title(&state.db, &id, "").await {
                crate::discover::match_sources(
                    &state.db,
                    &state.http,
                    &state.config.plugin_host_url,
                    &id,
                    &title.title,
                    &title.content_type,
                    title.is_explicit,
                )
                .await;
            }
            enrich_titles(&state, &id, &mut seen).await;
        }
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}

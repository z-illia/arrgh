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
pub mod mangadex;
pub mod mangaupdates;
pub mod novelupdates;
pub mod royalroad;
pub mod wuxiaworld;

use std::collections::HashSet;
use std::time::Duration;

use crate::localization::{self, ImportedTitle};
use crate::state::AppState;
use crate::titles;

pub async fn enrich_titles(state: &AppState, title_id: &str, seen: &mut HashSet<(String, String)>) {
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
            if matches!(
                source.as_str(),
                "mangadex" | "anilist" | "mangaupdates" | "com-x" | "comx"
            ) {
                targets.push_back((source, id));
            }
        }
        if let Some(mu_id) = mu_id {
            targets.push_back(("mangaupdates".into(), mu_id));
        }
    }

    // Process MangaDex first so its explicit AniList cross-reference can be used
    // when ARRgh has no direct AniList identity for this title.
    targets
        .make_contiguous()
        .sort_by_key(|(source, _)| source != "mangadex");
    let known_anilist = targets.iter().any(|(source, _)| source == "anilist");
    while let Some((source, id)) = targets.pop_front() {
        if !seen.insert((source.clone(), id.clone())) {
            continue;
        }
        let result = match source.as_str() {
            "mangadex" => {
                mangadex::localized_titles(&state.http, &state.config.mangadex_meta_url, &id)
                    .await
                    .map(|(titles, anilist_id)| {
                        if let Some(id) = anilist_id.filter(|_| !known_anilist) {
                            targets.push_back(("anilist".into(), id));
                        }
                        titles
                    })
            }
            "anilist" => {
                anilist::localized_titles(&state.http, &state.config.anilist_url, &id).await
            }
            "mangaupdates" => import_mangaupdates(state, title_id, &id).await,
            "com-x" | "comx" => import_comx(state, title_id, &source, &id).await,
            _ => continue,
        };
        match result {
            Ok(candidates) => {
                localization::import(&state.db, title_id, &source, candidates).await?
            }
            Err(error) => {
                tracing::warn!(%title_id, %source, %error, "Could not fetch localized titles")
            }
        }
    }
    Ok(())
}

async fn import_mangaupdates(
    state: &AppState,
    title_id: &str,
    id: &str,
) -> anyhow::Result<Vec<ImportedTitle>> {
    let id = id.parse()?;
    let response = tokio::time::timeout(
        Duration::from_secs(15),
        mangaupdates::series_detail(&state.http, &state.config.mangaupdates_url, id),
    )
    .await??;
    let Some(series) = response else {
        return Ok(Vec::new());
    };
    if let Some(cover) = &series.cover_url {
        titles::set_cover_url_if_absent(&state.db, title_id, cover).await?;
    }
    Ok(std::iter::once(series.title)
        .chain(series.associated_names)
        .map(|title| ImportedTitle {
            source: None,
            title,
            language: None,
            is_original: false,
        })
        .collect())
}

async fn import_comx(
    state: &AppState,
    title_id: &str,
    source: &str,
    id: &str,
) -> anyhow::Result<Vec<ImportedTitle>> {
    #[derive(serde::Deserialize)]
    struct Metadata {
        #[serde(default)]
        localized_titles: Vec<ImportedTitle>,
        title: Option<String>,
        cover_url: Option<String>,
        #[serde(default)]
        aliases: Vec<String>,
    }

    let url = format!(
        "{}/{source}/manga/{}/meta",
        state.config.plugin_host_url.trim_end_matches('/'),
        urlencoding::encode(id)
    );
    let response = state
        .http
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    let metadata = response.error_for_status()?.json::<Metadata>().await?;
    if let Some(cover) = metadata.cover_url.as_deref().map(str::trim) {
        if reqwest::Url::parse(cover)
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
        {
            titles::set_cover_url_if_absent(&state.db, title_id, cover).await?;
        }
    }
    if !metadata.localized_titles.is_empty() {
        return Ok(metadata.localized_titles);
    }

    // Com-X 0.4 publishes the Russian catalog heading and untagged alternates.
    Ok(metadata
        .title
        .into_iter()
        .map(|title| ImportedTitle {
            source: None,
            title,
            language: Some("ru".into()),
            is_original: false,
        })
        .chain(metadata.aliases.into_iter().map(|title| ImportedTitle {
            source: None,
            title,
            language: None,
            is_original: false,
        }))
        .collect())
}

//! `/api/discover` — port of `Api/Discover.cs` (ADR 0033 S6 #128; ADR 0031
//! fan-out/dedup; ADR 0032 trending lanes). E-Hentai is dead code in .NET
//! (superseded by nhentai) and isn't ported — see `crate::metadata`'s module
//! doc.

use std::convert::Infallible;
use std::future::Future;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures::future::{join_all, BoxFuture};
use futures::stream::{FuturesUnordered, StreamExt};
use futures::FutureExt;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::api::titles::TitleDto;
use crate::auth::Claims;
use crate::content;
use crate::discover::{self, DiscoverResult};
use crate::error::{AppError, AppResult};
use crate::localization::{self, ImportedTitle, Preferences};
use crate::metadata;
use crate::settings;
use crate::state::AppState;
use crate::titles;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(search))
        .route("/stream", get(search_stream))
        .route("/sources", get(search_sources))
        .route("/trending/manga", get(trending_manga))
        .route("/trending/manhwa", get(trending_manhwa))
        .route("/trending/manhua", get(trending_manhua))
        .route("/trending/adult-manhwa", get(trending_adult_manhwa))
        .route("/add", axum::routing::post(add))
}

// ── GET / — fan-out search ──────────────────────────────────────────────

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    source: Option<String>,
}

/// Per-source bound on every Discover search leg (spec 021). Generous on
/// purpose: nhentai legitimately takes ~20–60 s and streaming means a slow
/// source no longer delays the others — this only stops a hung one from
/// holding the search open forever. The shared `reqwest::Client` has no
/// timeout of its own.
pub const DISCOVER_SOURCE_TIMEOUT: Duration = Duration::from_secs(90);

enum LegError {
    Timeout,
    Failed(anyhow::Error),
}

async fn bounded<T>(
    limit: Duration,
    leg: impl Future<Output = anyhow::Result<T>>,
) -> Result<T, LegError> {
    match tokio::time::timeout(limit, leg).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(LegError::Failed(e)),
        Err(_) => Err(LegError::Timeout),
    }
}

type LegResult = Result<Vec<DiscoverResult>, LegError>;

struct Leg {
    key: String,
    label: String,
    fut: BoxFuture<'static, LegResult>,
}

/// The Discover fan-out, one entry per queried authority in `AUTHORITY_ORDER`.
/// nhentai is only included for explicit-enabled users.
fn metadata_legs(state: &AppState, q: &str, allow_explicit: bool) -> Vec<Leg> {
    let cfg = &state.config;
    let limit = cfg.discover_source_timeout;
    let http = || state.http.clone();
    let q = || q.to_string();
    let leg = |key: &str,
               label: &str,
               fut: BoxFuture<'static, anyhow::Result<Vec<DiscoverResult>>>| Leg {
        key: key.into(),
        label: label.into(),
        fut: bounded(limit, fut).boxed(),
    };
    let mut legs = vec![
        leg(
            "mangaupdates",
            "MangaUpdates",
            search_mu(http(), cfg.mangaupdates_url.clone(), q()).boxed(),
        ),
        leg(
            "anilist",
            "AniList",
            search_anilist(http(), cfg.anilist_url.clone(), q(), allow_explicit).boxed(),
        ),
        leg(
            "mangadex",
            "MangaDex",
            search_mangadex(http(), cfg.mangadex_meta_url.clone(), q()).boxed(),
        ),
        leg(
            "novelupdates",
            "NovelUpdates",
            search_novelupdates(http(), cfg.plugin_host_url.clone(), q()).boxed(),
        ),
        leg(
            "wuxiaworld",
            "WuxiaWorld",
            search_wuxiaworld(http(), cfg.wuxiaworld_meta_url.clone(), q()).boxed(),
        ),
        leg(
            discover::ROYALROAD,
            "Royal Road",
            search_royalroad(http(), cfg.plugin_host_url.clone(), q()).boxed(),
        ),
    ];
    if allow_explicit {
        legs.push(leg(
            "nhentai",
            "nhentai",
            search_nhentai(http(), cfg.plugin_host_url.clone(), q()).boxed(),
        ));
    }
    legs
}

/// Fire-and-forget cover-cache seeding for MU results — mirrors
/// `SeedAndCacheCoverAsync`. .NET re-fetches MU here (redundant network
/// call); reusing the already-mapped results instead, same output.
fn seed_mu_covers(state: &AppState, mu_results: &[DiscoverResult]) {
    for r in mu_results {
        if let Some(cover) = r.cover_url.clone() {
            let db = state.db.clone();
            let http = state.http.clone();
            let title = r.title.clone();
            let download_dir = state.config.download_dir.clone();
            let source_id = r.mangaupdates_id.clone();
            tokio::spawn(async move {
                discover::seed_and_cache_cover(
                    &db,
                    &http,
                    &title,
                    &cover,
                    &download_dir,
                    "mangaupdates",
                    &source_id,
                )
                .await;
            });
        }
    }
}

#[derive(sqlx::FromRow)]
struct InstalledSource {
    source_key: String,
    name: String,
    content_types: String,
    default_explicit: bool,
}

async fn installed_sources(
    state: &AppState,
    allow_explicit: bool,
) -> sqlx::Result<Vec<InstalledSource>> {
    sqlx::query_as(
        "SELECT source_key, name, content_types, default_explicit FROM external_sources
         WHERE enabled = 1 AND source_key IS NOT NULL AND (? OR default_explicit = 0)
         ORDER BY priority, name, source_key",
    )
    .bind(allow_explicit)
    .fetch_all(&state.db)
    .await
}

async fn search_sources(
    claims: Claims,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<SourceInfo>>> {
    Ok(Json(
        installed_sources(&state, claims.allow_explicit)
            .await?
            .into_iter()
            .map(|source| SourceInfo {
                key: format!("source:{}", source.source_key),
                label: source.name,
            })
            .collect(),
    ))
}

async fn search_legs(
    state: &AppState,
    query: &SearchQuery,
    allow_explicit: bool,
    expected_type: Option<&str>,
) -> AppResult<Vec<Leg>> {
    let scope = query.source.as_deref().unwrap_or("all");
    let mut legs = if matches!(scope, "all" | "metadata") {
        metadata_legs(state, &query.q, allow_explicit)
    } else {
        Vec::new()
    };
    if scope == "metadata" {
        return Ok(legs);
    }
    let mut seen = std::collections::HashSet::new();
    for source in installed_sources(state, allow_explicit).await? {
        if expected_type.is_some_and(|kind| {
            !source
                .content_types
                .split(',')
                .any(|value| value.trim() == kind)
        }) {
            continue;
        }
        let key = format!("source:{}", source.source_key);
        if (scope != "all" && scope != key && scope != source.source_key)
            || !seen.insert(key.clone())
        {
            continue;
        }
        // These authorities already use the plugin's search endpoint.
        if scope == "all"
            && matches!(
                source.source_key.as_str(),
                "royalroad" | "novelupdates" | "nhentai"
            )
        {
            continue;
        }
        let label = source.name.clone();
        let fut = bounded(
            state.config.discover_source_timeout,
            source_search(
                state.http.clone(),
                state.config.plugin_host_url.clone(),
                source,
                query.q.clone(),
                allow_explicit,
                expected_type.map(str::to_owned),
            ),
        )
        .boxed();
        legs.push(Leg { key, label, fut });
    }
    if legs.is_empty() {
        return Err(AppError::UnprocessableEntity(
            "Search source is unavailable".into(),
        ));
    }
    Ok(legs)
}

async fn search(
    claims: Claims,
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> AppResult<Json<Vec<DiscoverResult>>> {
    let outcomes = join_all(
        search_legs(&state, &query, claims.allow_explicit, None)
            .await?
            .into_iter()
            .map(|leg| async move { (leg.key, leg.fut.await) }),
    )
    .await;
    let mut raw = Vec::new();
    let mut any_succeeded = false;
    for (key, outcome) in outcomes {
        if let Ok(items) = outcome {
            any_succeeded = true;
            if key == "mangaupdates" {
                seed_mu_covers(&state, &items);
            }
            raw.extend(items);
        }
    }
    if !any_succeeded {
        return Err(AppError::BadGateway);
    }
    let preferences = Preferences::load(&state.db, &claims.user_id).await?;
    Ok(Json(
        search_results(&state, &claims, &preferences, raw, &query.q).await?,
    ))
}

async fn search_results(
    state: &AppState,
    claims: &Claims,
    preferences: &Preferences,
    mut raw: Vec<DiscoverResult>,
    query: &str,
) -> AppResult<Vec<DiscoverResult>> {
    let mut fallbacks = std::collections::HashMap::new();
    for item in &mut raw {
        let label = item.source_label.get_or_insert_with(|| {
            match item.source.as_str() {
                "mangaupdates" => "MangaUpdates",
                "anilist" => "AniList",
                "mangadex" => "MangaDex",
                "novelupdates" => "NovelUpdates",
                "wuxiaworld" => "WuxiaWorld",
                "royalroad" => "Royal Road",
                other => other,
            }
            .to_owned()
        });
        item.matched_sources.push(label.clone());
        if item.via_source && !fallbacks.contains_key(&item.source) {
            let fallback = crate::sources::configured_languages(&state.db, &item.source, true)
                .await?
                .and_then(crate::sources::single_language);
            fallbacks.insert(item.source.clone(), fallback);
        }
        tag_metadata(item, fallbacks.get(&item.source).and_then(Option::as_deref));
    }
    let mut items = discover::merge_fan_out(raw, query);
    let normalized_query = discover::normalize_title(query);
    if normalized_query.contains(' ') {
        items.retain(|result| result.matches_phrase(&normalized_query));
    }
    let mut items = enrich_and_check_library(&state.db, &claims.user_id, items).await?;
    for item in &mut items {
        item.localize(preferences, query);
    }
    Ok(items)
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum SourceIssue {
    ChallengeRedirect,
    AccessChallenge,
    SignInRequired,
    AccessDenied,
    RedirectFailed,
    TimedOut,
    SourceUnavailable,
}

impl std::fmt::Display for SourceIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SourceIssue {}

fn source_response_issue(status: reqwest::StatusCode, error: &str) -> SourceIssue {
    if status == reqwest::StatusCode::GATEWAY_TIMEOUT {
        return SourceIssue::TimedOut;
    }
    // Only forward known categories. The upstream string may contain URLs or session details.
    if error.contains("/ANTI_BOT]") || error.contains("[ANTI_BOT]") {
        if ["301", "302", "303", "307", "308"]
            .iter()
            .any(|code| error.contains(&format!("(HTTP {code})")))
        {
            SourceIssue::ChallengeRedirect
        } else {
            SourceIssue::AccessChallenge
        }
    } else if error.contains("/AUTH_REDIRECT]") || error.contains("/AUTH_REQUIRED]") {
        SourceIssue::SignInRequired
    } else if error.contains("/ACCESS_DENIED]") {
        SourceIssue::AccessDenied
    } else if error.contains("/REDIRECT_TARGET]") || error.contains("/REDIRECT_LOOP]") {
        SourceIssue::RedirectFailed
    } else {
        SourceIssue::SourceUnavailable
    }
}

async fn source_search(
    http: reqwest::Client,
    plugin_host_url: String,
    source: InstalledSource,
    q: String,
    allow_explicit: bool,
    expected_type: Option<String>,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let url = format!(
        "{}/{}/search?q={}",
        plugin_host_url.trim_end_matches('/'),
        urlencoding::encode(&source.source_key),
        urlencoding::encode(&q)
    );
    let content_type = expected_type
        .as_deref()
        .or_else(|| {
            source
                .content_types
                .split(',')
                .map(str::trim)
                .find(|ct| content::CONTENT_TYPES.contains(ct) || *ct == "one-shot")
        })
        .unwrap_or(content::MANGA);
    let response = http.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        #[derive(Deserialize)]
        struct PluginError {
            error: String,
        }
        let body = response.json::<PluginError>().await.ok();
        let message = body.as_ref().map_or("", |body| body.error.as_str());
        return Err(source_response_issue(status, message).into());
    }
    let hits = response.json::<Vec<discover::SourceSearchHit>>().await?;
    Ok(hits
        .into_iter()
        .filter_map(|hit| {
            let mut result = discover::source_hit_to_result(hit, &source.source_key, content_type)?;
            result.is_explicit |= source.default_explicit || result.content_type == content::HENTAI;
            result.source_label = Some(source.name.clone());
            (allow_explicit || !result.is_explicit).then_some(result)
        })
        .collect())
}

// ── GET /stream — same fan-out, NDJSON per-source progress (spec 021) ────

#[derive(Serialize)]
struct SourceInfo {
    key: String,
    label: String,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum LegStatus {
    Found,
    Empty,
    Error,
    Timeout,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum StreamEvent {
    Sources {
        sources: Vec<SourceInfo>,
    },
    Source {
        key: String,
        status: LegStatus,
        count: usize,
        ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        issue: Option<SourceIssue>,
        /// Full merged list so far — same shape as `GET /api/discover`.
        results: Vec<DiscoverResult>,
    },
    Done {
        ok: bool,
    },
}

async fn search_stream(
    claims: Claims,
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> AppResult<Response> {
    let legs = search_legs(&state, &query, claims.allow_explicit, None).await?;
    let preferences = Preferences::load(&state.db, &claims.user_id).await?;
    let sources = legs
        .iter()
        .map(|l| SourceInfo {
            key: l.key.clone(),
            label: l.label.clone(),
        })
        .collect();
    let started = Instant::now();
    let mut pending: FuturesUnordered<_> = legs
        .into_iter()
        .enumerate()
        .map(|(i, l)| async move { (i, l.key, l.fut.await) })
        .collect();
    let mut slots: Vec<Option<Vec<DiscoverResult>>> = (0..pending.len()).map(|_| None).collect();

    let (tx, rx) = futures::channel::mpsc::unbounded::<Result<String, Infallible>>();
    // A failed send means the client went away — returning drops `pending`,
    // which cancels the remaining legs.
    let send = move |e: StreamEvent| {
        let line = serde_json::to_string(&e).expect("serializable event") + "\n";
        tx.unbounded_send(Ok(line)).is_ok()
    };
    tokio::spawn(async move {
        if !send(StreamEvent::Sources { sources }) {
            return;
        }
        let mut any_succeeded = false;
        let mut results = Vec::new();
        while let Some((i, key, outcome)) = pending.next().await {
            let ms = started.elapsed().as_millis() as u64;
            let issue = match &outcome {
                Ok(_) => None,
                Err(LegError::Timeout) => Some(SourceIssue::TimedOut),
                Err(LegError::Failed(error)) => {
                    tracing::debug!("discover: {key} failed: {error:#}");
                    Some(
                        error
                            .downcast_ref::<SourceIssue>()
                            .copied()
                            .unwrap_or_else(|| match error.downcast_ref::<reqwest::Error>() {
                                Some(error) if error.is_timeout() => SourceIssue::TimedOut,
                                _ => SourceIssue::SourceUnavailable,
                            }),
                    )
                }
            };
            let (status, count) = match &outcome {
                Ok(v) if v.is_empty() => (LegStatus::Empty, 0),
                Ok(v) => (LegStatus::Found, v.len()),
                Err(_) if matches!(issue, Some(SourceIssue::TimedOut)) => (LegStatus::Timeout, 0),
                Err(_) => (LegStatus::Error, 0),
            };
            if let Ok(v) = outcome {
                any_succeeded = true;
                if key == "mangaupdates" {
                    seed_mu_covers(&state, &v);
                }
                slots[i] = Some(v);
                // Leg order, not completion order, so the settled list is
                // identical to the one-shot endpoint's.
                let raw = slots.iter().flatten().flatten().cloned().collect();
                match search_results(&state, &claims, &preferences, raw, &query.q).await {
                    Ok(r) => results = r,
                    Err(e) => tracing::warn!("discover stream: library check failed: {e:?}"),
                }
            }
            let event = StreamEvent::Source {
                key,
                status,
                count,
                ms,
                issue,
                results: results.clone(),
            };
            if !send(event) {
                return;
            }
        }
        send(StreamEvent::Done { ok: any_succeeded });
    });

    Ok((
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Body::from_stream(rx),
    )
        .into_response())
}

async fn search_mu(
    http: reqwest::Client,
    base: String,
    q: String,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let series = metadata::mangaupdates::search(&http, &base, &q).await?;
    Ok(discover::filter_mu_scope(
        series.into_iter().map(mu_to_result).collect(),
    ))
}

async fn search_anilist(
    http: reqwest::Client,
    endpoint: String,
    q: String,
    allow_explicit: bool,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let series = metadata::anilist::search(&http, &endpoint, &q, allow_explicit).await?;
    Ok(series.into_iter().map(anilist_to_result).collect())
}

async fn search_mangadex(
    http: reqwest::Client,
    base: String,
    q: String,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let series = metadata::mangadex::search(&http, &base, &q).await?;
    Ok(series.into_iter().map(mangadex_to_result).collect())
}

async fn search_novelupdates(
    http: reqwest::Client,
    plugin_host_url: String,
    q: String,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let series = metadata::novelupdates::search(&http, &plugin_host_url, &q).await?;
    Ok(series.into_iter().map(novelupdates_to_result).collect())
}

async fn search_wuxiaworld(
    http: reqwest::Client,
    base: String,
    q: String,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let series = metadata::wuxiaworld::search(&http, &base, &q).await?;
    Ok(series.into_iter().map(wuxiaworld_to_result).collect())
}

async fn search_royalroad(
    http: reqwest::Client,
    plugin_host_url: String,
    q: String,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let series = metadata::royalroad::search(&http, &plugin_host_url, &q).await?;
    Ok(series.into_iter().map(royalroad_to_result).collect())
}

#[derive(Deserialize)]
struct PluginSearchResult {
    id: Option<String>,
    title: Option<String>,
}

async fn search_nhentai(
    http: reqwest::Client,
    plugin_host_url: String,
    q: String,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let url = format!(
        "{}/nhentai/search?q={}",
        plugin_host_url.trim_end_matches('/'),
        urlencoding::encode(&q)
    );
    let resp = http.get(&url).send().await?.error_for_status()?;
    let results: Vec<PluginSearchResult> = resp.json().await?;
    Ok(results
        .into_iter()
        .map(|s| DiscoverResult {
            mangaupdates_id: s.id.unwrap_or_default(),
            title: s.title.unwrap_or_default(),
            status: "complete".to_string(),
            content_type: content::HENTAI.to_string(),
            source: "nhentai".to_string(),
            is_explicit: true,
            ..Default::default()
        })
        .collect())
}

// ── DTO mapping ──────────────────────────────────────────────────────────

fn mu_to_result(s: metadata::mangaupdates::MuSeries) -> DiscoverResult {
    let is_explicit = s
        .tags
        .as_deref()
        .map(|t| {
            t.split(',').any(|t| {
                let t = t.trim();
                t.eq_ignore_ascii_case("adult") || t.eq_ignore_ascii_case("hentai")
            })
        })
        .unwrap_or(false);
    DiscoverResult {
        mangaupdates_id: s.series_id.to_string(),
        title: s.title,
        localized_titles: s
            .associated_names
            .into_iter()
            .map(|title| ImportedTitle {
                source: None,
                title,
                language: None,
                is_original: false,
            })
            .collect(),
        description: s.description,
        rating: s.rating,
        cover_url: s.cover_url,
        status: s.status,
        author: s.author,
        year: s.year,
        tags: s.tags,
        content_type: s.content_type,
        source: "mangaupdates".to_string(),
        is_explicit,
        ..Default::default()
    }
}

fn anilist_to_result(s: metadata::anilist::AniListSeries) -> DiscoverResult {
    DiscoverResult {
        mangaupdates_id: s.source_id,
        title: s.title,
        localized_titles: s.localized_titles,
        description: s.description,
        rating: s.rating,
        cover_url: s.cover_url,
        status: s.status,
        author: s.author,
        year: s.year,
        content_type: s.content_type,
        source: "anilist".to_string(),
        is_explicit: s.is_adult,
        ..Default::default()
    }
}

fn mangadex_to_result(s: metadata::mangadex::MangaDexSeries) -> DiscoverResult {
    DiscoverResult {
        mangaupdates_id: s.source_id,
        title: s.title,
        localized_titles: s.localized_titles,
        description: s.description,
        localized_descriptions: s.descriptions,
        cover_url: s.cover_url,
        status: s.status,
        author: s.author,
        year: s.year,
        content_type: s.content_type,
        source: "mangadex".to_string(),
        ..Default::default()
    }
}

fn novelupdates_to_result(s: metadata::novelupdates::NovelUpdatesSeries) -> DiscoverResult {
    DiscoverResult {
        mangaupdates_id: s.source_id,
        title: s.title,
        description: s.description,
        cover_url: s.cover_url,
        status: s.status,
        content_type: content::NOVEL.to_string(),
        source: "novelupdates".to_string(),
        ..Default::default()
    }
}

fn wuxiaworld_to_result(s: metadata::wuxiaworld::WuxiaWorldSeries) -> DiscoverResult {
    DiscoverResult {
        mangaupdates_id: s.source_id,
        title: s.title,
        cover_url: s.cover_url,
        status: s.status,
        author: s.author,
        content_type: content::NOVEL.to_string(),
        source: "wuxiaworld".to_string(),
        ..Default::default()
    }
}

fn royalroad_to_result(s: metadata::royalroad::RoyalRoadSeries) -> DiscoverResult {
    DiscoverResult {
        mangaupdates_id: s.source_id,
        title: s.title,
        description: s.description,
        cover_url: s.cover_url,
        status: s.status,
        tags: s.tags,
        content_type: content::NOVEL.to_string(),
        source: discover::ROYALROAD.to_string(),
        ..Default::default()
    }
}

/// Reuses the Discover adapters and limits background traffic independently of user searches.
async fn matching_metadata(
    state: &AppState,
    target: &DiscoverResult,
    known: &std::collections::HashSet<String>,
    title_id: Option<&str>,
    include_plugins: bool,
) -> Vec<DiscoverResult> {
    let mut considered = known.clone();
    let mut names = std::collections::HashSet::new();
    let mut matches = Vec::new();
    let disabled: Vec<String> = sqlx::query_scalar(
        "SELECT source_key FROM external_sources WHERE enabled = 0 AND source_key IS NOT NULL",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    for query in target.names().filter(|name| !name.trim().is_empty()) {
        if !names.insert(discover::normalize_title(query)) {
            continue;
        }
        let mut legs = if include_plugins {
            let request = SearchQuery {
                q: query.into(),
                source: None,
            };
            search_legs(
                state,
                &request,
                target.is_explicit,
                Some(&target.content_type),
            )
            .await
            .unwrap_or_default()
        } else {
            metadata_legs(state, query, target.is_explicit)
        };
        for leg in legs.drain(..) {
            let source = leg.key.strip_prefix("source:").unwrap_or(&leg.key);
            let novel = target.content_type == content::NOVEL;
            let in_scope = if leg.key.starts_with("source:") {
                true
            } else if novel {
                matches!(source, "novelupdates" | "royalroad" | "wuxiaworld")
            } else {
                matches!(source, "mangadex" | "mangaupdates" | "anilist" | "nhentai")
            };
            if !in_scope || considered.contains(source) || disabled.iter().any(|key| key == source)
            {
                continue;
            }
            if let Some(id) = title_id {
                if discover::cached_miss(&state.db, id, source, query).await {
                    continue;
                }
            }
            let Ok(_permit) = state.metadata_requests.acquire().await else {
                return matches;
            };
            let Some(results) =
                cached_metadata_search(&state.db, &leg.key, query, target, leg.fut).await
            else {
                considered.insert(source.into());
                continue;
            };
            let mut candidates = results
                .into_iter()
                .filter(|candidate| target.same_work(candidate));
            if let Some(mut matched) = candidates.next().filter(|_| candidates.next().is_none()) {
                matched.catalog_metadata.clear();
                let fallback = crate::sources::metadata_language(
                    &state.db,
                    &state.http,
                    &state.config.plugin_host_url,
                    source,
                )
                .await;
                tag_metadata(&mut matched, fallback.as_deref());
                matches.push(matched);
                considered.insert(source.into());
            } else if let Some(id) = title_id {
                discover::cache_miss(&state.db, id, source, query).await;
            }
        }
    }
    matches
}

async fn cached_metadata_search(
    pool: &SqlitePool,
    source: &str,
    query: &str,
    target: &DiscoverResult,
    request: BoxFuture<'static, LegResult>,
) -> Option<Vec<DiscoverResult>> {
    let key = format!("{}:{}:{query}", target.is_explicit, target.content_type);
    let cached: Option<String> = sqlx::query_scalar(
        "SELECT results FROM metadata_search_cache WHERE source = ? AND query = ? AND expires_at > unixepoch()"
    ).bind(source).bind(&key).fetch_optional(pool).await.ok().flatten();
    if let Some(results) = cached {
        return serde_json::from_str(&results).ok();
    }
    let response = tokio::time::timeout(Duration::from_secs(12), request).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    if let Ok(Ok(mut results)) = response {
        results.truncate(50);
        let _ = sqlx::query(
            "INSERT INTO metadata_search_cache VALUES (?, ?, ?, unixepoch() + 86400)
             ON CONFLICT(source, query) DO UPDATE SET results = excluded.results, expires_at = excluded.expires_at"
        ).bind(source).bind(key).bind(serde_json::to_string(&results).ok()?).execute(pool).await;
        Some(results)
    } else {
        None
    }
}

fn tag_metadata(result: &mut DiscoverResult, fallback: Option<&str>) {
    if !result
        .localized_titles
        .iter()
        .any(|name| name.title == result.title)
    {
        result.localized_titles.push(ImportedTitle {
            title: result.title.clone(),
            source: None,
            language: None,
            is_original: false,
        });
    }
    for name in &mut result.localized_titles {
        name.source = Some(result.source.clone());
        name.language = name
            .language
            .as_deref()
            .and_then(localization::language)
            .or_else(|| fallback.map(str::to_owned));
    }
    for description in &mut result.localized_descriptions {
        description.language = description
            .language
            .as_deref()
            .and_then(localization::language)
            .or_else(|| fallback.map(str::to_owned));
    }
    if result.localized_descriptions.is_empty() {
        if let Some(text) = &result.description {
            result
                .localized_descriptions
                .push(metadata::values::Description {
                    text: text.clone(),
                    language: fallback.map(str::to_owned),
                });
        }
    }
}

pub(crate) async fn enrich_library_matches(state: &AppState, id: &str) -> anyhow::Result<()> {
    let _guard = state.match_metadata.lock().await;
    let Some(title) = titles::fetch_title(&state.db, id, "").await? else {
        return Ok(());
    };
    if title.author.is_none() && title.year.is_none() {
        return Ok(());
    }
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT source FROM title_source_metadata WHERE title_id = ?
         UNION SELECT source FROM title_sources WHERE title_id = ?
         UNION SELECT metadata_source FROM titles WHERE id = ? AND metadata_source IS NOT NULL",
    )
    .bind(id)
    .bind(id)
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let names = localization::load_names(&state.db, "", &[id]).await?;
    let target = DiscoverResult {
        title: title.title,
        content_type: title.content_type,
        is_explicit: title.is_explicit,
        author: title.author,
        year: title.year.and_then(|value| value.try_into().ok()),
        localized_titles: names
            .into_values()
            .flat_map(|names| names.aliases)
            .map(|name| ImportedTitle {
                title: name.alias,
                source: name.source,
                language: name.language,
                is_original: name.is_original,
            })
            .collect(),
        ..Default::default()
    };
    for result in matching_metadata(
        state,
        &target,
        &known.into_iter().collect(),
        Some(id),
        false,
    )
    .await
    {
        let identity =
            titles::find_id_by_metadata_source(&state.db, &result.source, &result.mangaupdates_id)
                .await?;
        if identity.as_deref().is_some_and(|owner| owner != id) {
            continue;
        }
        metadata::values::save_search(
            &state.db,
            id,
            &result.source,
            &result.mangaupdates_id,
            metadata::values::Payload {
                titles: result.localized_titles,
                descriptions: result.localized_descriptions,
                rating: result.rating,
            },
        )
        .await?;
    }
    Ok(())
}

// ── GET /trending/{lane} ─────────────────────────────────────────────────

async fn enrich_and_check_library(
    pool: &SqlitePool,
    user_id: &str,
    mut items: Vec<DiscoverResult>,
) -> AppResult<Vec<DiscoverResult>> {
    for r in &mut items {
        r.library_id = discover::check_in_library(pool, user_id, r).await?;
        r.in_library = r.library_id.is_some();
        discover::enrich_cover(pool, r).await?;
    }
    Ok(items)
}

async fn trending_manga(
    claims: Claims,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<DiscoverResult>>> {
    let cached = anilist_trending_lane(&state, content::MANGA, "JP", false).await;
    present_trending(&state, &claims, cached).await
}

async fn present_trending(
    state: &AppState,
    claims: &Claims,
    cached: Vec<DiscoverResult>,
) -> AppResult<Json<Vec<DiscoverResult>>> {
    let preferences = localization::Preferences::load(&state.db, &claims.user_id).await?;
    let mut results = enrich_and_check_library(
        &state.db,
        &claims.user_id,
        cached
            .into_iter()
            .take(settings::trending_per_source(&state.db).await)
            .collect(),
    )
    .await?;
    let ids: Vec<_> = results
        .iter()
        .filter_map(|result| result.library_id.as_deref())
        .collect();
    let names = localization::load_names(&state.db, &claims.user_id, &ids).await?;
    let disabled: Vec<String> = sqlx::query_scalar(
        "SELECT source_key FROM external_sources WHERE enabled = 0 AND source_key IS NOT NULL",
    )
    .fetch_all(&state.db)
    .await?;
    for result in &mut results {
        let mut ratings = result.rating.take().into_iter().collect::<Vec<_>>();
        for provider in std::mem::take(&mut result.catalog_metadata) {
            if disabled.contains(&provider.source) {
                continue;
            }
            result.localized_titles.extend(provider.localized_titles);
            result
                .localized_descriptions
                .extend(provider.localized_descriptions);
            ratings.extend(provider.rating);
        }
        result.localize(&preferences, "");
        if let Some(profile) = result.library_id.as_ref().and_then(|id| names.get(id)) {
            if !profile.aliases.is_empty() || profile.selection.is_some() {
                result.display_title = Some(
                    profile
                        .display(
                            result.display_title.as_deref().unwrap_or(&result.title),
                            &preferences,
                        )
                        .into(),
                );
            }
            if let Some(description) = profile.description(&preferences) {
                result.description = Some(description.into());
            }
            ratings.splice(..0, profile.ratings(&preferences));
        }
        let mut seen = std::collections::HashSet::new();
        ratings.retain(|rating| seen.insert(rating.source.clone()));
        preferences.sort_ratings(&mut ratings);
        result.rating = ratings.into_iter().next();
    }
    Ok(Json(results))
}

async fn anilist_trending_lane(
    state: &AppState,
    lane: &str,
    country: &str,
    is_adult: bool,
) -> Vec<DiscoverResult> {
    if let Some(cached) = state.trending.get_fresh(lane) {
        return cached;
    }
    if let Some(stale) = state.trending.get_stale(lane) {
        let state = state.clone();
        let lane = lane.to_owned();
        let country = country.to_owned();
        if let Ok(guard) = state.trending.refresh.clone().try_lock_owned() {
            tokio::spawn(async move {
                let _guard = guard;
                if state.trending.get_fresh(&lane).is_none() {
                    refresh_trending_lane(&state, &lane, &country, is_adult).await;
                }
            });
        }
        return stale;
    }
    let _guard = state.trending.refresh.lock().await;
    match state.trending.get_fresh(lane) {
        Some(cached) => cached,
        None => refresh_trending_lane(state, lane, country, is_adult).await,
    }
}

async fn refresh_trending_lane(
    state: &AppState,
    lane: &str,
    country: &str,
    is_adult: bool,
) -> Vec<DiscoverResult> {
    let fresh = metadata::anilist::trending(
        &state.http,
        &state.config.anilist_url,
        country,
        is_adult,
        50,
    )
    .await;
    if fresh.is_empty() {
        let stale = state.trending.get_stale(lane).unwrap_or_default();
        state.trending.set(lane, stale.clone());
        return stale;
    }
    let mapped: Vec<_> = fresh.into_iter().map(anilist_to_result).collect();
    let generation = state.trending.set(lane, mapped.clone());
    let state = state.clone();
    let lane = lane.to_owned();
    let mut enriched = mapped.clone();
    tokio::spawn(async move {
        let limit = settings::trending_per_source(&state.db).await;
        for index in 0..limit.min(enriched.len()) {
            let target = &enriched[index];
            if target.author.is_none() && target.year.is_none() {
                continue;
            }
            let known = std::collections::HashSet::from([target.source.clone()]);
            let metadata = matching_metadata(&state, target, &known, None, true).await;
            enriched[index].catalog_metadata = metadata;
            if !state.trending.update(&lane, generation, &enriched) {
                break;
            }
        }
    });
    mapped
}

async fn trending_manhwa(
    claims: Claims,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<DiscoverResult>>> {
    let cached = anilist_trending_lane(&state, content::MANHWA, "KR", false).await;
    present_trending(&state, &claims, cached).await
}

async fn trending_manhua(
    claims: Claims,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<DiscoverResult>>> {
    let cached = anilist_trending_lane(&state, content::MANHUA, "CN", false).await;
    present_trending(&state, &claims, cached).await
}

async fn trending_adult_manhwa(
    claims: Claims,
    State(state): State<AppState>,
) -> AppResult<Json<Vec<DiscoverResult>>> {
    if !claims.allow_explicit {
        return Err(AppError::Forbidden);
    }
    let cached = anilist_trending_lane(&state, "adult-manhwa", "KR", true).await;
    present_trending(&state, &claims, cached).await
}

// ── POST /add ────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct AddMangaBody {
    mangaupdates_id: Option<String>,
    source: Option<String>,
    source_id: Option<String>,
    title: String,
    #[serde(default)]
    localized_titles: Vec<ImportedTitle>,
    description: Option<String>,
    cover_url: Option<String>,
    #[serde(default = "default_status")]
    status: String,
    author: Option<String>,
    year: Option<i64>,
    tags: Option<String>,
    #[serde(default = "default_content_type")]
    content_type: String,
    is_explicit: Option<bool>,
}

fn default_status() -> String {
    "unknown".to_string()
}

fn default_content_type() -> String {
    content::MANGA.to_string()
}

async fn add(
    claims: Claims,
    State(state): State<AppState>,
    Json(body): Json<AddMangaBody>,
) -> AppResult<Json<TitleDto>> {
    let resolved_cover = match &body.cover_url {
        Some(u) => discover::resolve_meta_cover(&state.db, u).await?,
        None => None,
    };

    let meta_source = body.source.clone().or_else(|| {
        body.mangaupdates_id
            .as_ref()
            .map(|_| "mangaupdates".to_string())
    });
    let meta_source_id = body
        .source_id
        .clone()
        .or_else(|| body.mangaupdates_id.clone());

    // The web client sends every authority's id as `mangaupdates_id`; only
    // treat it as one when the source actually is MangaUpdates, or a Royal
    // Road/AniList numeric id collides with an unrelated MU series.
    let mu_id = body
        .mangaupdates_id
        .clone()
        .filter(|_| meta_source.as_deref() == Some("mangaupdates"));

    let _add = state.add_title.lock().await;
    let mut existing = None;
    if let (Some(src), Some(sid)) = (&meta_source, &meta_source_id) {
        existing = titles::find_id_by_metadata_source(&state.db, src, sid).await?;
    }
    if existing.is_none() {
        if let Some(mu_id) = &mu_id {
            existing = titles::find_id_by_mangaupdates_id(&state.db, mu_id).await?;
        }
    }

    if existing.is_none() {
        let candidate = DiscoverResult {
            source: meta_source.clone().unwrap_or_default(),
            mangaupdates_id: meta_source_id.clone().unwrap_or_default(),
            title: body.title.clone(),
            content_type: body.content_type.clone(),
            author: body.author.clone(),
            year: body.year.and_then(|year| i32::try_from(year).ok()),
            localized_titles: body.localized_titles.clone(),
            ..Default::default()
        };
        existing = discover::find_work(&state.db, None, &candidate).await?;
    }

    let title_id = if let Some(id) = existing {
        titles::coalesce_update_title(
            &state.db,
            &id,
            body.description.as_deref(),
            body.author.as_deref(),
            body.year,
            body.tags.as_deref(),
        )
        .await?;
        id
    } else {
        let id = uuid::Uuid::new_v4().to_string();
        let has_adult_tag = body
            .tags
            .as_deref()
            .map(|t| t.split(',').any(|t| t.trim().eq_ignore_ascii_case("adult")))
            .unwrap_or(false);
        let is_explicit = body.is_explicit == Some(true)
            || body.content_type == content::HENTAI
            || discover::is_hentai_tag(body.tags.as_deref())
            || has_adult_tag;
        let clean_title =
            discover::strip_search_qualifier(&body.title).unwrap_or_else(|| body.title.clone());

        titles::insert_title(
            &state.db,
            &titles::NewTitle {
                id: &id,
                mangaupdates_id: mu_id.as_deref(),
                metadata_source: meta_source.as_deref(),
                metadata_source_id: meta_source_id.as_deref(),
                title: &clean_title,
                description: body.description.as_deref(),
                cover_url: resolved_cover.as_deref(),
                status: &body.status,
                author: body.author.as_deref(),
                year: body.year,
                tags: body.tags.as_deref(),
                content_type: &body.content_type,
                is_explicit,
            },
        )
        .await?;
        id
    };

    titles::insert_user_title_if_absent(&state.db, &claims.user_id, &title_id).await?;

    if let (Some(source), Some(external_id)) = (&meta_source, &meta_source_id) {
        if let Some(mut catalog) = state.trending.find(source, external_id) {
            let providers = std::mem::take(&mut catalog.catalog_metadata);
            for mut provider in std::iter::once(catalog).chain(providers) {
                let known = titles::find_id_by_metadata_source(
                    &state.db,
                    &provider.source,
                    &provider.mangaupdates_id,
                )
                .await?;
                if known.as_deref().is_some_and(|known| known != title_id) {
                    continue;
                }
                tag_metadata(&mut provider, None);
                metadata::values::save_search(
                    &state.db,
                    &title_id,
                    &provider.source,
                    &provider.mangaupdates_id,
                    metadata::values::Payload {
                        titles: provider.localized_titles,
                        descriptions: provider.localized_descriptions,
                        rating: provider.rating,
                    },
                )
                .await?;
            }
        } else {
            metadata::values::save_search(
                &state.db,
                &title_id,
                source,
                external_id,
                metadata::values::Payload {
                    titles: Vec::new(),
                    descriptions: body
                        .description
                        .as_ref()
                        .map(|text| metadata::values::Description {
                            text: text.clone(),
                            language: None,
                        })
                        .into_iter()
                        .collect(),
                    rating: None,
                },
            )
            .await?;
        }
    }

    if let Some(source) = &meta_source {
        let mut names_by_source = std::collections::BTreeMap::<String, Vec<_>>::new();
        for name in body.localized_titles {
            names_by_source
                .entry(name.source.clone().unwrap_or_else(|| source.clone()))
                .or_default()
                .push(name);
        }
        for (source, names) in names_by_source {
            let external_id = (Some(&source) == meta_source.as_ref())
                .then_some(meta_source_id.as_deref())
                .flatten();
            localization::import_external(&state.db, &title_id, &source, external_id, names)
                .await?;
        }
    }

    drop(_add);
    spawn_add_manga_background(&state, title_id.clone(), resolved_cover);

    let item = titles::fetch_title(&state.db, &title_id, &claims.user_id)
        .await?
        .ok_or_else(|| {
            AppError::Internal(anyhow::anyhow!("title vanished immediately after insert"))
        })?;
    let preferences = crate::localization::Preferences::load(&state.db, &claims.user_id).await?;
    let mut names =
        crate::localization::load_names(&state.db, &claims.user_id, &[&title_id]).await?;
    let mut dto = TitleDto::from(item);
    dto.localize(names.remove(&title_id).unwrap_or_default(), &preferences);
    Ok(Json(dto))
}

/// Enrich known identities before matching, then enrich any newly linked sources.
fn spawn_add_manga_background(state: &AppState, title_id: String, resolved_cover: Option<String>) {
    let state = state.clone();
    tokio::spawn(async move {
        let db = &state.db;
        let http = &state.http;
        let plugin_host_url = &state.config.plugin_host_url;
        titles::clear_sync_log(db, &title_id).await.ok();

        if let Some(cover) = &resolved_cover {
            titles::append_sync_log(db, &title_id, "Downloading cover…").await;
            discover::download_cover(db, http, &title_id, cover, &state.config.download_dir).await;
        }

        let mut seen = Default::default();
        metadata::enrich_titles(&state, &title_id, &mut seen).await;
        let Ok(Some(title)) = titles::fetch_title(db, &title_id, "").await else {
            let _ = titles::update_sync_status(db, &title_id, titles::SYNC_READY).await;
            return;
        };

        discover::match_sources(
            db,
            http,
            plugin_host_url,
            &title_id,
            &title.title,
            &title.content_type,
            title.is_explicit,
        )
        .await;
        if let Err(error) = enrich_library_matches(&state, &title_id).await {
            tracing::warn!(%title_id, %error, "Could not match metadata providers");
        }
        metadata::enrich_titles(&state, &title_id, &mut seen).await;

        titles::append_sync_log(db, &title_id, "Sync complete").await;
        let _ = titles::update_sync_status(db, &title_id, titles::SYNC_READY).await;
    });
}

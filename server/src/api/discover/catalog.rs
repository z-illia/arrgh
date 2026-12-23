use super::{
    catalog_embeddings::{self, Embeddings, Texts},
    *,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub struct CatalogJobs {
    embeddings: Embeddings,
    active: Arc<std::sync::Mutex<HashSet<(String, String)>>>,
    slots: Arc<tokio::sync::Semaphore>,
    providers: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<ProviderState>>>>,
}

#[derive(Default)]
struct ProviderState {
    unavailable_until: Option<Instant>,
}

struct Job {
    key: (String, String),
    active: Arc<std::sync::Mutex<HashSet<(String, String)>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.active.lock().unwrap().remove(&self.key);
    }
}

impl CatalogJobs {
    pub fn new() -> Self {
        Self {
            embeddings: Embeddings::default(),
            active: Arc::default(),
            slots: Arc::new(tokio::sync::Semaphore::new(12)),
            providers: Default::default(),
        }
    }
    async fn provider(&self, source: &str) -> tokio::sync::OwnedMutexGuard<ProviderState> {
        let lock = self
            .providers
            .lock()
            .unwrap()
            .entry(source.into())
            .or_default()
            .clone();
        lock.lock_owned().await
    }
}

#[derive(Deserialize)]
pub(super) struct Identity {
    source: String,
    id: String,
    #[serde(default)]
    q: String,
}

#[derive(Serialize)]
pub(super) struct CatalogDetail {
    item: DiscoverResult,
    pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_ms: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct Item {
    #[sqlx(json)]
    seed: DiscoverResult,
    fresh: bool,
    retry_after_ms: Option<i64>,
}

pub(super) async fn seed(pool: &SqlitePool, item: &DiscoverResult) -> sqlx::Result<()> {
    if item.source.is_empty() || item.mangaupdates_id.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO catalog_items (source, external_id, seed) VALUES (?, ?, ?)
         ON CONFLICT(source, external_id) DO UPDATE SET seed = excluded.seed
         WHERE seed <> excluded.seed",
    )
    .bind(&item.source)
    .bind(&item.mangaupdates_id)
    .bind(sqlx::types::Json(item))
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn providers(
    pool: &SqlitePool,
    source: &str,
    id: &str,
) -> sqlx::Result<Vec<DiscoverResult>> {
    let rows: Vec<sqlx::types::Json<DiscoverResult>> = sqlx::query_scalar(
        "WITH linked AS (
             SELECT catalog_source, catalog_external_id FROM catalog_source_metadata
             WHERE source = ?1 AND external_id = ?2
             UNION
             SELECT ?1, ?2
         )
         SELECT metadata FROM (
             SELECT meta.metadata, meta.source,
                    ROW_NUMBER() OVER (PARTITION BY meta.source ORDER BY
                       (meta.catalog_source = ?1 AND meta.catalog_external_id = ?2) DESC,
                       meta.catalog_source, meta.catalog_external_id) AS priority
             FROM catalog_source_metadata meta
             JOIN linked ON linked.catalog_source = meta.catalog_source
                        AND linked.catalog_external_id = meta.catalog_external_id
         ) WHERE priority = 1 ORDER BY source",
    )
    .bind(source)
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| row.0).collect())
}

async fn save(
    pool: &SqlitePool,
    item: &DiscoverResult,
    provider: &DiscoverResult,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO catalog_source_metadata VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(catalog_source, catalog_external_id, source) DO UPDATE SET
         external_id = excluded.external_id, metadata = excluded.metadata",
    )
    .bind(&item.source)
    .bind(&item.mangaupdates_id)
    .bind(&provider.source)
    .bind(&provider.mangaupdates_id)
    .bind(sqlx::types::Json(provider))
    .execute(pool)
    .await?;
    Ok(())
}

async fn save_if_missing(
    pool: &SqlitePool,
    item: &DiscoverResult,
    provider: &DiscoverResult,
) -> sqlx::Result<()> {
    sqlx::query("INSERT OR IGNORE INTO catalog_source_metadata VALUES (?, ?, ?, ?, ?)")
        .bind(&item.source)
        .bind(&item.mangaupdates_id)
        .bind(&provider.source)
        .bind(&provider.mangaupdates_id)
        .bind(sqlx::types::Json(provider))
        .execute(pool)
        .await?;
    Ok(())
}

type SourceConfig = Vec<(String, bool, Option<String>, String, bool)>;

async fn source_config(pool: &SqlitePool) -> sqlx::Result<SourceConfig> {
    sqlx::query_as(
        "SELECT source_key, enabled, metadata_languages, content_types, default_explicit
         FROM external_sources WHERE source_key IS NOT NULL ORDER BY source_key, id",
    )
    .fetch_all(pool)
    .await
}

pub(super) async fn detail(
    claims: Claims,
    State(state): State<AppState>,
    Query(identity): Query<Identity>,
) -> AppResult<Json<CatalogDetail>> {
    let config = source_config(&state.db).await?;
    let model = state
        .config
        .catalog_embeddings
        .then(catalog_embeddings::model_key);
    let fingerprint = serde_json::to_string(&(6, claims.allow_explicit, &config, &model))
        .map_err(|error| AppError::Internal(error.into()))?;
    let full_fingerprint = if claims.allow_explicit {
        fingerprint.clone()
    } else {
        serde_json::to_string(&(6, true, &config, &model))
            .map_err(|error| AppError::Internal(error.into()))?
    };
    let row: Item = sqlx::query_as(
        "SELECT seed, COALESCE(checked_until > unixepoch() AND source_config IN (?1, ?2), 0) AS fresh,
                CASE WHEN retry_pending = 1 AND checked_until > unixepoch() AND source_config IN (?1, ?2)
                     THEN (checked_until-unixepoch())*1000 END AS retry_after_ms
         FROM catalog_items WHERE source = ?3 AND external_id = ?4",
    )
    .bind(&fingerprint)
    .bind(full_fingerprint)
    .bind(identity.source)
    .bind(identity.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;

    if row.seed.is_explicit && !claims.allow_explicit {
        return Err(AppError::NotFound);
    }
    let preferences = Preferences::load(&state.db, &claims.user_id).await?;
    let pending = !row.fresh;
    if pending {
        schedule(
            &state,
            row.seed.clone(),
            fingerprint,
            &preferences,
            claims.allow_explicit,
        );
    }
    let mut item = row.seed;
    present(
        &state,
        &claims,
        &preferences,
        &config,
        &mut item,
        &identity.q,
    )
    .await?;
    Ok(Json(CatalogDetail {
        item,
        pending,
        retry_after_ms: row.retry_after_ms,
    }))
}

fn schedule(
    state: &AppState,
    item: DiscoverResult,
    fingerprint: String,
    preferences: &Preferences,
    allow_explicit: bool,
) {
    let key = (item.source.clone(), item.mangaupdates_id.clone());
    let mut active = state.catalog_jobs.active.lock().unwrap();
    if active.contains(&key) {
        return;
    }
    let Ok(slot) = state.catalog_jobs.slots.clone().try_acquire_owned() else {
        // Visible clients retry while the bounded worker pool is busy.
        return;
    };
    active.insert(key.clone());
    let job = Job {
        key,
        active: state.catalog_jobs.active.clone(),
    };
    let state = state.clone();
    let languages = preferences.languages().map(str::to_owned).collect();
    tokio::spawn(async move {
        let (_job, _slot) = (job, slot);
        if let Err(error) = enrich(&state, &item, &fingerprint, languages, allow_explicit).await {
            tracing::warn!(source = %item.source, id = %item.mangaupdates_id, %error, "Could not enrich catalog metadata");
        }
    });
}

pub(super) async fn present_list(
    state: &AppState,
    claims: &Claims,
    preferences: &Preferences,
    items: &mut [DiscoverResult],
    query: &str,
) -> AppResult<()> {
    let config = source_config(&state.db).await?;
    for item in items {
        let listed = item.catalog_seed.take();
        let primary = listed.as_deref().unwrap_or(item);
        seed(&state.db, primary).await?;
        let members = std::mem::take(&mut item.catalog_members);
        let primary = listed.as_deref().unwrap_or(item);
        for member in members {
            if member.source != primary.source
                && member.is_explicit == primary.is_explicit
                && catalog_match::compare(primary, &member, false, None).decision
                    == catalog_match::Decision::Confirmed
            {
                save_if_missing(&state.db, primary, &member).await?;
            }
        }
        present(state, claims, preferences, &config, item, query).await?;
    }
    Ok(())
}

async fn present(
    state: &AppState,
    claims: &Claims,
    preferences: &Preferences,
    config: &SourceConfig,
    result: &mut DiscoverResult,
    query: &str,
) -> AppResult<()> {
    tag_metadata(result, None);
    let mut ratings = result.rating.take().into_iter().collect::<Vec<_>>();
    let mut identities = Vec::new();
    for mut provider in providers(&state.db, &result.source, &result.mangaupdates_id).await? {
        if (provider.is_explicit && !claims.allow_explicit)
            || config
                .iter()
                .any(|(key, enabled, ..)| key == &provider.source && !enabled)
        {
            continue;
        }
        tag_metadata(&mut provider, None);
        identities.push((provider.source.clone(), provider.mangaupdates_id));
        result.localized_titles.extend(provider.localized_titles);
        result
            .localized_descriptions
            .extend(provider.localized_descriptions);
        if let Some(rating) = provider.rating {
            if let Some(existing) = ratings
                .iter_mut()
                .find(|existing| existing.source == rating.source)
            {
                *existing = rating;
            } else {
                ratings.push(rating);
            }
        }
        let label = provider.source_label.unwrap_or(provider.source);
        if !result.matched_sources.contains(&label) {
            result.matched_sources.push(label);
        }
    }

    result.library_id = discover::check_in_library(&state.db, &claims.user_id, result).await?;
    if result.library_id.is_none() {
        for (source, id) in identities {
            result.library_id =
                titles::find_owned_id_by_metadata_source(&state.db, &claims.user_id, &source, &id)
                    .await?;
            if result.library_id.is_some() {
                break;
            }
        }
    }
    result.in_library = result.library_id.is_some();
    discover::enrich_cover(&state.db, result).await?;
    result.localize(preferences, query);
    if let Some(id) = &result.library_id {
        if let Some(profile) = localization::load_names(&state.db, &claims.user_id, &[id])
            .await?
            .remove(id)
        {
            if profile.selection.is_some() {
                result.display_title = Some(profile.display(&result.title, preferences).into());
            } else if !profile.aliases.is_empty() {
                result.localized_titles.splice(
                    ..0,
                    profile.aliases.iter().map(|alias| ImportedTitle {
                        title: alias.alias.clone(),
                        language: alias.language.clone(),
                        source: alias.source.clone(),
                        is_original: alias.is_original,
                    }),
                );
                result.localize(preferences, query);
            }
            if let Some(description) = profile.description(preferences) {
                result.description = Some(description.into());
            }
            ratings.splice(..0, profile.ratings(preferences));
        }
    }
    let mut seen = HashSet::new();
    ratings.retain(|rating| seen.insert(rating.source.clone()));
    preferences.sort_ratings(&mut ratings);
    result.rating = ratings.first().cloned();
    result.ratings = ratings;
    Ok(())
}

const WORK_BUDGET: Duration = Duration::from_secs(60);
const RETRY_DELAY: i64 = 25;
const MAX_NAMES: usize = 4;

async fn enrich(
    state: &AppState,
    item: &DiscoverResult,
    fingerprint: &str,
    languages: Vec<String>,
    allow_explicit: bool,
) -> anyhow::Result<()> {
    let started = Instant::now();
    let result = tokio::time::timeout(
        WORK_BUDGET,
        run_enrichment(state, item, fingerprint, &languages, allow_explicit),
    )
    .await;
    let (retry, reason) = match result {
        Ok(Ok(false)) => (false, "completed"),
        Ok(Ok(true)) => (true, "provider deferred"),
        Ok(Err(error)) => {
            tracing::warn!(%error, id = %item.mangaupdates_id, "Catalog enrichment interrupted");
            (true, "operation failed")
        }
        Err(_) => (true, "total time budget reached"),
    };
    sqlx::query(
        "UPDATE catalog_items SET checked_until = unixepoch() + ?, source_config = ?, retry_pending = ?
         WHERE source = ? AND external_id = ?",
    )
    .bind(if retry { RETRY_DELAY } else { 86400 })
    .bind(fingerprint)
    .bind(retry)
    .bind(&item.source)
    .bind(&item.mangaupdates_id)
    .execute(&state.db)
    .await?;
    tracing::info!(target: "arrgh_server::catalog_audit",
        catalog_source = %item.source, catalog_id = %item.mangaupdates_id,
        elapsed_ms = started.elapsed().as_millis() as u64, reason, retry,
        "Catalog enrichment finished");
    Ok(())
}

async fn run_enrichment(
    state: &AppState,
    item: &DiscoverResult,
    fingerprint: &str,
    languages: &[String],
    allow_explicit: bool,
) -> anyhow::Result<bool> {
    let fresh: bool = sqlx::query_scalar(
        "SELECT checked_until > unixepoch() AND source_config IS ?
         FROM catalog_items WHERE source = ? AND external_id = ?",
    )
    .bind(fingerprint)
    .bind(&item.source)
    .bind(&item.mangaupdates_id)
    .fetch_one(&state.db)
    .await?;
    if fresh {
        return Ok(false);
    }

    let config = source_config(&state.db).await?;
    let disabled: HashSet<_> = config
        .iter()
        .filter(|row| !row.1)
        .map(|row| row.0.as_str())
        .collect();
    let mut target = item.clone();
    tag_metadata(&mut target, None);
    let mut known = HashMap::from([(item.source.clone(), target.clone())]);
    for mut provider in providers(&state.db, &item.source, &item.mangaupdates_id).await? {
        if disabled.contains(provider.source.as_str()) || (!allow_explicit && provider.is_explicit)
        {
            continue;
        }
        tag_metadata(&mut provider, None);
        save(&state.db, item, &provider).await?;
        if provider.is_explicit == item.is_explicit {
            target
                .localized_titles
                .extend(provider.localized_titles.clone());
            target.creators.extend(provider.creators.clone());
            target.external_ids.extend(provider.external_ids.clone());
        }
        known.insert(provider.source.clone(), provider);
    }
    // Listing records already contain the provider's current titles, score and cover.
    // Store them up front, without spending the search's budget refetching the same ID.
    if !disabled.contains(item.source.as_str()) {
        let seed = known.get(&item.source).unwrap_or(&target);
        save(&state.db, item, seed).await?;
    }
    let mut by_id = Vec::new();
    for (source, id) in target
        .external_ids
        .iter()
        .chain(known.values().flat_map(|row| &row.external_ids))
    {
        if !known.contains_key(source)
            && !disabled.contains(source.as_str())
            && !by_id
                .iter()
                .any(|row: &DiscoverResult| row.source == *source)
        {
            by_id.push(DiscoverResult {
                source: source.clone(),
                mangaupdates_id: id.clone(),
                content_type: target.content_type.clone(),
                is_explicit: target.is_explicit,
                ..Default::default()
            });
        }
    }
    let mut retry = false;
    let mut known_tasks: FuturesUnordered<BoxFuture<'_, anyhow::Result<DiscoverResult>>> =
        FuturesUnordered::new();
    for mut provider in by_id.into_iter().take(4) {
        known_tasks.push(
            async move {
                let source = provider.source.clone();
                let _turn = acquire_provider(state, &source).await?;
                let updated = hydrate_candidate(state, &mut provider).await?;
                anyhow::ensure!(updated, "External identity returned no detail");
                save(&state.db, item, &provider).await?;
                Ok(provider)
            }
            .boxed(),
        );
    }
    while let Some(result) = known_tasks.next().await {
        match result {
            Ok(provider) => {
                tracing::info!(target: "arrgh_server::catalog_audit", catalog_id = %item.mangaupdates_id,
                    provider = %provider.source, id = %provider.mangaupdates_id, "Catalog external ID confirmed");
                target
                    .localized_titles
                    .extend(provider.localized_titles.clone());
                known.insert(provider.source.clone(), provider);
            }
            Err(_) => retry = true,
        }
    }

    let request = SearchQuery {
        q: target.title.clone(),
        source: None,
    };
    let legs = search_legs(state, &request, allow_explicit, Some(&target.content_type))
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let mut jobs = Vec::new();
    for leg in legs {
        let source = leg.key.strip_prefix("source:").unwrap_or(&leg.key);
        if leg.key == "source:mangadex"
            || disabled.contains(source)
            || !in_scope(&leg.key, &target.content_type)
        {
            continue;
        }
        let row = config.iter().find(|row| row.0 == source);
        let source_languages = row
            .and_then(|row| row.2.as_deref())
            .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
            .unwrap_or_else(|| match source {
                "comx" | "com-x" => vec!["ru".into()],
                "anilist" | "mangaupdates" => vec!["en".into()],
                _ => Vec::new(),
            });
        let rank = languages
            .iter()
            .position(|code| source_languages.contains(code))
            .unwrap_or(languages.len());
        let previous = known.get(source).cloned();
        // Established links already have a reliable identity. Retry only missing detail.
        if previous
            .as_ref()
            .is_some_and(|row| !row.via_source || !row.localized_descriptions.is_empty())
        {
            continue;
        }
        jobs.push((
            rank,
            leg.key,
            source_languages,
            row.is_some_and(|row| row.4),
            previous,
        ));
    }
    jobs.sort_by_key(|(rank, key, ..)| (*rank, !key.starts_with("source:")));
    let target = &target;
    let mut tasks: FuturesUnordered<BoxFuture<'_, anyhow::Result<bool>>> = FuturesUnordered::new();
    let mut queued = jobs.into_iter();
    for _ in 0..4 {
        if let Some((_, key, languages, mixed, previous)) = queued.next() {
            tasks.push(
                async move {
                    enrich_provider(
                        state,
                        item,
                        target,
                        fingerprint,
                        &key,
                        &languages,
                        mixed,
                        allow_explicit,
                        previous,
                    )
                    .await
                }
                .boxed(),
            );
        }
    }
    while let Some(result) = tasks.next().await {
        match result {
            Ok(deferred) => retry |= deferred,
            Err(error) => {
                tracing::warn!(%error, id = %item.mangaupdates_id, "Catalog provider interrupted");
                retry = true;
            }
        }
        if let Some((_, key, languages, mixed, previous)) = queued.next() {
            tasks.push(
                async move {
                    enrich_provider(
                        state,
                        item,
                        target,
                        fingerprint,
                        &key,
                        &languages,
                        mixed,
                        allow_explicit,
                        previous,
                    )
                    .await
                }
                .boxed(),
            );
        }
    }
    Ok(retry)
}

fn query_variants(target: &DiscoverResult, languages: &[String]) -> Vec<String> {
    let mut ranked = vec![(1, target.title.as_str())];
    ranked.extend(target.localized_titles.iter().map(|name| {
        let rank = if name
            .language
            .as_ref()
            .is_some_and(|code| languages.contains(code))
        {
            0
        } else if name.is_original {
            2
        } else if name
            .language
            .as_deref()
            .is_some_and(|code| code.ends_with("-latn"))
        {
            4
        } else {
            3
        };
        (rank, name.title.as_str())
    }));
    ranked.sort_by_key(|(rank, _)| *rank);
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter_map(|(_, query)| {
            let key = catalog_match::query_key(query);
            (!key.is_empty() && query.chars().count() <= 200 && seen.insert(key))
                .then(|| query.to_owned())
        })
        .take(MAX_NAMES)
        .collect()
}

async fn acquire_provider(
    state: &AppState,
    source: &str,
) -> anyhow::Result<tokio::sync::OwnedMutexGuard<ProviderState>> {
    let started = Instant::now();
    let turn = tokio::time::timeout(Duration::from_secs(3), state.catalog_jobs.provider(source))
        .await
        .map_err(|_| anyhow::anyhow!("Provider busy"))?;
    if turn
        .unavailable_until
        .is_some_and(|time| time > Instant::now())
    {
        anyhow::bail!("Provider cooling down");
    }
    tracing::debug!(target: "arrgh_server::catalog_audit", provider=source,
        waited_ms = started.elapsed().as_millis() as u64, "Provider turn acquired");
    Ok(turn)
}

async fn checkpoint(
    pool: &SqlitePool,
    item: &DiscoverResult,
    key: &str,
    configuration: &str,
    cursor: i64,
    delay: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO catalog_provider_checks VALUES (?, ?, ?, ?, ?, unixepoch()+?)
         ON CONFLICT(catalog_source, catalog_external_id, provider, configuration)
         DO UPDATE SET next_query=excluded.next_query, retry_at=excluded.retry_at",
    )
    .bind(&item.source)
    .bind(&item.mangaupdates_id)
    .bind(key)
    .bind(configuration)
    .bind(cursor)
    .bind(delay)
    .execute(pool)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn enrich_provider(
    state: &AppState,
    item: &DiscoverResult,
    target: &DiscoverResult,
    configuration: &str,
    key: &str,
    languages: &[String],
    mixed_catalog: bool,
    allow_explicit: bool,
    previous: Option<DiscoverResult>,
) -> anyhow::Result<bool> {
    let source = key.strip_prefix("source:").unwrap_or(key);
    let start = Instant::now();
    let mut queries = query_variants(target, languages);
    let cursor: Option<(i64, i64)> = sqlx::query_as(
        "SELECT next_query, retry_at-unixepoch() FROM catalog_provider_checks
         WHERE catalog_source=? AND catalog_external_id=? AND provider=? AND configuration=?",
    )
    .bind(&item.source)
    .bind(&item.mangaupdates_id)
    .bind(key)
    .bind(configuration)
    .fetch_optional(&state.db)
    .await?;
    let (index, remaining) = cursor.unwrap_or_default();
    let index = index as usize;
    if remaining > RETRY_DELAY {
        return Ok(false);
    }
    if remaining > 0 {
        return Ok(true);
    }
    if previous.is_none() {
        // A good cached lead costs no request and may be verified by artwork
        // alone while the provider is serving a different title.
        for position in 0..queries.len() {
            let (source_key, normalized, original) =
                search_cache_keys(target, key, &queries[position]);
            if load_search_cache(&state.db, &source_key, &normalized, &original)
                .await?
                .is_some_and(|hits| {
                    hits.iter().any(|hit| {
                        catalog_match::compare(target, hit, mixed_catalog, None).score >= 28
                    })
                })
            {
                queries[..=position].rotate_right(1);
                break;
            }
        }
    }
    let mut steps = 0;
    let mut reason = "query limit reached";
    let mut deferred = false;
    if let Some(mut provider) = previous {
        match detail_turn(state, item, &mut provider).await {
            Ok(()) => reason = "known identity refreshed",
            Err(_) => {
                reason = "detail deferred";
                deferred = true;
            }
        }
    } else {
        // One live search per provider per pass. The checkpoint resumes with
        // the next distinct alias after an empty or unconfirmed result.
        if let Some(query) = queries.get(index) {
            match search_provider(state, target, key, query, allow_explicit).await {
                Ok(results) => {
                    let fallback = crate::sources::single_language(languages.to_vec());
                    let (matched, uncertain) = choose_candidate(
                        state,
                        item,
                        target,
                        source,
                        query,
                        mixed_catalog,
                        fallback.as_deref(),
                        results,
                    )
                    .await?;
                    if let Some((provider, has_details)) = matched {
                        reason = "identity confirmed";
                        save(&state.db, item, &provider).await?;
                        if !has_details && provider.via_source {
                            let mut provider = provider;
                            if detail_turn(state, item, &mut provider).await.is_err() {
                                deferred = true;
                                reason = "identity confirmed; detail deferred";
                            }
                        }
                    } else {
                        steps = 1;
                        deferred = uncertain || index + 1 < queries.len();
                        reason = if uncertain {
                            "candidate verification deferred"
                        } else {
                            "no confirmed candidate"
                        };
                        if uncertain {
                            steps = 0;
                        }
                    }
                }
                Err(error) => {
                    tracing::info!(target: "arrgh_server::catalog_audit", catalog_id = %item.mangaupdates_id, provider=source, query, %error, "Catalog retry scheduled");
                    reason = "source temporarily unavailable";
                    deferred = true;
                }
            }
        }
    }
    let next = if deferred { index + steps } else { 0 };
    checkpoint(
        &state.db,
        item,
        key,
        configuration,
        next as i64,
        if deferred { RETRY_DELAY } else { 86400 },
    )
    .await?;
    tracing::info!(target: "arrgh_server::catalog_audit", catalog_id = %item.mangaupdates_id,
        provider=source, elapsed_ms = start.elapsed().as_millis() as u64, reason, next_query=next,
        "Catalog provider finished");
    Ok(deferred)
}

fn search_cache_keys(target: &DiscoverResult, key: &str, query: &str) -> (String, String, String) {
    let name = if key == "mangaupdates" {
        "catalog:mangaupdates-all-kinds".into()
    } else {
        format!("catalog:{key}")
    };
    let prefix = format!("{}:{}", target.is_explicit, target.content_type);
    (
        name,
        format!("{prefix}:{}", catalog_match::query_key(query)),
        format!("{prefix}:{query}"),
    )
}

async fn load_search_cache(
    pool: &SqlitePool,
    source: &str,
    normalized: &str,
    original: &str,
) -> sqlx::Result<Option<Vec<DiscoverResult>>> {
    let raw: Option<String> = sqlx::query_scalar(
        "SELECT results FROM metadata_search_cache WHERE source = ? AND query IN (?, ?) AND expires_at > unixepoch()
         ORDER BY query = ? DESC LIMIT 1"
    ).bind(source).bind(normalized).bind(original).bind(normalized).fetch_optional(pool).await?;
    Ok(raw.and_then(|json| serde_json::from_str(&json).ok()))
}

async fn search_provider(
    state: &AppState,
    target: &DiscoverResult,
    key: &str,
    query: &str,
    allow_explicit: bool,
) -> anyhow::Result<Vec<DiscoverResult>> {
    let started = Instant::now();
    let (name, normalized, old_key) = search_cache_keys(target, key, query);
    let log = |cached: bool, count: usize| {
        tracing::info!(target: "arrgh_server::catalog_audit",
        catalog_id = %target.mangaupdates_id, provider=key, query, cached, count,
        elapsed_ms = started.elapsed().as_millis() as u64, "Catalog search")
    };
    if let Some(results) = load_search_cache(&state.db, &name, &normalized, &old_key).await? {
        log(true, results.len());
        return Ok(results);
    }
    let source = key.strip_prefix("source:").unwrap_or(key);
    let mut turn = acquire_provider(state, source).await?;
    if let Some(results) = load_search_cache(&state.db, &name, &normalized, &old_key).await? {
        log(true, results.len());
        return Ok(results);
    }
    let request = SearchQuery {
        q: query.into(),
        source: Some(if key.starts_with("source:") {
            key.into()
        } else {
            "metadata".into()
        }),
    };
    let future: BoxFuture<'static, LegResult> = match key {
        "mangadex" | "mangaupdates" => {
            let state = state.clone();
            let key = key.to_owned();
            let query = query.to_owned();
            async move {
                if key == "mangadex" {
                    Ok(metadata::mangadex::search_catalog(
                        &state.http,
                        &state.config.mangadex_meta_url,
                        &query,
                    )
                    .await
                    .map_err(LegError::Failed)?
                    .into_iter()
                    .map(mangadex_to_result)
                    .collect())
                } else {
                    Ok(metadata::mangaupdates::search(
                        &state.http,
                        &state.config.mangaupdates_url,
                        &query,
                    )
                    .await
                    .map_err(LegError::Failed)?
                    .into_iter()
                    .map(mu_to_result)
                    .collect())
                }
            }
            .boxed()
        }
        _ => {
            search_legs(
                state,
                &request,
                if key.starts_with("source:") {
                    allow_explicit
                } else {
                    target.is_explicit
                },
                Some(&target.content_type),
            )
            .await
            .map_err(|error| anyhow::anyhow!("{error:?}"))?
            .into_iter()
            .find(|leg| leg.key == key)
            .ok_or_else(|| anyhow::anyhow!("Source disabled"))?
            .fut
        }
    };
    let timeout = if key.starts_with("source:") { 33 } else { 10 };
    let mut results = match tokio::time::timeout(Duration::from_secs(timeout), future).await {
        Ok(Ok(results)) => results,
        error => {
            turn.unavailable_until = Some(Instant::now() + Duration::from_secs(25));
            let reason = match error {
                Ok(Err(LegError::Failed(error))) => {
                    if let Some(issue) = error.downcast_ref::<SourceIssue>() {
                        format!("{issue:?}")
                    } else {
                        "provider failed".into()
                    }
                }
                _ => "provider timed out".into(),
            };
            tracing::info!(target: "arrgh_server::catalog_audit", catalog_id = %target.mangaupdates_id,
                provider=key, query, elapsed_ms=started.elapsed().as_millis() as u64, reason,
                "Catalog upstream search interrupted");
            anyhow::bail!("{reason}");
        }
    };
    // Keep a short source-specific gap while its request lock is held.
    tokio::time::sleep(Duration::from_millis(750)).await;
    results.truncate(40);
    sqlx::query(
        "INSERT INTO metadata_search_cache VALUES (?, ?, ?, unixepoch()+86400)
         ON CONFLICT(source,query) DO UPDATE SET results=excluded.results,expires_at=excluded.expires_at"
    ).bind(name).bind(normalized).bind(serde_json::to_string(&results)?).execute(&state.db).await?;
    log(false, results.len());
    Ok(results)
}

fn clear_candidate(ranked: &[(DiscoverResult, catalog_match::Evidence, bool)]) -> bool {
    ranked.first().is_some_and(|(_, best, _)| {
        best.decision == catalog_match::Decision::Confirmed
            && ranked
                .get(1)
                .is_none_or(|(_, second, _)| best.score.saturating_sub(second.score) >= 12)
    })
}

async fn choose_candidate(
    state: &AppState,
    item: &DiscoverResult,
    target: &DiscoverResult,
    source: &str,
    query: &str,
    mixed_catalog: bool,
    fallback: Option<&str>,
    results: Vec<DiscoverResult>,
) -> anyhow::Result<(Option<(DiscoverResult, bool)>, bool)> {
    let started = Instant::now();
    let mut ranked: Vec<_> = results
        .into_iter()
        .filter(|hit| !hit.mangaupdates_id.is_empty())
        .map(|hit| {
            let evidence = catalog_match::compare(target, &hit, mixed_catalog, None);
            (hit, evidence, false)
        })
        .collect();
    ranked.sort_by_key(|(_, evidence, _)| std::cmp::Reverse(evidence.score));
    let use_embeddings = state.config.catalog_embeddings && !clear_candidate(&ranked);
    let target_texts = use_embeddings.then(|| Texts::for_work(target));
    let mut incomplete = false;
    let mut initial_vectors = catalog_embeddings::Vectors::new();
    if let Some(target_texts) = &target_texts {
        let candidates: Vec<_> = ranked
            .iter()
            .enumerate()
            .filter(|(_, (_, evidence, _))| {
                evidence.score > 0 && evidence.decision != catalog_match::Decision::Confirmed
            })
            .map(|(index, (hit, _, _))| (index, Texts::for_work(hit)))
            .collect();
        if !candidates.is_empty() {
            let inputs = target_texts
                .inputs()
                .chain(candidates.iter().flat_map(|(_, texts)| texts.inputs()));
            match state.catalog_jobs.embeddings.vectors(state, inputs).await {
                Ok(vectors) => {
                    for (index, texts) in candidates {
                        let (hit, evidence, _) = &mut ranked[index];
                        *evidence = catalog_match::compare_with_embeddings(
                            target,
                            hit,
                            mixed_catalog,
                            None,
                            target_texts.compare(&texts, &vectors),
                        );
                    }
                    initial_vectors = vectors;
                    ranked.sort_by_key(|(_, evidence, _)| std::cmp::Reverse(evidence.score));
                }
                Err(()) => incomplete = true,
            }
        }
    }
    // Do not query every suggested result. A short list needs at least some
    // preliminary evidence before downloading images or calling detail APIs.
    {
        let mut tasks: FuturesUnordered<BoxFuture<'_, bool>> = FuturesUnordered::new();
        for (hit, evidence, detailed) in ranked.iter_mut().take(2) {
            if evidence.score < 28 || evidence.decision == catalog_match::Decision::Confirmed {
                continue;
            }
            let target_texts = target_texts.as_ref();
            let initial_vectors = &initial_vectors;
            tasks.push(
                async move {
                    let initial_cover = catalog_cover::distance(
                        &state.db,
                        target.cover_url.as_deref(),
                        hit.cover_url.as_deref(),
                    )
                    .await;
                    *evidence = catalog_match::compare(target, hit, mixed_catalog, initial_cover);
                    if let Some(texts) = target_texts {
                        if evidence.score > 0
                            && evidence.decision != catalog_match::Decision::Confirmed
                        {
                            *evidence = catalog_match::compare_with_embeddings(
                                target,
                                hit,
                                mixed_catalog,
                                initial_cover,
                                texts.compare(&Texts::for_work(hit), initial_vectors),
                            );
                        }
                    }
                    if evidence.decision == catalog_match::Decision::Confirmed {
                        return false;
                    }
                    let Ok(_permit) = acquire_provider(state, source).await else {
                        return true;
                    };
                    let original_cover = hit.cover_url.clone();
                    let result = hydrate_candidate(state, hit).await;
                    drop(_permit);
                    match result {
                        Ok(updated) => {
                            *detailed = updated;
                            let cover = if hit.cover_url != original_cover {
                                catalog_cover::distance(
                                    &state.db,
                                    target.cover_url.as_deref(),
                                    hit.cover_url.as_deref(),
                                )
                                .await
                                .or(initial_cover)
                            } else {
                                initial_cover
                            };
                            *evidence = catalog_match::compare(target, hit, mixed_catalog, cover);
                            if let Some(texts) = target_texts {
                                if evidence.score > 0
                                    && evidence.decision != catalog_match::Decision::Confirmed
                                {
                                    let candidate = Texts::for_work(hit);
                                    let inputs = texts.inputs().chain(candidate.inputs());
                                    match state.catalog_jobs.embeddings.vectors(state, inputs).await
                                    {
                                        Ok(vectors) => {
                                            *evidence = catalog_match::compare_with_embeddings(
                                                target,
                                                hit,
                                                mixed_catalog,
                                                cover,
                                                texts.compare(&candidate, &vectors),
                                            );
                                        }
                                        Err(()) => return true,
                                    }
                                }
                            }
                            false
                        }
                        Err(_) => true,
                    }
                }
                .boxed(),
            );
        }
        while let Some(retry) = tasks.next().await {
            incomplete |= retry;
        }
    }
    ranked.sort_by_key(|(_, evidence, _)| std::cmp::Reverse(evidence.score));
    let clear_winner = clear_candidate(&ranked);
    for (index, (hit, evidence, _)) in ranked.iter().enumerate() {
        let decision = if index == 0 && clear_winner {
            catalog_match::Decision::Confirmed
        } else if evidence.decision == catalog_match::Decision::Confirmed {
            catalog_match::Decision::Ambiguous
        } else {
            evidence.decision
        };
        tracing::info!(target: "arrgh_server::catalog_audit", catalog_id = %item.mangaupdates_id,
            provider=source, query, candidate_id=%hit.mangaupdates_id, confidence=evidence.score, ?decision,
            evidence=?evidence.reasons, cover_distance=?evidence.cover_distance, elapsed_ms=started.elapsed().as_millis() as u64, "Catalog candidate evaluated");
    }
    let winner = clear_winner.then(|| {
        let (mut hit, _, detailed) = ranked.remove(0);
        tag_metadata(&mut hit, fallback);
        (hit, detailed)
    });
    Ok((winner, incomplete))
}

async fn detail_turn(
    state: &AppState,
    item: &DiscoverResult,
    provider: &mut DiscoverResult,
) -> anyhow::Result<()> {
    let started = Instant::now();
    let _permit = acquire_provider(state, &provider.source).await?;
    if hydrate_candidate(state, provider).await? {
        save(&state.db, item, provider).await?;
    }
    tracing::info!(target: "arrgh_server::catalog_audit", catalog_id=%item.mangaupdates_id,
        provider=%provider.source, elapsed_ms=started.elapsed().as_millis() as u64, "Catalog detail loaded");
    Ok(())
}

async fn hydrate_candidate(
    state: &AppState,
    provider: &mut DiscoverResult,
) -> anyhow::Result<bool> {
    let seconds = if provider.via_source { 30 } else { 8 };
    tokio::time::timeout(Duration::from_secs(seconds), async {
        if provider.via_source {
            let Some(hit) =
                metadata::plugin_metadata(state, &provider.source, &provider.mangaupdates_id)
                    .await?
            else {
                return Ok(false);
            };
            provider.author = hit.author.clone().or(provider.author.take());
            provider.creators.extend(hit.creators.clone());
            provider.creators.extend(hit.artist.clone());
            provider.year = hit.year.or(provider.year);
            provider.cover_url = hit.cover_url.clone().or(provider.cover_url.take());
            provider.description = hit.description.clone().or(provider.description.take());
            provider.source_content_explicit = hit.is_explicit.or(provider.source_content_explicit);
            provider.is_explicit |= hit.is_explicit == Some(true);
            if let Some(kind) = hit
                .content_type
                .as_ref()
                .filter(|kind| content::CONTENT_TYPES.contains(&kind.as_str()))
            {
                provider.content_type = kind.clone();
            }
            provider.external_ids.extend(hit.external_ids.clone());
            let fallback = crate::sources::configured_languages(&state.db, &provider.source, true)
                .await?
                .and_then(crate::sources::single_language)
                .or_else(|| {
                    matches!(provider.source.as_str(), "comx" | "com-x").then(|| "ru".into())
                });
            let payload = hit.into_metadata(&provider.source, fallback.as_deref());
            merge_payload(provider, payload);
        } else if provider.source == "mangaupdates" {
            let Some(series) = metadata::mangaupdates::series_detail(
                &state.http,
                &state.config.mangaupdates_url,
                provider.mangaupdates_id.parse()?,
            )
            .await?
            else {
                return Ok(false);
            };
            *provider = mu_to_result(series);
        } else {
            let (payload, ids) =
                metadata::fetch_payload(state, None, &provider.source, &provider.mangaupdates_id)
                    .await?;
            provider.external_ids.extend(ids);
            merge_payload(provider, payload);
        }
        tag_metadata(provider, None);
        Ok(true)
    })
    .await?
}

fn merge_payload(provider: &mut DiscoverResult, payload: metadata::values::Payload) {
    for title in payload.titles {
        if !provider
            .localized_titles
            .iter()
            .any(|previous| previous.title == title.title && previous.language == title.language)
        {
            provider.localized_titles.push(title);
        }
    }
    for description in payload.descriptions {
        if !provider.localized_descriptions.contains(&description) {
            provider.localized_descriptions.push(description);
        }
    }
    provider.rating = payload.rating.or(provider.rating.take());
}

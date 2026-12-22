//! `/api/discover` domain logic (ADR 0033 S6 #128; ADR 0031 fan-out/dedup;
//! ADR 0015/0021 designated authorities). Port of `Api/Discover.cs`.
//!
//! Two things .NET keeps but never actually calls are **not** ported here,
//! same "don't port dead code" call as `metadata::mod`'s E-Hentai skip:
//! `SearchCandidates`/`KnownNorms` (defined, unit-tested, never invoked from
//! `MatchSourcesAsync` or anywhere else — that function builds its
//! normalized target/aliases inline instead).

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::localization::{ImportedTitle, Preferences};
use crate::metadata::values::{Description, Payload, Rating};
use crate::{chapters, content, sources, titles};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct DiscoverResult {
    pub mangaupdates_id: String,
    pub title: String,
    #[serde(default)]
    pub localized_titles: Vec<ImportedTitle>,
    pub display_title: Option<String>,
    pub original_title: Option<String>,
    pub source_label: Option<String>,
    #[serde(default)]
    pub matched_sources: Vec<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub localized_descriptions: Vec<Description>,
    pub rating: Option<Rating>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ratings: Vec<Rating>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_ids: Vec<(String, String)>,
    #[serde(skip)]
    pub catalog_members: Vec<DiscoverResult>,
    #[serde(skip)]
    pub catalog_seed: Option<Box<DiscoverResult>>,
    pub cover_url: Option<String>,
    pub status: String,
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creators: Vec<String>,
    pub year: Option<i32>,
    pub tags: Option<String>,
    pub content_type: String,
    #[serde(default)]
    pub in_library: bool,
    pub library_id: Option<String>,
    pub source: String,
    #[serde(default)]
    pub is_explicit: bool,
    /// `true` when this result came from querying a content type's configured source plugins
    /// directly (spec 036, #254) rather than from a metadata authority — the UI marks these
    /// distinctly since their metadata is typically thinner (no synopsis).
    #[serde(default)]
    pub via_source: bool,
    /// Explicit content reported for the individual result, before applying a source-wide label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_content_explicit: Option<bool>,
}

// ── pure helpers ─────────────────────────────────────────────────────────

pub fn normalize_title(title: &str) -> String {
    let normalized: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    normalized
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Royal Road — English-original novels (ADR 0034). Metadata authority and
/// chapter Source share this key.
pub const ROYALROAD: &str = "royalroad";

pub const AUTHORITY_ORDER: [&str; 7] = [
    "mangaupdates",
    "anilist",
    "mangadex",
    "novelupdates",
    "wuxiaworld",
    ROYALROAD,
    "nhentai",
];

pub fn designated_authority(content_type: &str) -> &'static str {
    match content_type.to_lowercase().as_str() {
        content::MANHWA => "anilist",
        content::MANHUA => "mangadex",
        content::NOVEL | "web novel" | "light novel" => "novelupdates",
        content::HENTAI => "nhentai",
        _ => "mangaupdates",
    }
}

/// ADR 0031: MangaUpdates is manga-authority only — strip non-manga/one-shot
/// results before dedup so MU novel/manhwa/manhua results can't survive when
/// the designated authority returns nothing.
pub fn filter_mu_scope(results: Vec<DiscoverResult>) -> Vec<DiscoverResult> {
    results
        .into_iter()
        .filter(|r| {
            matches!(
                r.content_type.to_lowercase().as_str(),
                content::MANGA | "one-shot"
            )
        })
        .collect()
}

impl DiscoverResult {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.title.as_str())
            .chain(self.localized_titles.iter().map(|name| name.title.as_str()))
    }

    pub fn same_work(&self, candidate: &Self) -> bool {
        if self.content_type != candidate.content_type || self.is_explicit != candidate.is_explicit
        {
            return false;
        }
        let author = self
            .author
            .as_deref()
            .zip(candidate.author.as_deref())
            .map(|(a, b)| normalize_title(a) == normalize_title(b));
        let year = self.year.zip(candidate.year).map(|(a, b)| a == b);
        if author == Some(false) || year == Some(false) {
            return false;
        }
        let names: std::collections::HashSet<_> = self.names().map(normalize_title).collect();
        let shared_original = self
            .localized_titles
            .iter()
            .filter(|name| name.is_original)
            .any(|original| {
                candidate
                    .localized_titles
                    .iter()
                    .filter(|name| name.is_original)
                    .any(|name| normalize_title(&original.title) == normalize_title(&name.title))
            });
        (author == Some(true) || (year == Some(true) && shared_original))
            && candidate
                .names()
                .map(normalize_title)
                .any(|name| !name.is_empty() && names.contains(&name))
    }

    pub(crate) fn references(&self, candidate: &Self) -> bool {
        self.is_explicit == candidate.is_explicit
            && self
                .external_ids
                .iter()
                .any(|(source, id)| source == &candidate.source && id == &candidate.mangaupdates_id)
    }

    pub(crate) fn matches_plugin(&self, candidate: &Self) -> bool {
        candidate.via_source
            && self.is_explicit == candidate.is_explicit
            && self.content_type == candidate.content_type
            && !self.year.zip(candidate.year).is_some_and(|(a, b)| a != b)
            && !self
                .author
                .as_deref()
                .zip(candidate.author.as_deref())
                .is_some_and(|(a, b)| normalize_title(a) != normalize_title(b))
            && self.names().map(normalize_title).any(|name| {
                !name.is_empty()
                    && candidate
                        .names()
                        .any(|other| normalize_title(other) == name)
            })
    }

    pub fn matches_phrase(&self, normalized_query: &str) -> bool {
        self.names()
            .any(|name| relevance(&normalize_title(name), normalized_query) > 0)
    }

    pub fn localize(&mut self, preferences: &Preferences, query: &str) {
        let query = normalize_title(query);
        self.display_title = preferences
            .languages()
            .find_map(|code| {
                self.localized_titles
                    .iter()
                    .rev()
                    .filter(|name| name.language.as_deref() == Some(code))
                    .max_by_key(|name| relevance(&normalize_title(&name.title), &query))
            })
            .or_else(|| {
                self.localized_titles.iter().find(|name| {
                    relevance(&normalize_title(&name.title), &query)
                        > relevance(&normalize_title(&self.title), &query)
                })
            })
            .map(|name| name.title.clone())
            .or_else(|| Some(self.title.clone()));
        let description = preferences
            .languages()
            .find_map(|code| {
                self.localized_descriptions
                    .iter()
                    .find(|value| value.language.as_deref() == Some(code))
            })
            .or_else(|| self.localized_descriptions.first());
        if let Some(description) = description {
            self.description = Some(description.text.clone());
        }
        self.original_title = self
            .localized_titles
            .iter()
            .find(|name| name.is_original)
            .map(|name| name.title.clone());
    }
}

fn relevance(name: &str, query: &str) -> u8 {
    if name.is_empty() || query.is_empty() {
        return 0;
    }
    if name == query {
        return 5;
    }
    if name
        .strip_prefix(query)
        .is_some_and(|rest| rest.starts_with(' '))
    {
        return 4;
    }
    let words: Vec<_> = name.split_whitespace().collect();
    let query_words: Vec<_> = query.split_whitespace().collect();
    if query_words.len() <= words.len()
        && words
            .windows(query_words.len())
            .any(|part| part == query_words)
    {
        return 3;
    }
    if query_words.iter().all(|word| words.contains(word)) {
        return 2;
    }
    u8::from(query_words.iter().all(|word| {
        words.contains(word)
            || (word.chars().count() >= 3
                && word.chars().all(char::is_alphabetic)
                && words.iter().any(|candidate| candidate.starts_with(word)))
    }))
}

struct ResultGroup {
    result: DiscoverResult,
    identities: Vec<(String, String)>,
    names: std::collections::HashSet<String>,
}

impl ResultGroup {
    fn new(result: DiscoverResult) -> Self {
        let names = result
            .names()
            .map(normalize_title)
            .filter(|name| !name.is_empty())
            .collect();
        let identities = vec![(result.source.clone(), result.mangaupdates_id.clone())];
        Self {
            result,
            identities,
            names,
        }
    }

    fn matches(&self, other: &Self) -> bool {
        let mut same_id = false;
        for (source, id) in &self.identities {
            for (_, other_id) in other.identities.iter().filter(|(key, _)| key == source) {
                if id.is_empty() || id != other_id {
                    // Distinct matches from the same catalog can share aliases.
                    return false;
                }
                same_id = true;
            }
        }
        let comics = |kind: &str| {
            matches!(
                kind,
                content::MANGA | content::MANHWA | content::MANHUA | "one-shot"
            )
        };
        let a = &self.result;
        let b = &other.result;
        let same_kind = a.content_type.eq_ignore_ascii_case(&b.content_type)
            || ((a.via_source || b.via_source)
                && comics(&a.content_type)
                && comics(&b.content_type));
        let author_conflict = a
            .author
            .as_deref()
            .zip(b.author.as_deref())
            .is_some_and(|(left, right)| normalize_title(left) != normalize_title(right));
        let year_conflict = a
            .year
            .zip(b.year)
            .is_some_and(|(left, right)| left != right);
        same_id
            || (same_kind
                && !author_conflict
                && !year_conflict
                && !self.names.is_disjoint(&other.names))
    }

    fn merge(&mut self, other: Self) {
        self.identities.extend(other.identities);
        self.names.extend(other.names);
        let item = &mut self.result;
        let mut hit = other.result;
        let designated = designated_authority(&hit.content_type);
        if (item.via_source && !hit.via_source)
            || (hit.source == designated && item.source != designated && !hit.via_source)
        {
            std::mem::swap(item, &mut hit);
        }
        if item.catalog_seed.is_none() {
            let mut seed = item.clone();
            seed.catalog_members.clear();
            item.catalog_seed = Some(Box::new(seed));
        }
        let linked = item.same_work(&hit)
            || item.references(&hit)
            || hit.references(item)
            || item.matches_plugin(&hit)
            || hit.matches_plugin(item);
        if linked {
            item.catalog_members.append(&mut hit.catalog_members);
            if item.source != hit.source {
                let mut member = hit.catalog_seed.as_deref().unwrap_or(&hit).clone();
                member.catalog_members.clear();
                item.catalog_members.push(member);
            }
        }
        if item.title != hit.title {
            hit.localized_titles.push(ImportedTitle {
                source: Some(hit.source),
                title: hit.title,
                language: None,
                is_original: false,
            });
        }
        for name in hit.localized_titles {
            if !item.localized_titles.contains(&name) {
                item.localized_titles.push(name);
            }
        }
        for description in hit.localized_descriptions {
            if !item.localized_descriptions.contains(&description) {
                item.localized_descriptions.push(description);
            }
        }
        for source in hit.matched_sources {
            if !item.matched_sources.contains(&source) {
                item.matched_sources.push(source);
            }
        }
        item.is_explicit |= hit.is_explicit;
        if item.cover_url.is_none() {
            item.cover_url = hit.cover_url;
        }
    }
}

pub fn deduplicate(results: Vec<DiscoverResult>) -> Vec<DiscoverResult> {
    let mut groups: Vec<ResultGroup> = Vec::new();
    for result in results {
        let mut incoming = ResultGroup::new(result);
        let mut insert_at = groups.len();
        // A hit with multiple aliases can connect results from two catalogs.
        while let Some(index) = groups.iter().position(|group| group.matches(&incoming)) {
            insert_at = insert_at.min(index);
            let mut earlier = groups.remove(index);
            earlier.merge(incoming);
            incoming = earlier;
        }
        groups.insert(insert_at, incoming);
    }
    groups.into_iter().map(|group| group.result).collect()
}

/// Merge fan-out results: nhentai-upgrade pass, dedup, then sort by exact
/// query match first (GH #190, spec 004/FR-020), `AUTHORITY_ORDER` second.
pub fn merge_fan_out(results: Vec<DiscoverResult>, query: &str) -> Vec<DiscoverResult> {
    let nhentai_norms: std::collections::HashSet<String> = results
        .iter()
        .filter(|r| r.source == "nhentai")
        .map(|r| normalize_title(&r.title))
        .collect();

    let pre_dedup = if nhentai_norms.is_empty() {
        results
    } else {
        let mut consumed = std::collections::HashSet::new();
        let mut results = results;
        for r in &mut results {
            if r.source == "nhentai" || !r.is_explicit || r.content_type != content::MANGA {
                continue;
            }
            let norm = normalize_title(&r.title);
            let matched = nhentai_norms
                .iter()
                .find(|nh| norm == **nh || norm.starts_with(&format!("{nh} ")));
            let Some(matched) = matched.cloned() else {
                continue;
            };
            r.content_type = content::HENTAI.to_string();
            r.is_explicit = true;
            consumed.insert(matched);
        }
        results
            .into_iter()
            .filter(|r| !(r.source == "nhentai" && consumed.contains(&normalize_title(&r.title))))
            .collect()
    };

    let mut deduped = deduplicate(pre_dedup);
    let norm_query = normalize_title(query);
    deduped.sort_by_key(|r| {
        (
            std::cmp::Reverse(
                r.names()
                    .map(|name| relevance(&normalize_title(name), &norm_query))
                    .max()
                    .unwrap_or(0),
            ),
            AUTHORITY_ORDER
                .iter()
                .position(|a| *a == r.source)
                .unwrap_or(usize::MAX),
        )
    });
    deduped
}

/// One source plugin's raw `/search` JSON hit — same fields `match_sources` already tolerates
/// being absent, plus the richer optional ones this codebase's source plugins already return
/// (novelfull et al.) for a normal search response.
#[derive(Clone, Default, serde::Deserialize)]
pub struct SourceSearchHit {
    pub id: Option<String>,
    pub title: Option<String>,
    pub localized_title: Option<String>,
    pub content_type: Option<String>,
    pub is_explicit: Option<bool>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub localized_titles: Vec<ImportedTitle>,
    pub description: Option<String>,
    pub description_language: Option<String>,
    pub title_language: Option<String>,
    #[serde(default)]
    pub localized_descriptions: Vec<Description>,
    pub rating: Option<Rating>,
    pub cover_url: Option<String>,
    pub status: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    #[serde(default)]
    pub creators: Vec<String>,
    #[serde(default)]
    pub external_ids: Vec<(String, String)>,
    pub year: Option<i32>,
    #[serde(default, deserialize_with = "deserialize_source_tags")]
    pub tags: Option<String>,
}

fn deserialize_source_tags<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum SourceTags {
        Text(String),
        List(Vec<String>),
    }

    Option::<SourceTags>::deserialize(deserializer).map(|tags| {
        tags.map(|tags| match tags {
            SourceTags::Text(text) => text,
            SourceTags::List(tags) => tags.join(","),
        })
    })
}

impl SourceSearchHit {
    pub fn into_metadata(self, source: &str, fallback: Option<&str>) -> Payload {
        let field = crate::metadata::language::field;
        let titles = self
            .localized_titles
            .into_iter()
            .map(|mut name| {
                name.language = field(name.language.as_deref(), &name.title, fallback);
                name
            })
            .chain(self.title.into_iter().map(|title| ImportedTitle {
                language: field(self.title_language.as_deref(), &title, fallback),
                title,
                source: None,
                is_original: false,
            }))
            .chain(self.localized_title.into_iter().map(|title| ImportedTitle {
                language: field(
                    None,
                    &title,
                    fallback.or_else(|| matches!(source, "comx" | "com-x").then_some("ru")),
                ),
                title,
                source: None,
                is_original: false,
            }))
            .chain(self.aliases.into_iter().map(|title| ImportedTitle {
                language: field(None, &title, fallback),
                title,
                source: None,
                is_original: false,
            }))
            .collect();
        let descriptions = self
            .localized_descriptions
            .into_iter()
            .map(|mut value| {
                value.language = field(value.language.as_deref(), &value.text, fallback);
                value
            })
            .chain(self.description.into_iter().map(|text| Description {
                language: field(self.description_language.as_deref(), &text, fallback),
                text,
            }))
            .filter(|item| !item.text.trim().is_empty())
            .collect();
        let rating = self
            .rating
            .and_then(|rating| Rating::new(source, rating.value, rating.scale, rating.votes));
        Payload {
            titles,
            descriptions,
            rating,
        }
    }
}

/// Maps one source's search hit into a `DiscoverResult` for source-fallback (spec 036/FR-001,
/// FR-006). `content_type` is the content type being probed, not read from the hit itself — this
/// codebase's source plugins don't reliably report their own content type, and the caller already
/// knows which one it's asking about. Returns `None` for a hit missing an id or title, same
/// leniency source matching already applies.
pub fn source_hit_to_result(
    hit: SourceSearchHit,
    source_key: &str,
    content_type: &str,
) -> Option<DiscoverResult> {
    let id = hit.id.clone().filter(|s| !s.is_empty())?;
    let title = hit.title.clone().filter(|s| !s.is_empty())?;
    let payload = hit.clone().into_metadata(source_key, None);
    Some(DiscoverResult {
        mangaupdates_id: id,
        title: hit
            .localized_title
            .clone()
            .filter(|_| matches!(source_key, "comx" | "com-x"))
            .unwrap_or(title),
        localized_titles: payload.titles,
        source_content_explicit: hit.is_explicit,
        is_explicit: hit.is_explicit.unwrap_or_default(),
        description: hit.description,
        localized_descriptions: payload.descriptions,
        rating: payload.rating,
        cover_url: hit.cover_url,
        status: hit.status.unwrap_or_else(|| "unknown".to_string()),
        author: hit.author,
        creators: hit.creators.into_iter().chain(hit.artist).collect(),
        external_ids: hit.external_ids,
        year: hit.year,
        tags: hit.tags,
        content_type: hit
            .content_type
            .filter(|ct| content::CONTENT_TYPES.contains(&ct.as_str()) || ct == "one-shot")
            .unwrap_or_else(|| content_type.to_string()),
        source: source_key.to_string(),
        via_source: true,
        ..Default::default()
    })
}

pub fn title_matches(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let max_len = a.chars().count().max(b.chars().count());
    if max_len == 0 {
        return true;
    }
    levenshtein(a, b) * 5 <= max_len
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (m, n) = (a.len(), b.len());
    let mut row: Vec<usize> = (0..=n).collect();
    for i in 1..=m {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=n {
            let old = row[j];
            row[j] = if a[i - 1] == b[j - 1] {
                prev
            } else {
                1 + prev.min(row[j]).min(row[j - 1])
            };
            prev = old;
        }
    }
    row[n]
}

/// Strips a trailing parenthesised qualifier like `"Naruto (Manga)"` →
/// `"Naruto"`, used to clean up user-typed search-result titles before
/// storing them as the library title. `None` when there's nothing to strip.
pub fn strip_search_qualifier(s: &str) -> Option<String> {
    let s = s.trim();
    let open_idx = s.rfind('(')?;
    let suffix = &s[open_idx..];
    if !suffix.ends_with(')') || suffix.chars().count() < 3 || suffix.chars().count() > 20 {
        return None;
    }
    let stripped = s[..open_idx].trim_end();
    if stripped.is_empty() || stripped == s {
        None
    } else {
        Some(stripped.to_string())
    }
}

pub fn is_hentai_tag(tags: Option<&str>) -> bool {
    tags.map(|t| {
        t.split(',')
            .any(|t| t.trim().eq_ignore_ascii_case("hentai"))
    })
    .unwrap_or(false)
}

// ── in-library check ─────────────────────────────────────────────────────

pub async fn check_in_library(
    pool: &SqlitePool,
    user_id: &str,
    result: &DiscoverResult,
) -> sqlx::Result<Option<String>> {
    if !result.source.is_empty() && !result.mangaupdates_id.is_empty() {
        if let Some(id) = titles::find_owned_id_by_metadata_source(
            pool,
            user_id,
            &result.source,
            &result.mangaupdates_id,
        )
        .await?
        {
            return Ok(Some(id));
        }
    }
    if result.source == "mangaupdates" && !result.mangaupdates_id.is_empty() {
        if let Some(id) =
            titles::find_owned_id_by_mangaupdates_id(pool, user_id, &result.mangaupdates_id).await?
        {
            return Ok(Some(id));
        }
    }
    find_work(pool, Some(user_id), result).await
}

pub async fn find_work(
    pool: &SqlitePool,
    owner: Option<&str>,
    result: &DiscoverResult,
) -> sqlx::Result<Option<String>> {
    let names: std::collections::HashSet<_> = result
        .names()
        .map(normalize_title)
        .filter(|name| !name.is_empty())
        .collect();
    let rows: Vec<(String, String, Option<String>, Option<i32>, bool)> = sqlx::query_as(
        "SELECT t.id, t.title, t.author, t.year, 0 FROM titles t
         WHERE t.content_type = ? AND (? IS NULL OR EXISTS
            (SELECT 1 FROM user_titles u WHERE u.title_id = t.id AND u.user_id = ?))
         UNION ALL
         SELECT t.id, a.alias, t.author, t.year, a.is_original FROM titles t
         JOIN title_aliases a ON a.title_id = t.id
         WHERE t.content_type = ? AND (? IS NULL OR EXISTS
            (SELECT 1 FROM user_titles u WHERE u.title_id = t.id AND u.user_id = ?))",
    )
    .bind(&result.content_type)
    .bind(owner)
    .bind(owner)
    .bind(&result.content_type)
    .bind(owner)
    .bind(owner)
    .fetch_all(pool)
    .await?;
    let originals: std::collections::HashSet<_> = result
        .localized_titles
        .iter()
        .filter(|name| name.is_original)
        .map(|name| normalize_title(&name.title))
        .collect();
    let matching: std::collections::HashSet<_> = rows
        .into_iter()
        .filter_map(|(id, name, author, year, original)| {
            let name = normalize_title(&name);
            let author_match = author
                .as_deref()
                .zip(result.author.as_deref())
                .map(|(left, right)| normalize_title(left) == normalize_title(right));
            let year_match = year.zip(result.year).map(|(left, right)| left == right);
            let corroborated = author_match == Some(true)
                || (original && originals.contains(&name) && year_match == Some(true));
            (names.contains(&name)
                && author_match != Some(false)
                && year_match != Some(false)
                && (corroborated || (owner.is_some() && result.source.is_empty())))
            .then_some(id)
        })
        .collect();
    Ok((matching.len() == 1)
        .then(|| matching.into_iter().next())
        .flatten())
}

// ── cover cache (`title_meta`) ───────────────────────────────────────────

pub async fn enrich_cover(pool: &SqlitePool, result: &mut DiscoverResult) -> sqlx::Result<()> {
    let key = normalize_title(&result.title);
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT cover_local_path, cover_cdn_url FROM title_meta WHERE title_key = ?",
    )
    .bind(&key)
    .fetch_optional(pool)
    .await?;
    let Some((local_path, cdn_url)) = row else {
        return Ok(());
    };

    if local_path.is_some() {
        result.cover_url = Some(format!(
            "/api/media/meta-cover?key={}",
            urlencoding::encode(&key)
        ));
    } else if result.cover_url.is_none() {
        result.cover_url = cdn_url;
    }
    Ok(())
}

/// Seeds/refreshes the `title_meta` cover-cache row (best-effort — errors
/// swallowed, mirrors `SeedAndCacheCoverAsync`).
pub async fn seed_and_cache_cover(
    pool: &SqlitePool,
    http: &reqwest::Client,
    title: &str,
    cdn_url: &str,
    download_dir: &str,
    source: &str,
    source_id: &str,
) {
    let _: anyhow::Result<()> = async {
        let key = normalize_title(title);
        let now = ef_timestamp_now();
        sqlx::query(
            "INSERT INTO title_meta (title_key, cover_cdn_url, fetched_at, source, source_id, chapter_count) \
             VALUES (?, ?, ?, ?, ?, 0) \
             ON CONFLICT(title_key) DO UPDATE SET \
                 cover_cdn_url = COALESCE(title_meta.cover_cdn_url, excluded.cover_cdn_url), \
                 fetched_at    = excluded.fetched_at",
        )
        .bind(&key)
        .bind(cdn_url)
        .bind(&now)
        .bind(source)
        .bind(source_id)
        .execute(pool)
        .await?;

        let bytes = http
            .get(cdn_url)
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;

        let ext = cdn_url.split('?').next().unwrap_or(cdn_url).rsplit('.').next().unwrap_or("jpg").to_lowercase();
        let safe_name: String = key.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        let dir = std::path::Path::new(download_dir).join("_meta");
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(format!("{safe_name}.{ext}"));
        tokio::fs::write(&path, &bytes).await?;

        sqlx::query("UPDATE title_meta SET cover_local_path = ? WHERE title_key = ?")
            .bind(path.to_string_lossy().as_ref())
            .bind(&key)
            .execute(pool)
            .await?;
        Ok(())
    }
    .await;
}

/// Downloads a title's cover to `{download_dir}/_covers/{title_id}.{ext}`
/// and updates `titles.cover_url` to the local path (best-effort, mirrors
/// `DownloadCoverAsync`).
pub async fn download_cover(
    pool: &SqlitePool,
    http: &reqwest::Client,
    title_id: &str,
    cdn_url: &str,
    download_dir: &str,
) {
    let _: anyhow::Result<()> = async {
        let bytes = http
            .get(cdn_url)
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;

        let ext = cdn_url
            .split('?')
            .next()
            .unwrap_or(cdn_url)
            .rsplit('.')
            .next()
            .unwrap_or("jpg")
            .to_lowercase();
        let dir = std::path::Path::new(download_dir).join("_covers");
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(format!("{title_id}.{ext}"));
        tokio::fs::write(&path, &bytes).await?;

        sqlx::query("UPDATE titles SET cover_url = ? WHERE id = ?")
            .bind(path.to_string_lossy().as_ref())
            .bind(title_id)
            .execute(pool)
            .await?;
        Ok(())
    }
    .await;
}

/// Resolves a `/api/media/meta-cover?key=...` URL to its cached CDN URL —
/// port of `AddManga`'s cover-resolution step.
pub async fn resolve_meta_cover(
    pool: &SqlitePool,
    cover_url: &str,
) -> sqlx::Result<Option<String>> {
    const PREFIX: &str = "/api/media/meta-cover?key=";
    let Some(encoded) = cover_url.strip_prefix(PREFIX) else {
        return Ok(Some(cover_url.to_string()));
    };
    let key = urlencoding::decode(encoded)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| encoded.to_string());
    sqlx::query_scalar("SELECT cover_cdn_url FROM title_meta WHERE title_key = ?")
        .bind(&key)
        .fetch_optional(pool)
        .await
}

// ── source matching (ADR 0013 + ADR 0016) ───────────────────────────────

fn source_match_lock(host: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    type HostLocks = std::collections::HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>;
    static LOCKS: std::sync::LazyLock<std::sync::Mutex<HostLocks>> =
        std::sync::LazyLock::new(Default::default);

    let mut locks = LOCKS.lock().unwrap();
    if let Some(lock) = locks.get(host).and_then(std::sync::Weak::upgrade) {
        return lock;
    }
    locks.retain(|_, lock| lock.strong_count() != 0);
    let lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    locks.insert(host.to_owned(), std::sync::Arc::downgrade(&lock));
    lock
}

pub(crate) async fn cached_miss(
    pool: &SqlitePool,
    title_id: &str,
    source: &str,
    query: &str,
) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM source_match_cache WHERE title_id = ? AND source = ?
         AND query = ? AND expires_at > unixepoch())",
    )
    .bind(title_id)
    .bind(source)
    .bind(query)
    .fetch_one(pool)
    .await
    .unwrap_or(false)
}

pub(crate) async fn cache_miss(pool: &SqlitePool, title_id: &str, source: &str, query: &str) {
    let _ = sqlx::query(
        "INSERT INTO source_match_cache VALUES (?, ?, ?, unixepoch() + 86400)
         ON CONFLICT(title_id, source, query) DO UPDATE SET expires_at = excluded.expires_at",
    )
    .bind(title_id)
    .bind(source)
    .bind(query)
    .execute(pool)
    .await;
}

/// After a title is added: query `external_sources` by content_type, call
/// plugin-host `/search`, match by normalized title (or alias), create
/// `title_sources` + sync chapters. Port of `Discover.MatchSourcesAsync`.
/// Best-effort throughout — logs to `sync_log`/`sync_warnings`, never
/// propagates errors to the caller.
pub async fn match_sources(
    pool: &SqlitePool,
    http: &reqwest::Client,
    plugin_host_url: &str,
    title_id: &str,
    title_name: &str,
    content_type: &str,
    is_explicit: bool,
) {
    if title_name.trim().is_empty() || content_type.trim().is_empty() {
        return;
    }

    let include_hentai = content_type == content::MANGA && is_explicit;
    let Ok(candidate_sources) =
        sources::matching_for_content_type(pool, content_type, include_hentai).await
    else {
        return;
    };
    if candidate_sources.is_empty() {
        return;
    }

    let _guard = source_match_lock(plugin_host_url).lock_owned().await;
    let profile: Option<(Option<String>, Option<i32>)> =
        sqlx::query_as("SELECT author, year FROM titles WHERE id = ?")
            .bind(title_id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let (author, year) = profile.unwrap_or_default();
    let norm_target = normalize_title(title_name);
    let aliases = titles::list_title_aliases(pool, title_id)
        .await
        .unwrap_or_default();
    let norm_aliases: Vec<String> = aliases.iter().map(|a| normalize_title(a)).collect();
    // A source's search rejecting the title's own name outright (e.g. an
    // alternate-edition title an English source never carries — spec 033/#193)
    // must not end matching for that source when an alias might still find it:
    // try each candidate name in turn, primary title first, until one search
    // response actually contains a match.
    let mut candidate_names: Vec<&str> = std::iter::once(title_name)
        .chain(aliases.iter().map(String::as_str))
        .collect();
    let mut unique_names = std::collections::HashSet::new();
    candidate_names.retain(|name| unique_names.insert(normalize_title(name)));

    // These are discovery queries. An existing association already identifies
    // the work, even if a newly added alias finds a different search result.
    let Ok(existing_links) = titles::title_source_links(pool, title_id).await else {
        return;
    };
    'sources: for (source_key, _priority) in &candidate_sources {
        if existing_links
            .iter()
            .any(|(source, _)| source == source_key)
        {
            continue;
        }
        let mut any_nonempty_results = false;
        for candidate in &candidate_names {
            if cached_miss(pool, title_id, source_key, candidate).await {
                continue;
            }
            let search_url = format!(
                "{}/{}/search?q={}",
                plugin_host_url.trim_end_matches('/'),
                source_key,
                urlencoding::encode(candidate)
            );

            let resp = match http
                .get(&search_url)
                .timeout(std::time::Duration::from_secs(15))
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) if e.is_timeout() => {
                    // Soft failure — CF-protected source without CloakBrowser, or
                    // plugin-host unreachable. Log but no sync_warning. A
                    // network-level failure won't go away for a different query
                    // string, so don't retry it per candidate name.
                    titles::append_sync_log(
                        pool,
                        title_id,
                        &format!("Source {source_key} timed out"),
                    )
                    .await;
                    continue 'sources;
                }
                Err(e) if e.is_connect() => {
                    titles::append_sync_log(
                        pool,
                        title_id,
                        &format!("Source {source_key} unreachable"),
                    )
                    .await;
                    continue 'sources;
                }
                Err(e) => {
                    titles::append_sync_log(
                        pool,
                        title_id,
                        &format!("Error from {source_key}: {e}"),
                    )
                    .await;
                    titles::append_sync_warning(pool, title_id, source_key, &e.to_string()).await;
                    continue 'sources;
                }
            };

            if !resp.status().is_success() {
                titles::append_sync_log(
                    pool,
                    title_id,
                    &format!(
                        "Source {source_key} unavailable ({})",
                        resp.status().as_u16()
                    ),
                )
                .await;
                continue 'sources;
            }

            let results: Vec<SourceSearchHit> = match resp.json().await {
                Ok(r) => r,
                Err(e) => {
                    titles::append_sync_log(
                        pool,
                        title_id,
                        &format!("Error from {source_key}: {e}"),
                    )
                    .await;
                    titles::append_sync_warning(pool, title_id, source_key, &e.to_string()).await;
                    continue 'sources;
                }
            };
            any_nonempty_results |= !results.is_empty();
            let mut matches = results.into_iter().filter(|result| {
                if result
                    .content_type
                    .as_deref()
                    .is_some_and(|kind| kind != content_type)
                    || result
                        .year
                        .zip(year)
                        .is_some_and(|(left, right)| left != right)
                    || result.author.as_deref().zip(author.as_deref()).is_some_and(
                        |(left, right)| normalize_title(left) != normalize_title(right),
                    )
                {
                    return false;
                }
                result
                    .title
                    .iter()
                    .chain(result.aliases.iter())
                    .chain(result.localized_titles.iter().map(|name| &name.title))
                    .map(|name| normalize_title(name))
                    .any(|name| name == norm_target || norm_aliases.contains(&name))
            });
            let Some(matched) = matches.next().filter(|_| matches.next().is_none()) else {
                cache_miss(pool, title_id, source_key, candidate).await;
                continue;
            };
            let Some(source_id) = matched.id.clone().filter(|id| !id.is_empty()) else {
                continue;
            };
            let source_id = source_id.as_str();
            if let Ok(Some(other)) =
                titles::find_id_by_metadata_source(pool, source_key, source_id).await
            {
                if other != title_id {
                    continue 'sources;
                }
            }

            titles::append_sync_log(
                pool,
                title_id,
                &format!("Matched {source_key}:{source_id} — syncing chapters…"),
            )
            .await;

            if let Err(error) =
                titles::insert_title_source(pool, title_id, source_key, source_id).await
            {
                if !matches!(&error, sqlx::Error::Database(db) if db.is_unique_violation()) {
                    tracing::warn!(%title_id, %source_key, %error, "Could not link matched source");
                }
                continue 'sources;
            }

            let fallback =
                sources::metadata_language(pool, http, plugin_host_url, source_key).await;
            let payload = matched.into_metadata(source_key, fallback.as_deref());
            // Store search metadata right away. A detail endpoint may add more fields later.
            if let Err(error) =
                crate::metadata::values::save_search(pool, title_id, source_key, source_id, payload)
                    .await
            {
                tracing::warn!(%title_id, %source_key, %error, "Could not import source search metadata");
            }

            match chapters::sync_from_source(
                pool,
                http,
                plugin_host_url,
                title_id,
                content_type,
                source_key,
                source_id,
                false, // source matching pulls backlog, never "new releases" (GH #210)
            )
            .await
            {
                Ok(count) => {
                    titles::append_sync_log(
                        pool,
                        title_id,
                        &format!("Synced {count} chapter(s) from {source_key}"),
                    )
                    .await
                }
                Err(e) => {
                    titles::append_sync_log(
                        pool,
                        title_id,
                        &format!("Error syncing from {source_key}: {e}"),
                    )
                    .await;
                    titles::append_sync_warning(
                        pool,
                        title_id,
                        source_key,
                        &format!("Chapter sync failed: {e}"),
                    )
                    .await;
                }
            }
            continue 'sources;
        }

        if any_nonempty_results {
            titles::append_sync_log(
                pool,
                title_id,
                &format!("No title match on {source_key} (searched \"{title_name}\")"),
            )
            .await;
        } else {
            titles::append_sync_log(pool, title_id, &format!("No results from {source_key}")).await;
        }
    }

    if !titles::has_any_source_link(pool, title_id)
        .await
        .unwrap_or(true)
    {
        titles::append_sync_warning(
            pool,
            title_id,
            "source-matching",
            "No sources could be matched for this title. Check that the title name is correct and the plugins are reachable.",
        )
        .await;
    }
}

fn ef_timestamp_now() -> String {
    use time::macros::format_description;
    time::OffsetDateTime::now_utc()
        .format(&format_description!(
            "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:6]"
        ))
        .expect("format is a static valid pattern")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(source: &str, title: &str, content_type: &str) -> DiscoverResult {
        DiscoverResult {
            title: title.to_string(),
            content_type: content_type.to_string(),
            source: source.to_string(),
            mangaupdates_id: "id".to_string(),
            status: "unknown".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn abbreviated_words_match_below_complete_words_and_numbers_remain_exact() {
        let title = "зомбиапокалипсис и список из 100 дел";
        assert_eq!(relevance(title, "зом 100"), 1);
        assert!(relevance("зом 100", "зом 100") > relevance(title, "зом 100"));
        assert_eq!(relevance(title, "зом 10"), 0);
        assert_eq!(relevance("angel magic", "магия вернувшегося"), 0);
    }

    #[test]
    fn normalize_title_strips_punctuation_and_lowercases() {
        assert_eq!(normalize_title("Naruto: Shippuden!"), "naruto shippuden");
        assert_eq!(normalize_title("  Multiple   Spaces "), "multiple spaces");
    }

    // spec: 004/FR-005
    #[test]
    fn designated_authority_per_content_type() {
        assert_eq!(designated_authority("manhwa"), "anilist");
        assert_eq!(designated_authority("manhua"), "mangadex");
        assert_eq!(designated_authority("novel"), "novelupdates");
        assert_eq!(designated_authority("hentai"), "nhentai");
        assert_eq!(designated_authority("manga"), "mangaupdates");
        assert_eq!(designated_authority("unknown"), "mangaupdates");
    }

    #[test]
    fn cross_provider_match_requires_evidence_and_rejects_conflicts() {
        let mut reference = result("anilist", "Sky Gate", "manga");
        reference.author = Some("An Author".into());
        reference.year = Some(2020);
        reference.localized_titles.push(ImportedTitle {
            source: None,
            title: "Небесна брама".into(),
            language: Some("uk".into()),
            is_original: false,
        });
        let mut candidate = result("fixture", "Небесна брама", "manga");
        assert!(!reference.same_work(&candidate));
        candidate.author = Some("An Author".into());
        assert!(reference.same_work(&candidate));
        candidate.year = Some(2021);
        assert!(!reference.same_work(&candidate));
        candidate.year = Some(2020);
        candidate.content_type = "manhwa".into();
        assert!(!reference.same_work(&candidate));
    }

    // spec: 036/FR-001, 036/FR-006
    #[test]
    fn source_hit_to_result_maps_fields_and_marks_via_source() {
        let hit = SourceSearchHit {
            id: Some("dragon-slug".to_string()),
            title: Some("A Dragon against the Whole World".to_string()),
            description: None,
            cover_url: Some("https://novelfull.com/cover.webp".to_string()),
            status: Some("ongoing".to_string()),
            author: Some("Some Author".to_string()),
            year: None,
            ..Default::default()
        };
        let r = source_hit_to_result(hit, "novelfull", content::NOVEL).unwrap();
        assert_eq!(r.mangaupdates_id, "dragon-slug");
        assert_eq!(r.title, "A Dragon against the Whole World");
        assert_eq!(r.source, "novelfull");
        assert_eq!(r.content_type, content::NOVEL);
        assert!(r.via_source);
        assert_eq!(r.status, "ongoing");
    }

    // spec: 036/FR-001
    #[test]
    fn source_hit_to_result_rejects_missing_id_or_title() {
        let base = SourceSearchHit {
            id: None,
            title: Some("X".to_string()),
            description: None,
            cover_url: None,
            status: None,
            author: None,
            year: None,
            ..Default::default()
        };
        assert!(source_hit_to_result(base, "novelfull", content::NOVEL).is_none());
    }

    // spec: 004/FR-004
    #[test]
    fn deduplicate_designated_authority_wins() {
        let results = vec![
            result("mangaupdates", "Solo Leveling", "manhwa"),
            result("anilist", "Solo Leveling", "manhwa"),
        ];
        let deduped = deduplicate(results);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].source, "anilist");
    }

    // spec: 004/FR-004
    #[test]
    fn deduplicate_keeps_different_content_types_separate() {
        let results = vec![
            result("mangaupdates", "X", "manga"),
            result("novelupdates", "X", "novel"),
        ];
        assert_eq!(deduplicate(results).len(), 2);
    }

    #[test]
    fn merge_fan_out_orders_by_authority() {
        let results = vec![
            result("novelupdates", "A", "novel"),
            result("mangaupdates", "B", "manga"),
        ];
        let merged = merge_fan_out(results, "");
        assert_eq!(merged[0].source, "mangaupdates");
        assert_eq!(merged[1].source, "novelupdates");
    }

    #[test]
    fn royalroad_ordered_after_wuxiaworld_before_nhentai() {
        let pos = |a: &str| AUTHORITY_ORDER.iter().position(|x| *x == a).unwrap();
        assert_eq!(pos(ROYALROAD), pos("wuxiaworld") + 1);
        assert!(pos(ROYALROAD) < pos("nhentai"));
    }

    #[test]
    fn novelupdates_beats_royalroad_on_same_title() {
        let merged = merge_fan_out(
            vec![
                result(ROYALROAD, "X", "novel"),
                result("novelupdates", "X", "novel"),
            ],
            "",
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source, "novelupdates");
    }

    #[test]
    fn royalroad_sorted_after_manga_authorities() {
        let merged = merge_fan_out(
            vec![
                result(ROYALROAD, "A", "novel"),
                result("mangaupdates", "B", "manga"),
            ],
            "",
        );
        assert_eq!(merged[0].source, "mangaupdates");
        assert_eq!(merged[1].source, ROYALROAD);
    }

    // spec: 004/FR-007
    #[test]
    fn merge_fan_out_upgrades_matching_explicit_manga_to_hentai() {
        let mut nhentai = result("nhentai", "Kayanetori", "hentai");
        nhentai.is_explicit = true;
        let mut mu = result(
            "mangaupdates",
            "Kayanetori Kaya-nee Series Aizou Ban",
            "manga",
        );
        mu.is_explicit = true;
        let merged = merge_fan_out(vec![nhentai, mu], "");
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source, "mangaupdates");
        assert_eq!(merged[0].content_type, "hentai");
        assert!(merged[0].is_explicit);
    }

    // spec: 004/FR-007
    #[test]
    fn merge_fan_out_does_not_upgrade_non_explicit_result() {
        let nhentai = result("nhentai", "Berserk", "hentai");
        let mut mu = result("mangaupdates", "Berserk", "manga");
        mu.is_explicit = false;
        let merged = merge_fan_out(vec![nhentai, mu], "");
        // no upgrade → both survive as separate content_types
        assert_eq!(merged.len(), 2);
    }

    // spec: 004/FR-007
    #[test]
    fn merge_fan_out_upgrades_on_word_boundary_prefix() {
        // .NET's actual `MergeFanOut` matches exact OR word-boundary prefix
        // (`norm.StartsWith(nh + " ")`) — "Berserk dj Lightning" DOES upgrade
        // against nhentai "Berserk" under that rule, same as the source.
        let nhentai = result("nhentai", "Berserk", "hentai");
        let mut mu = result("mangaupdates", "Berserk dj Lightning", "manga");
        mu.is_explicit = true;
        let merged = merge_fan_out(vec![nhentai, mu], "");
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].content_type, "hentai");
    }

    // spec: 004/FR-020
    #[test]
    fn merge_fan_out_ranks_exact_query_match_above_a_lower_priority_authority() {
        // GH #190: NovelUpdates (higher AUTHORITY_ORDER priority) returns an
        // alternate-edition title that ISN'T what the user searched; Royal
        // Road's exact match must still rank first.
        let merged = merge_fan_out(
            vec![
                result(
                    "novelupdates",
                    "The Primal Hunter in a Ruined World",
                    "novel",
                ),
                result(ROYALROAD, "The Primal Hunter", "novel"),
            ],
            "the primal hunter",
        );
        assert_eq!(merged[0].source, ROYALROAD);
        assert_eq!(merged[1].source, "novelupdates");
    }

    // spec: 004/FR-020
    #[test]
    fn merge_fan_out_falls_back_to_authority_order_when_neither_is_exact() {
        let merged = merge_fan_out(
            vec![
                result("novelupdates", "Something Else Entirely", "novel"),
                result(ROYALROAD, "Also Not It", "novel"),
            ],
            "the primal hunter",
        );
        assert_eq!(merged[0].source, "novelupdates");
        assert_eq!(merged[1].source, ROYALROAD);
    }

    // spec: 004/FR-007
    #[test]
    fn merge_fan_out_does_not_upgrade_on_substring_without_word_boundary() {
        // "Berserker" contains "Berserk" as a prefix but with no following
        // space — must not upgrade (word-boundary required).
        let nhentai = result("nhentai", "Berserk", "hentai");
        let mut mu = result("mangaupdates", "Berserker", "manga");
        mu.is_explicit = true;
        let merged = merge_fan_out(vec![nhentai, mu], "");
        assert_eq!(merged.len(), 2);
        assert_eq!(
            merged
                .iter()
                .find(|r| r.source == "mangaupdates")
                .unwrap()
                .content_type,
            "manga"
        );
    }

    // spec: 004/FR-006
    #[test]
    fn filter_mu_scope_keeps_only_manga_and_one_shot() {
        let results = vec![
            result("mangaupdates", "A", "manga"),
            result("mangaupdates", "B", "novel"),
            result("mangaupdates", "C", "one-shot"),
        ];
        assert_eq!(filter_mu_scope(results).len(), 2);
    }

    #[test]
    fn title_matches_exact_and_fuzzy() {
        assert!(title_matches("naruto", "naruto"));
        assert!(title_matches("naruto shippuden", "naruto shippudan")); // 1 char diff, len 15*5=75>=1
        assert!(!title_matches("naruto", "bleach"));
    }

    #[test]
    fn levenshtein_basic() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("same", "same"), 0);
    }

    // spec: 004/FR-019
    #[test]
    fn strip_search_qualifier_strips_trailing_parens() {
        assert_eq!(
            strip_search_qualifier("Naruto (Manga)").as_deref(),
            Some("Naruto")
        );
        assert_eq!(strip_search_qualifier("Naruto"), None);
        assert_eq!(strip_search_qualifier("(Just Parens)"), None); // stripped would be empty
    }

    // spec: 004/FR-018
    #[test]
    fn is_hentai_tag_detects_case_insensitive() {
        assert!(is_hentai_tag(Some("Action,Hentai")));
        assert!(!is_hentai_tag(Some("Action,Adult")));
        assert!(!is_hentai_tag(None));
    }
}

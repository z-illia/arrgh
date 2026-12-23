use std::collections::{BTreeSet, HashSet};
use unicode_normalization::UnicodeNormalization;

use super::catalog_cover::Distance;
use crate::discover::{normalize_title, DiscoverResult};
use crate::metadata::language::without_markup;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Confirmed,
    Ambiguous,
    Rejected,
}

#[derive(Debug)]
pub struct Evidence {
    pub score: u8,
    pub decision: Decision,
    pub reasons: Vec<&'static str>,
    pub cover_distance: Option<Distance>,
}

fn normalized(text: &str) -> String {
    normalize_title(&text.nfkc().collect::<String>())
}

pub fn query_key(text: &str) -> String {
    normalized(text)
}

fn words(text: &str) -> HashSet<&str> {
    text.split_whitespace().collect()
}

fn overlap(left: &HashSet<&str>, right: &HashSet<&str>) -> f32 {
    let union = left.union(right).count();
    if union == 0 {
        0.0
    } else {
        left.intersection(right).count() as f32 / union as f32
    }
}

fn lexical(left: &str, right: &str) -> f32 {
    let size = left.chars().count().max(right.chars().count());
    if !(8..=180).contains(&size) || left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let token_score = overlap(&words(left), &words(right));
    let grams = |text: &str| -> HashSet<(char, char, char)> {
        let mut chars = text.chars();
        let (Some(mut a), Some(mut b)) = (chars.next(), chars.next()) else {
            return HashSet::new();
        };
        chars
            .map(|c| {
                let gram = (a, b, c);
                (a, b) = (b, c);
                gram
            })
            .collect()
    };
    let (a, b) = (grams(left), grams(right));
    if a.is_empty() || b.is_empty() {
        return token_score;
    }
    token_score.max(2.0 * a.intersection(&b).count() as f32 / (a.len() + b.len()) as f32)
}

fn normalized_names(work: &DiscoverResult) -> Vec<String> {
    work.original_title
        .as_deref()
        .into_iter()
        .chain(work.names())
        .map(normalized)
        .filter(|name| !name.is_empty())
        .take(30)
        .collect()
}

fn credit_key(value: &str) -> String {
    let clean = normalized(value.split(" (").next().unwrap_or(value));
    let mut tokens: Vec<_> = clean.split_whitespace().collect();
    tokens.sort_unstable();
    tokens.join("")
}

fn credits(work: &DiscoverResult) -> BTreeSet<String> {
    work.author
        .iter()
        .chain(&work.creators)
        .flat_map(|credit| credit.split([',', ';', '/']))
        .map(credit_key)
        .filter(|credit| credit.chars().count() >= 3)
        .collect()
}

fn summaries(work: &DiscoverResult) -> Vec<String> {
    work.description
        .iter()
        .map(String::as_str)
        .chain(
            work.localized_descriptions
                .iter()
                .map(|value| value.text.as_str()),
        )
        .map(|text| normalized(&without_markup(text)))
        .filter(|text| text.len() >= 60)
        .take(4)
        .collect()
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct EmbeddingEvidence {
    pub title: Option<f32>,
    pub synopsis: Option<f32>,
}

pub(super) const TITLE_SIMILARITY: f32 = 0.82;
pub(super) const SYNOPSIS_SIMILARITY: f32 = 0.88;

pub fn compare(
    target: &DiscoverResult,
    hit: &DiscoverResult,
    mixed_catalog: bool,
    cover_distance: Option<Distance>,
) -> Evidence {
    compare_with_embeddings(
        target,
        hit,
        mixed_catalog,
        cover_distance,
        EmbeddingEvidence::default(),
    )
}

pub(super) fn compare_with_embeddings(
    target: &DiscoverResult,
    hit: &DiscoverResult,
    mixed_catalog: bool,
    cover_distance: Option<Distance>,
    embeddings: EmbeddingEvidence,
) -> Evidence {
    let explicit = hit.is_explicit
        && !(mixed_catalog
            && !target.is_explicit
            && hit.source_content_explicit != Some(true)
            && hit.content_type != crate::content::HENTAI);
    let reject = |reason| Evidence {
        score: 0,
        decision: Decision::Rejected,
        reasons: vec![reason],
        cover_distance,
    };
    if target.is_explicit != explicit {
        return reject("content visibility differs");
    }
    if target.content_type != hit.content_type {
        return reject("edition type differs");
    }
    if target.source == hit.source && target.mangaupdates_id != hit.mangaupdates_id {
        return reject("different IDs in the same catalog");
    }
    let ids = |left: &DiscoverResult, right: &DiscoverResult| {
        left.external_ids.iter().any(|(source, id)| {
            source == &right.source && id == &right.mangaupdates_id && !id.is_empty()
        })
    };
    if (target.source == hit.source && !target.mangaupdates_id.is_empty())
        || ids(target, hit)
        || ids(hit, target)
        || target
            .external_ids
            .iter()
            .any(|id| hit.external_ids.contains(id))
    {
        return Evidence {
            score: 100,
            decision: Decision::Confirmed,
            reasons: vec!["verified external ID"],
            cover_distance,
        };
    }
    if target
        .external_ids
        .iter()
        .any(|(source, id)| source == &hit.source && id != &hit.mangaupdates_id)
        || hit
            .external_ids
            .iter()
            .any(|(source, id)| source == &target.source && id != &target.mangaupdates_id)
    {
        return reject("conflicting external ID");
    }
    if target.year.zip(hit.year).is_some_and(|(a, b)| a != b) {
        return reject("edition year differs");
    }

    let (left, right) = (normalized_names(target), normalized_names(hit));
    let original = target
        .original_title
        .as_deref()
        .into_iter()
        .chain(
            target
                .localized_titles
                .iter()
                .filter(|name| name.is_original)
                .map(|name| name.title.as_str()),
        )
        .map(normalized)
        .any(|key| key.chars().count() >= 2 && right.contains(&key));
    let exact = left.iter().any(|name| right.contains(name));
    let fuzzy = !exact
        && left
            .iter()
            .any(|a| right.iter().any(|b| lexical(a, b) >= 0.83));
    let translated = !original
        && !exact
        && !fuzzy
        && embeddings
            .title
            .is_some_and(|score| score >= TITLE_SIMILARITY);
    let credit = !credits(target).is_disjoint(&credits(hit));
    let year = target.year.is_some() && target.year == hit.year;
    let left_summaries = summaries(target);
    let right_summaries = summaries(hit);
    let lexical_synopsis = left_summaries.iter().any(|a| {
        right_summaries.iter().any(|b| {
            let (a_words, b_words) = (words(a), words(b));
            a_words.intersection(&b_words).count() >= 8 && overlap(&a_words, &b_words) >= 0.45
        })
    });
    let embedded_synopsis = !lexical_synopsis
        && embeddings
            .synopsis
            .is_some_and(|score| score >= SYNOPSIS_SIMILARITY);
    let close_cover = cover_distance.is_some_and(|d| d.full <= 12);
    let cover = close_cover || cover_distance.is_some_and(|d| d.full <= 28 && d.artwork <= 10);
    let mut reasons = vec!["compatible edition type"];
    let mut score: u8 = 8;
    for (present, weight, reason) in [
        (original, 60, "original title"),
        (!original && exact, 50, "shared title or alias"),
        (!original && fuzzy, 39, "text similarity"),
        (translated, 24, "multilingual title similarity"),
        (credit, 30, "shared credited creator"),
        (year, 17, "publication year"),
        (lexical_synopsis, 22, "synopsis overlap"),
        (embedded_synopsis, 22, "multilingual synopsis similarity"),
        (cover, 42, "visually matching cover"),
    ] {
        if present {
            score = score.saturating_add(weight);
            reasons.push(reason);
        }
    }
    let title = original || exact || fuzzy || translated;
    // Artwork can be reused for a remake or edition. No single weak signal
    // (translated wording, cover, synopsis, or publication year) is sufficient.
    let independent = if translated {
        // Semantic evidence measures relatedness. Franchise titles and
        // synopses can both be similar, so require identity evidence outside
        // the text before a translated title can contribute to confirmation.
        close_cover
            || (cover && (credit || year || lexical_synopsis || embedded_synopsis))
            || (credit && year && (lexical_synopsis || embedded_synopsis))
    } else {
        credit || cover || (lexical_synopsis || embedded_synopsis) || (original && year)
    };
    let decision = if score >= 74 && ((title && independent) || (cover && credit && year)) {
        Decision::Confirmed
    } else if score >= 28 {
        Decision::Ambiguous
    } else {
        Decision::Rejected
    };
    Evidence {
        score: score.min(99),
        decision,
        reasons,
        cover_distance,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(source: &str, title: &str) -> DiscoverResult {
        DiscoverResult {
            source: source.into(),
            mangaupdates_id: "10".into(),
            title: title.into(),
            content_type: "manhwa".into(),
            ..Default::default()
        }
    }

    #[test]
    fn embeddings_require_independent_identity_evidence() {
        let mut target = work("anilist", "Land of the Lustrous");
        let mut hit = work("comx", "宝石の国");
        let scores = EmbeddingEvidence {
            title: Some(0.99),
            synopsis: None,
        };
        let artwork = Distance {
            full: 23,
            artwork: 8,
        };
        assert_eq!(
            compare(&target, &hit, false, None).decision,
            Decision::Rejected
        );
        assert_eq!(
            compare_with_embeddings(&target, &hit, false, None, scores).decision,
            Decision::Ambiguous
        );
        assert_eq!(
            compare_with_embeddings(&target, &hit, false, Some(artwork), scores).decision,
            Decision::Ambiguous
        );
        let nearly_identical_cover = Distance {
            full: 5,
            artwork: 3,
        };
        assert_eq!(
            compare_with_embeddings(&target, &hit, false, Some(nearly_identical_cover), scores)
                .decision,
            Decision::Confirmed
        );
        target.year = Some(2012);
        hit.year = target.year;
        assert_eq!(
            compare_with_embeddings(&target, &hit, false, Some(artwork), scores).decision,
            Decision::Confirmed
        );
        hit.year = Some(2017);
        assert_eq!(
            compare_with_embeddings(&target, &hit, false, Some(artwork), scores).decision,
            Decision::Rejected
        );
    }

    #[test]
    fn different_edition_vetoes_shared_cover_and_similar_title() {
        let mut target = work("anilist", "The Regressed Mercenary Has a Plan");
        let mut hit = work("comx", "План вернувшегося наёмника");
        target.year = Some(2024);
        hit.year = Some(2020);
        let art = Distance {
            full: 0,
            artwork: 0,
        };
        assert_eq!(
            compare(&target, &hit, false, Some(art)).decision,
            Decision::Rejected
        );
        hit.year = target.year;
        hit.content_type = "novel".into();
        assert_eq!(
            compare(&target, &hit, false, Some(art)).decision,
            Decision::Rejected
        );
    }

    #[test]
    fn year_and_reordered_artist_allow_a_nonexact_title() {
        let mut target = work("anilist", "The Secret Diary of a Warrior");
        let mut hit = work("comx", "The Secret Diary of the Warrior");
        target.year = Some(2024);
        hit.year = target.year;
        target.creators = vec!["Jin-Seok Park".into()];
        hit.creators = vec!["Park Jin Seok".into()];
        assert_eq!(
            compare(&target, &hit, false, None).decision,
            Decision::Confirmed
        );
    }
}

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
    normalize_title(
        &text
            .nfkc()
            .collect::<String>()
            .replace('ё', "е")
            .replace('Ё', "Е"),
    )
}

pub fn query_key(text: &str) -> String {
    normalized(text)
}

fn native_key(text: &str) -> String {
    let normalized = normalized(text);
    if !normalized.chars().any(|ch| ('가'..='힣').contains(&ch)) {
        return normalized;
    }
    let base = text
        .trim()
        .rsplit_once(" (")
        .filter(|(_, suffix)| suffix.ends_with(')'))
        .map_or(text, |(base, _)| base);
    normalized_text_without_spaces(base)
}

fn normalized_text_without_spaces(text: &str) -> String {
    normalized(text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect()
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

// Shared concepts in translated catalog terms. Whole tokens or explicit stems
// are used so this also works with inflected titles. This is a supporting
// signal and deliberately abstains on terms outside its vocabulary.
const CONCEPTS: &[&[&str]] = &[
    &["king", "kingdom", "корол*", "цар*", "왕", "王", "rey"],
    &[
        "family",
        "household",
        "families",
        "семь*",
        "семей*",
        "родин*",
        "가족*",
        "家族",
        "familia",
    ],
    &[
        "killed",
        "death",
        "died",
        "смерт*",
        "погиб*",
        "уби*",
        "загин*",
        "죽음",
        "死亡",
        "muerte",
    ],
    &[
        "past",
        "teenage",
        "прошл*",
        "минул*",
        "과거",
        "过去",
        "pasado",
    ],
    &[
        "betray*",
        "traitor*",
        "предател*",
        "предательств*",
        "зрад*",
        "배신*",
        "背叛",
        "traici*",
    ],
    &[
        "awake*",
        "waking",
        "wake",
        "очнув*",
        "проснув*",
        "прокин*",
        "깨어*",
        "醒来",
    ],
    &[
        "return*",
        "regress*",
        "reincarnat*",
        "возвращ*",
        "вернув*",
        "перерож*",
        "поверн*",
        "회귀*",
        "귀환*",
        "重生",
        "帰還",
        "retorn*",
        "regres*",
    ],
    &[
        "mercenar*",
        "наемни*",
        "найман*",
        "용병*",
        "傭兵",
        "佣兵",
        "mercenari*",
    ],
    &[
        "plan*",
        "machination*",
        "план*",
        "замыс*",
        "задум*",
        "계획*",
        "计划",
        "計画",
        "conspir*",
        "maquina*",
    ],
    &["hero*", "геро*", "герой*", "영웅*", "英雄"],
    &[
        "level*",
        "уровн*",
        "рівн*",
        "레벨*",
        "等级",
        "rango",
        "niveau",
    ],
    &["novel*", "роман*", "소설*", "小說", "novela"],
    &[
        "extra",
        "minor",
        "незначительн*",
        "зайв*",
        "엑스트라*",
        "secundari*",
    ],
    &["character*", "персонаж*", "등장인물", "角色", "personaj*"],
    &[
        "job",
        "career",
        "работ*",
        "робот*",
        "직장*",
        "이직*",
        "trabaj*",
    ],
    &[
        "log",
        "diary",
        "journal",
        "журнал*",
        "дневник*",
        "щоденник*",
        "로그*",
        "diario",
    ],
    &["change", "resign*", "смен*", "звільнен*", "cambio", "이직*"],
    &["villain*", "злоде*", "лиході*", "악당*", "反派", "villan*"],
    &["magic*", "магич*", "магия", "магі*", "마법*", "魔法"],
    &[
        "dungeon*",
        "подземел*",
        "підземел*",
        "던전*",
        "迷宮",
        "mazmorr*",
    ],
    &["tower*", "башн*", "веж*", "탑", "塔", "torre"],
    &["sword*", "меч*", "검", "剣", "espada*"],
    &["queen*", "королев*", "королевa", "왕비*", "女王", "reina"],
    &["school*", "школ*", "학교*", "学校", "escuela"],
    &[
        "revenge",
        "vengeance",
        "месть",
        "помста",
        "복수*",
        "复仇",
        "venganza",
    ],
    &[
        "territor*",
        "estate",
        "территор*",
        "територ*",
        "владени*",
        "영지*",
    ],
    &[
        "empire",
        "imperial",
        "импер*",
        "імпер*",
        "제국*",
        "帝国",
        "imperio",
    ],
    &[
        "battle*",
        "fight*",
        "битв*",
        "сраж*",
        "битв*",
        "전투*",
        "战争",
        "batalla*",
    ],
];

fn concepts(text: &str) -> BTreeSet<usize> {
    let tokens = words(text);
    CONCEPTS
        .iter()
        .enumerate()
        .filter(|(_, variants)| {
            variants.iter().any(|variant| {
                if let Some(stem) = variant.strip_suffix('*') {
                    tokens.iter().any(|token| token.starts_with(stem))
                } else {
                    tokens.contains(variant)
                }
            })
        })
        .map(|(index, _)| index)
        .collect()
}

fn semantic(left: &str, right: &str, minimum: usize, ratio: f32) -> bool {
    let (a, b) = (concepts(left), concepts(right));
    let common = a.intersection(&b).count();
    common >= minimum && common as f32 / a.union(&b).count() as f32 >= ratio
}

fn normalized_names(work: &DiscoverResult) -> Vec<String> {
    work.names()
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

pub fn compare(
    target: &DiscoverResult,
    hit: &DiscoverResult,
    mixed_catalog: bool,
    cover_distance: Option<Distance>,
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
        .localized_titles
        .iter()
        .filter(|name| name.is_original)
        .any(|name| {
            let key = native_key(&name.title);
            key.chars().count() >= 2 && hit.names().any(|other| native_key(other) == key)
        });
    let exact = left.iter().any(|name| right.contains(name));
    let fuzzy = !exact
        && left
            .iter()
            .any(|a| right.iter().any(|b| lexical(a, b) >= 0.83));
    let translated = !exact
        && left
            .iter()
            .any(|a| right.iter().any(|b| semantic(a, b, 2, 0.6)));
    let credit = !credits(target).is_disjoint(&credits(hit));
    let year = target.year.is_some() && target.year == hit.year;
    let similarity = summaries(target).iter().any(|a| {
        summaries(hit).iter().any(|b| {
            let (a_words, b_words) = (words(a), words(b));
            (a_words.intersection(&b_words).count() >= 8 && overlap(&a_words, &b_words) >= 0.45)
                || semantic(a, b, 5, 0.61)
        })
    });
    let cover = cover_distance.is_some_and(|d| d.full <= 12 || (d.full <= 28 && d.artwork <= 10));
    let mut reasons = vec!["compatible edition type"];
    let mut score: u8 = 8;
    for (present, weight, reason) in [
        (original, 60, "original title"),
        (!original && exact, 50, "shared title or alias"),
        (!original && fuzzy, 39, "text similarity"),
        (
            !original && !fuzzy && translated,
            24,
            "translated title concepts",
        ),
        (credit, 30, "shared credited creator"),
        (year, 17, "publication year"),
        (similarity, 22, "synopsis overlap"),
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
    let independent =
        credit || cover || (similarity && (!translated || year)) || (original && year);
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
    fn translated_name_requires_independent_evidence() {
        let target = work("anilist", "The Regressed Mercenary Has a Plan");
        let hit = work("comx", "План вернувшегося наёмника");
        let text = compare(&target, &hit, false, None);
        assert_eq!(text.decision, Decision::Ambiguous);
        assert!(text.reasons.contains(&"translated title concepts"));
        let artwork = Distance {
            full: 23,
            artwork: 8,
        };
        assert_eq!(
            compare(&target, &hit, false, Some(artwork)).decision,
            Decision::Confirmed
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

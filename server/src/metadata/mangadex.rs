//! MangaDex metadata authority (ADR 0031) — manhua designated authority.
//! Port of `Services/MangaDexMetaService.cs`. Distinct from the MangaDex
//! *plugin* (chapter source, via plugin-host) — this hits `api.mangadex.org`
//! directly for search metadata and localized titles.

use serde_json::Value;

use super::values::{self, Description, Payload, Rating};
use crate::localization::ImportedTitle;

pub const DEFAULT_BASE: &str = "https://api.mangadex.org";

#[derive(Clone, Debug, PartialEq)]
pub struct MangaDexSeries {
    pub localized_titles: Vec<ImportedTitle>,
    pub source_id: String,
    pub anilist_id: Option<String>,
    pub descriptions: Vec<Description>,
    pub title: String,
    pub description: Option<String>,
    pub cover_url: Option<String>,
    pub status: String,
    pub content_type: String,
    pub author: Option<String>,
    pub year: Option<i32>,
}

pub async fn search(
    http: &reqwest::Client,
    base: &str,
    q: &str,
) -> anyhow::Result<Vec<MangaDexSeries>> {
    Ok(search_catalog(http, base, q)
        .await?
        .into_iter()
        .filter(|item| item.content_type == crate::content::MANHUA)
        .collect())
}

pub async fn search_catalog(
    http: &reqwest::Client,
    base: &str,
    q: &str,
) -> anyhow::Result<Vec<MangaDexSeries>> {
    let url = format!(
        "{base}/manga?title={}&limit=25&contentRating[]=safe&contentRating[]=suggestive&includes[]=author&order[relevance]=desc",
        urlencoding::encode(q)
    );
    let resp = http.get(&url).send().await?.error_for_status()?;
    let body = resp.text().await?;
    if body.trim().is_empty() {
        anyhow::bail!("MangaDex returned empty response");
    }
    let json: Value = serde_json::from_str(&body)?;
    Ok(json["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(map_catalog_entry)
        .collect())
}

pub async fn detail(
    http: &reqwest::Client,
    base: &str,
    id: &str,
) -> anyhow::Result<(Payload, Option<String>)> {
    let url = format!(
        "{}/manga/{}",
        base.trim_end_matches('/'),
        urlencoding::encode(id)
    );
    let json = http
        .get(url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    let attributes = &json["data"]["attributes"];
    anyhow::ensure!(
        attributes.is_object(),
        "MangaDex returned no title metadata"
    );
    let anilist_id = attributes["links"]["al"]
        .as_str()
        .filter(|id| id.parse::<u64>().is_ok());
    Ok((
        Payload {
            titles: map_localized_titles(attributes),
            descriptions: values::descriptions(&attributes["description"]),
            rating: statistics(http, base, id).await.ok().flatten(),
        },
        anilist_id.map(str::to_owned),
    ))
}

async fn statistics(
    http: &reqwest::Client,
    base: &str,
    id: &str,
) -> anyhow::Result<Option<Rating>> {
    let json = http
        .get(format!(
            "{}/statistics/manga/{}",
            base.trim_end_matches('/'),
            urlencoding::encode(id)
        ))
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    let rating = &json["statistics"][id]["rating"];
    let votes = rating["distribution"]
        .as_object()
        .map(|scores| scores.values().filter_map(Value::as_u64).sum());
    Ok(rating["average"]
        .as_f64()
        .and_then(|score| Rating::new("mangadex", score, 10.0, votes)))
}

fn map_localized_titles(attributes: &Value) -> Vec<ImportedTitle> {
    let original = attributes["originalLanguage"].as_str();
    let main = std::iter::once(&attributes["title"]);
    let alternate = attributes["altTitles"].as_array().into_iter().flatten();
    let mut original_recorded = false;
    main.chain(alternate)
        .filter_map(Value::as_object)
        .flat_map(|titles| titles.iter())
        .filter_map(|(language, title)| {
            let title = title.as_str()?.trim();
            if title.is_empty() {
                return None;
            }
            let is_original = !original_recorded && original == Some(language.as_str());
            original_recorded |= is_original;
            Some(ImportedTitle {
                source: None,
                title: title.to_owned(),
                language: Some(language.clone()),
                is_original,
            })
        })
        .collect()
}

#[cfg(test)]
fn map_entry(item: &Value) -> Option<MangaDexSeries> {
    map_catalog_entry(item).filter(|item| item.content_type == crate::content::MANHUA)
}

fn map_catalog_entry(item: &Value) -> Option<MangaDexSeries> {
    let id = item.get("id").and_then(Value::as_str)?.to_string();
    let attrs = item.get("attributes")?;

    let orig_lang = attrs.get("originalLanguage").and_then(Value::as_str);
    let content_type = map_content_type(orig_lang);

    let title_obj = attrs.get("title")?;
    let title = title_obj
        .get("en")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            title_obj.as_object().and_then(|o| {
                o.values()
                    .find_map(|v| v.as_str().filter(|s| !s.is_empty()))
                    .map(String::from)
            })
        })?;

    let description = attrs
        .get("description")
        .and_then(|d| d.get("en"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let status = map_status(attrs.get("status").and_then(Value::as_str));
    let year = attrs.get("year").and_then(Value::as_i64).map(|y| y as i32);

    let author = item
        .get("relationships")
        .and_then(Value::as_array)
        .and_then(|rels| {
            rels.iter()
                .find(|r| r.get("type").and_then(Value::as_str) == Some("author"))
                .and_then(|r| r.get("attributes"))
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str)
                .map(String::from)
        });

    Some(MangaDexSeries {
        localized_titles: map_localized_titles(attrs),
        descriptions: values::descriptions(&attrs["description"]),
        source_id: id,
        anilist_id: attrs["links"]["al"]
            .as_str()
            .filter(|id| id.parse::<u64>().is_ok())
            .map(str::to_owned),
        title,
        description,
        cover_url: None, // not resolved from search response, matches .NET
        status,
        content_type,
        author,
        year,
    })
}

pub(crate) fn map_content_type(orig_lang: Option<&str>) -> String {
    match orig_lang {
        Some("zh") | Some("zh-hk") | Some("zh-ro") => crate::content::MANHUA,
        _ => "other",
    }
    .to_string()
}

fn map_status(s: Option<&str>) -> String {
    match s.map(|s| s.to_lowercase()).as_deref() {
        Some("completed") => "complete",
        Some("ongoing") => "ongoing",
        Some("cancelled") => "cancelled",
        Some("hiatus") => "hiatus",
        _ => "unknown",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_content_type_variants() {
        assert_eq!(map_content_type(Some("zh")), "manhua");
        assert_eq!(map_content_type(Some("zh-hk")), "manhua");
        assert_eq!(map_content_type(Some("ja")), "other");
        assert_eq!(map_content_type(None), "other");
    }

    #[test]
    fn map_entry_skips_non_manhua() {
        let item = serde_json::json!({
            "id": "abc",
            "attributes": { "originalLanguage": "ja", "title": { "en": "X" } },
        });
        assert!(map_entry(&item).is_none());
    }

    #[test]
    fn map_entry_parses_manhua() {
        let item = serde_json::json!({
            "id": "abc",
            "attributes": {
                "originalLanguage": "zh",
                "title": { "en": "Chinese Comic" },
                "description": { "en": "A description" },
                "status": "ongoing",
                "year": 2021,
            },
            "relationships": [
                { "type": "author", "attributes": { "name": "Author Name" } },
            ],
        });
        let s = map_entry(&item).unwrap();
        assert_eq!(s.source_id, "abc");
        assert_eq!(s.title, "Chinese Comic");
        assert_eq!(s.content_type, "manhua");
        assert_eq!(s.description.as_deref(), Some("A description"));
        assert_eq!(s.status, "ongoing");
        assert_eq!(s.year, Some(2021));
        assert_eq!(s.author.as_deref(), Some("Author Name"));
        assert_eq!(s.cover_url, None);
    }
}

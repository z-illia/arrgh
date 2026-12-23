use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{ensure, Context};
use fastembed::{
    InitOptionsUserDefined, Pooling, TextEmbedding, TokenizerFiles, UserDefinedEmbeddingModel,
};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::discover::DiscoverResult;
use crate::metadata::language::without_markup;

use super::catalog_match::EmbeddingEvidence;

const REVISION: &str = "614241f622f53c4eeff9890bdc4f31cfecc418b3";
const WEIGHTS: &str = "onnx/model_qint8_avx512_vnni.onnx";
const DIMENSIONS: usize = 384;
const MAX_TOKENS: usize = 256;
const BATCH_SIZE: usize = 8;
const WAIT_BUDGET: Duration = Duration::from_secs(2);

pub(super) fn model_key() -> String {
    format!("intfloat/multilingual-e5-small@{REVISION}:{WEIGHTS}:mean:query:{MAX_TOKENS}:v1")
}

#[derive(Default)]
struct Worker {
    model: Option<TextEmbedding>,
    retry_at: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Embeddings {
    worker: Arc<Mutex<Worker>>,
}

pub(super) type Vectors = HashMap<String, Vec<f32>>;

#[derive(Default)]
pub(super) struct Texts {
    titles: Vec<String>,
    synopses: Vec<String>,
}

impl Texts {
    pub(super) fn for_work(work: &DiscoverResult) -> Self {
        let clean = |text: &str| {
            without_markup(text)
                .trim()
                .chars()
                .take(4096)
                .collect::<String>()
        };
        Self {
            titles: collect_unique(
                work.original_title
                    .as_deref()
                    .into_iter()
                    .chain(work.names())
                    .chain(work.display_title.as_deref())
                    .map(clean),
                30,
            ),
            synopses: collect_unique(
                work.description
                    .as_deref()
                    .into_iter()
                    .chain(
                        work.localized_descriptions
                            .iter()
                            .map(|value| value.text.as_str()),
                    )
                    .map(clean)
                    .filter(|value| value.chars().count() >= 24),
                4,
            ),
        }
    }

    pub(super) fn inputs(&self) -> impl Iterator<Item = &String> {
        self.titles.iter().chain(&self.synopses)
    }

    pub(super) fn compare(&self, other: &Self, vectors: &Vectors) -> EmbeddingEvidence {
        let best = |left: &[String], right: &[String]| {
            left.iter()
                .filter_map(|text| vectors.get(text))
                .flat_map(|a| {
                    right
                        .iter()
                        .filter_map(move |text| vectors.get(text).map(|b| cosine(a, b)))
                })
                .reduce(f32::max)
        };
        EmbeddingEvidence {
            title: best(&self.titles, &other.titles),
            synopsis: best(&self.synopses, &other.synopses),
        }
    }
}

fn collect_unique(values: impl IntoIterator<Item = String>, limit: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .take(limit)
        .collect()
}

fn cosine(left: &[f32], right: &[f32]) -> f32 {
    // FastEmbed's mean-pooled output is unit normalized.
    left.iter()
        .zip(right)
        .map(|(a, b)| a * b)
        .sum::<f32>()
        .clamp(-1.0, 1.0)
}

impl Embeddings {
    // A timeout is retryable. A missing or failed model returns deterministic
    // results while initialization cools down.
    pub(super) async fn vectors<'a>(
        &self,
        state: &crate::state::AppState,
        texts: impl Iterator<Item = &'a String>,
    ) -> Result<Vectors, ()> {
        let inputs = collect_unique(texts.cloned(), usize::MAX);
        let deadline = Instant::now() + WAIT_BUDGET;
        let db = state.db.clone();
        let http = state.http.clone();
        let database = Path::new(&state.config.database_path);
        let dir = database
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("models")
            .join("multilingual-e5-small")
            .join(REVISION);
        tokio::time::timeout(WAIT_BUDGET, async {
            let worker = self.worker.clone().lock_owned().await;
            // Keep the worker lock through inference and cache writes, even
            // if the enrichment waiter times out while a batch is running.
            tokio::spawn(async move {
                load_vectors(worker, db, http, dir, inputs, deadline)
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "Catalog embedding cache unavailable");
                        Vectors::new()
                    })
            })
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "Catalog embedding task failed");
                Vectors::new()
            })
        })
        .await
        .map_err(|_| ())
        .and_then(|vectors| (Instant::now() < deadline).then_some(vectors).ok_or(()))
    }
}

async fn load_vectors(
    mut worker: OwnedMutexGuard<Worker>,
    db: SqlitePool,
    http: reqwest::Client,
    dir: PathBuf,
    inputs: Vec<String>,
    deadline: Instant,
) -> anyhow::Result<Vectors> {
    let key = model_key();
    let mut vectors = Vectors::new();
    let mut missing = Vec::new();
    // Fetch bounded groups with a single SQLite query per group.
    for texts in inputs.chunks(100) {
        let hashes: Vec<_> = texts
            .iter()
            .map(|text| Sha256::digest(text.as_bytes()).to_vec())
            .collect();
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT text_hash, vector FROM catalog_embeddings WHERE model = ",
        );
        query.push_bind(&key).push(" AND text_hash IN (");
        {
            let mut values = query.separated(", ");
            for hash in &hashes {
                values.push_bind(hash);
            }
            values.push_unseparated(")");
        }
        let mut cached: HashMap<Vec<u8>, Vec<u8>> = query
            .build_query_as()
            .fetch_all(&db)
            .await?
            .into_iter()
            .collect();
        for (text, hash) in texts.iter().zip(hashes) {
            if let Some(vector) = cached.remove(&hash).and_then(decode_vector) {
                vectors.insert(text.clone(), vector);
            } else {
                missing.push((text.clone(), hash));
            }
        }
    }

    if missing.is_empty() || worker.retry_at.is_some_and(|until| until > Instant::now()) {
        return Ok(vectors);
    }
    if worker.model.is_none() {
        let init = async {
            fetch_model(&http, &dir).await?;
            tokio::task::spawn_blocking(move || open_model(&dir)).await?
        };
        match init.await {
            Ok(model) => {
                tracing::info!(model = %key, "Catalog embedding model ready");
                worker.model = Some(model);
            }
            Err(error) => {
                tracing::warn!(%error, model = %key, "Catalog embedding model unavailable");
                worker.retry_at = Some(Instant::now() + Duration::from_secs(300));
                return Ok(vectors);
            }
        }
    }

    for batch in missing.chunks(BATCH_SIZE) {
        if Instant::now() >= deadline {
            break;
        }
        let inputs: Vec<_> = batch
            .iter()
            .map(|(text, _)| format!("query: {text}"))
            .collect();
        let (guard, result) = tokio::task::spawn_blocking(move || {
            let result = worker
                .model
                .as_mut()
                .expect("initialized model")
                .embed(inputs, None);
            (worker, result)
        })
        .await?;
        worker = guard;
        let embeddings = match result {
            Ok(embeddings) => embeddings,
            Err(error) => {
                tracing::warn!(%error, model = %key, "Catalog embedding inference failed");
                worker.model = None;
                worker.retry_at = Some(Instant::now() + Duration::from_secs(300));
                break;
            }
        };
        let mut tx = db.begin().await?;
        for ((text, hash), vector) in batch.iter().zip(embeddings) {
            if vector.len() != DIMENSIONS || vector.iter().any(|value| !value.is_finite()) {
                continue;
            }
            let bytes: Vec<_> = vector
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect();
            sqlx::query("INSERT OR REPLACE INTO catalog_embeddings (model, text_hash, vector) VALUES (?, ?, ?)")
                .bind(&key).bind(hash).bind(bytes).execute(&mut *tx).await?;
            vectors.insert(text.clone(), vector);
        }
        tx.commit().await?;
    }
    Ok(vectors)
}

fn decode_vector(bytes: Vec<u8>) -> Option<Vec<f32>> {
    if bytes.len() != DIMENSIONS * 4 {
        return None;
    }
    let vector: Vec<_> = bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes(chunk.try_into().expect("four bytes")))
        .collect();
    vector
        .iter()
        .all(|value| value.is_finite())
        .then_some(vector)
}

async fn fetch_model(http: &reqwest::Client, dir: &Path) -> anyhow::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    for name in [
        WEIGHTS,
        "tokenizer.json",
        "config.json",
        "special_tokens_map.json",
        "tokenizer_config.json",
    ] {
        let file_name = name.rsplit('/').next().expect("model filename");
        let path = dir.join(file_name);
        if tokio::fs::try_exists(&path).await? {
            continue;
        }
        let temporary = dir.join(format!("{file_name}.{}.part", uuid::Uuid::new_v4()));
        let download = async {
            let mut response = http
                .get(format!("https://huggingface.co/intfloat/multilingual-e5-small/resolve/{REVISION}/{name}"))
                .timeout(Duration::from_secs(120))
                .send().await?.error_for_status()?;
            let expected = response.content_length();
            let mut total = 0;
            let mut file = tokio::fs::File::create(&temporary).await?;
            while let Some(chunk) = response.chunk().await? {
                total += chunk.len() as u64;
                ensure!(total <= 150 * 1024 * 1024, "model file exceeds size limit");
                file.write_all(&chunk).await?;
            }
            ensure!(total > 0 && expected.is_none_or(|length| length == total), "incomplete model download");
            file.sync_all().await?;
            drop(file);
            tokio::fs::rename(&temporary, &path).await?;
            anyhow::Ok(())
        }.await;
        if download.is_err() {
            let _ = tokio::fs::remove_file(&temporary).await;
        }
        download.with_context(|| format!("downloading {file_name}"))?;
    }
    Ok(())
}

fn open_model(dir: &Path) -> anyhow::Result<TextEmbedding> {
    let read = |name| std::fs::read(dir.join(name));
    let model = UserDefinedEmbeddingModel::new(
        read(WEIGHTS.rsplit('/').next().expect("model filename"))?,
        TokenizerFiles {
            tokenizer_file: read("tokenizer.json")?,
            config_file: read("config.json")?,
            special_tokens_map_file: read("special_tokens_map.json")?,
            tokenizer_config_file: read("tokenizer_config.json")?,
        },
    )
    .with_pooling(Pooling::Mean);
    Ok(TextEmbedding::try_new_from_user_defined(
        model,
        InitOptionsUserDefined::new()
            .with_max_length(MAX_TOKENS)
            .with_intra_threads(2)
            .with_session_config("session.intra_op.allow_spinning", "0"),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_cache_decodes_only_finite_vectors_of_the_expected_size() {
        let bytes: Vec<_> = (0..DIMENSIONS).flat_map(|_| 0.5f32.to_le_bytes()).collect();
        assert_eq!(decode_vector(bytes.clone()), Some(vec![0.5; DIMENSIONS]));
        assert!(decode_vector(bytes[..bytes.len() - 1].to_vec()).is_none());
        let bytes = (0..DIMENSIONS)
            .flat_map(|_| f32::NAN.to_le_bytes())
            .collect();
        assert!(decode_vector(bytes).is_none());
    }

    #[tokio::test]
    async fn warm_cache_uses_text_and_model_identity_without_loading_onnx() {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        let text = "Сталевий алхімік".to_owned();
        let hash = Sha256::digest(text.as_bytes()).to_vec();
        let vector = vec![1.0 / (DIMENSIONS as f32).sqrt(); DIMENSIONS];
        let bytes: Vec<_> = vector
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        for (key, value) in [
            (model_key(), bytes.clone()),
            ("previous-model".into(), vec![0; bytes.len()]),
        ] {
            sqlx::query("INSERT INTO catalog_embeddings VALUES (?, ?, ?)")
                .bind(key)
                .bind(&hash)
                .bind(value)
                .execute(&db)
                .await
                .unwrap();
        }
        let service = Embeddings::default();
        let worker = service.worker.clone().lock_owned().await;
        let cached = load_vectors(
            worker,
            db,
            reqwest::Client::new(),
            PathBuf::new(),
            vec![text.clone()],
            Instant::now() + WAIT_BUDGET,
        )
        .await
        .unwrap();
        assert_eq!(cached[&text], vector);
        assert!(service.worker.lock().await.model.is_none());
    }

    #[test]
    #[ignore = "requires predownloaded pinned model files in ARRGH_EMBEDDING_TEST_MODEL"]
    fn real_multilingual_benchmark() {
        let dir = PathBuf::from(std::env::var_os("ARRGH_EMBEDDING_TEST_MODEL").unwrap());
        let pairs: Vec<_> = [
            (
                "title",
                include_str!("../../../tests/fixtures/catalog-embedding-titles.tsv"),
            ),
            (
                "synopsis",
                include_str!("../../../tests/fixtures/catalog-embedding-synopses.tsv"),
            ),
        ]
        .into_iter()
        .flat_map(|(kind, data)| {
            data.lines()
                .filter(|line| !line.starts_with('#'))
                .map(move |line| {
                    let fields: Vec<_> = line.split('\t').collect();
                    (
                        kind,
                        fields[0],
                        fields[1] == "same",
                        fields[2],
                        fields[3],
                        fields[4],
                    )
                })
        })
        .collect();
        let started = Instant::now();
        let mut model = open_model(&dir).unwrap();
        eprintln!("model initialization: {:?}", started.elapsed());
        let inputs = collect_unique(
            pairs
                .iter()
                .flat_map(|&(_, _, _, _, a, b)| [a.to_owned(), b.to_owned()]),
            usize::MAX,
        );
        let started = Instant::now();
        let embeddings = model
            .embed(
                inputs
                    .iter()
                    .map(|text| format!("query: {text}"))
                    .collect::<Vec<_>>(),
                Some(BATCH_SIZE),
            )
            .unwrap();
        eprintln!("embedded {} texts in {:?}", inputs.len(), started.elapsed());
        let vectors: Vectors = inputs.into_iter().zip(embeddings).collect();
        let mut heldout_titles = 0;
        let mut lowest_new_synopsis_match = 1.0f32;
        let mut highest_new_synopsis_nonmatch = 0.0f32;
        for (kind, split, same, category, a, b) in pairs {
            use super::super::catalog_match::{self, Decision, TITLE_SIMILARITY};
            let score = cosine(&vectors[a], &vectors[b]);
            println!("{kind}\t{split}\t{same}\t{category}\t{score:.4}\t{a}\t{b}");
            if split == "heldout" && same {
                if kind == "title" && score >= TITLE_SIMILARITY {
                    heldout_titles += 1;
                }
            }
            if kind == "synopsis" && split != "calibration" {
                if same {
                    lowest_new_synopsis_match = lowest_new_synopsis_match.min(score);
                } else {
                    highest_new_synopsis_nonmatch = highest_new_synopsis_nonmatch.max(score);
                }
            }
            let target = DiscoverResult {
                source: "catalog".into(),
                title: a.into(),
                ..Default::default()
            };
            let hit = DiscoverResult {
                source: "provider".into(),
                title: b.into(),
                ..Default::default()
            };
            let evidence = EmbeddingEvidence {
                title: (kind == "title").then_some(score),
                synopsis: (kind == "synopsis").then_some(score),
            };
            assert_ne!(
                catalog_match::compare_with_embeddings(&target, &hit, false, None, evidence)
                    .decision,
                Decision::Confirmed,
                "semantic evidence alone for {category}"
            );
        }
        assert!(heldout_titles >= 3, "held-out translated title coverage");
        assert!(
            lowest_new_synopsis_match > highest_new_synopsis_nonmatch,
            "translated synopses should rank above unrelated synopses on the unseen examples"
        );
    }
}

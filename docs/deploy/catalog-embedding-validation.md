# Catalog embedding validation

ARRgh uses the INT8 multilingual E5 small ONNX export pinned to revision
`614241f622f53c4eeff9890bdc4f31cfecc418b3`. FastEmbed supplies mean pooling and
normalization. ARRgh compares normalized vectors with cosine similarity,
using the same E5 query prefix on both sides. [Model card and files](https://huggingface.co/intfloat/multilingual-e5-small/tree/614241f622f53c4eeff9890bdc4f31cfecc418b3)

## Candidate evidence

The fixture set contains 34 title pairs and 11 short synopsis pairs across
English, Ukrainian, Russian, Japanese, Korean, and Chinese. It includes cached
AniList and Com-X search results, published Ukrainian titles, paraphrased
synopses, and hard negatives from related works and editions. Each title split uses distinct works. The final
validation split was added after the thresholds were fixed. Ukrainian titles were
verified against Ukrainian book listings. [Fullmetal Alchemist](https://nashformat.ua/products/stalevyj-alhimik.-tom-3-941522), [Attack on Titan](https://vivat.com.ua/series/ataka-tytaniv/), [Vinland Saga](https://vivat.com.ua/product/saha-pro-vinland-tom-1/)

The title threshold is 0.82 and the synopsis threshold is 0.88. The lower title
threshold lets related results reach verification, while the synopsis
threshold favors close paraphrases. The table counts pairs that passed the
semantic evidence threshold. It measures one input pair at a time, before
ranking with alternate titles or applying identity checks.

| Input | Split | Same work, dictionary → E5 | Different work, dictionary → E5 |
|---|---|---:|---:|
| Title | Calibration | 2/5 → 3/5 | 0/5 → 3/5 |
| Title | Held out | 1/8 → 4/8 | 0/6 → 3/6 |
| Title | Final validation | 0/6 → 5/6 | 0/4 → 4/4 |
| Synopsis | Calibration | 0/2 → 1/2 | 0/2 → 0/2 |
| Synopsis | Held out | 0/3 → 0/3 | 0/1 → 0/1 |
| Synopsis | Final validation | 0/2 → 1/2 | 0/1 → 0/1 |

The old title signal correctly classified 18 of 34 pairs in isolation. The
embedding threshold correctly classified 17 of 34, with more recovered
translations and more unrelated candidates reaching verification. For example,
*Tokyo Ghoul* and *Tokyo Ghoul:re* scored about 0.94 despite being distinct
works. The matcher still checks conflicts and requires independent identity
evidence. The benchmark asserts that none of the pairs can be confirmed from
its embedding score alone. These samples are too small to estimate production
precision or recall.

## CPU and memory

Measurements from an AMD Ryzen 5 5600X, with ONNX Runtime limited to two
intra-operation threads.

| Measurement | Result |
|---|---:|
| Prior title dictionary evaluation | 13.6 µs per pair over 340,000 evaluations |
| Prior synopsis dictionary evaluation | 35.9 µs per pair over 110,000 evaluations |
| Prior isolated dictionary benchmark peak RSS | 2.1 MiB |
| E5 model initialization with files already on disk | 7.39 s |
| E5 warm inference | 351 ms for 61 unique texts, about 5.7 ms per text |
| E5 benchmark CPU, including initialization | 5.28 s user and 0.80 s system |
| E5 benchmark peak RSS, including initialization | 657 MiB |
| Persisted model and tokenizer | About 130 MiB |

The dictionary timings use optimized Rust with the prior matcher extracted from
the base revision. The embedding timings use the Rust test executable and
ONNX Runtime's native kernels. Process RSS differs from the Docker container's
working set and depends on token length, batch composition, and host memory
accounting. INT8 batch composition moved one borderline synopsis across the
score threshold between runs. SQLite cache hits avoid inference, and the catalog job waits at
most two seconds per embedding request within its existing 60-second budget.

To replay the embedding benchmark with the five pinned files available in one
directory, run the following command.

```sh
ARRGH_EMBEDDING_TEST_MODEL=/path/to/pinned/files \
  cargo test --manifest-path server/Cargo.toml --locked --lib \
    real_multilingual_benchmark -- --ignored --nocapture
```

## Connected-source replay and WebUI

A replay used full AniList and Com-X metadata from the local pre-upgrade SQLite
snapshot, with 14 same-work pairs and 10 different-work pairs. Two pairs had
cover distances from the previous catalog audit. With confirmation treated as
the positive decision, the prior matcher confirmed 2 of 14 same-work pairs
and the new matcher confirmed 3 of 14. Both confirmed 0 of 10 different-work
pairs. Most pairs lacked independent corroboration, so this replay measures
how the matcher behaves with incomplete metadata.

- *Overgeared* and *The Novel's Extra* went from ambiguous to confirmed in the
  replay. Each had a shared alias and gained corroboration from the synopsis.
- Three previously rejected translations, including *My Gyaru Wife's Secrets*
  and *Necromancer, the Ultimate Scourge!*, became reviewable candidates. They
  remained ambiguous without sufficient corroborating metadata.
- *The Regressed Mercenary Has a Plan* went from confirmed to ambiguous when
  replayed with only the broader crop-based cover match and translated title.
  The deployed WebUI still showed its existing confirmed Com-X link.
- In signed-in Discover, *Frieren: Beyond Journey's End* gained a confirmed
  AniList association in the MangaUpdates catalog with a shared alias,
  publication year, and multilingual synopsis evidence. The Frieren anthology
  gained a separate confirmed MangaUpdates association with multilingual title
  evidence, publication year, synopsis overlap, and matching artwork.
- The Com-X *Blue Lock* spin-offs and fan-color edition remained separate.
  The audit recorded multilingual title evidence and left all four candidates
  ambiguous. *Myst, Might, Mayhem* remained ambiguous on Com-X and AsuraScans.

The deployed instance downloaded 130 MiB of model files into its existing
Docker data volume. SQLite integrity passed and the initial browser pass
wrote 35 vectors at 1,536 bytes each under one model revision. A subsequent
cached *Blue Lock* candidate pass took 4–5 ms in the catalog audit, including
local scoring. The prior container used 29.4 MiB at idle. Initial WebUI
verification sampled up to 580 MiB of Docker working-set memory and 41% CPU.
The server process peaked at about 681 MiB RSS during live checks.

In Chromium, the first after-deploy verification logged 26 catalog responses
with a 7.2 ms median while background work continued. The pre-upgrade browser
run logged 13 responses with a 215 ms median. Provider availability, search
result grouping, retry timing, and cache state differed between runs. The
isolated inference benchmark above is the comparable measure of model cost.

The Docker build uses Debian Trixie for the pinned ONNX Runtime's glibc and
C++ runtime requirements. The local deployment enables `CatalogEmbeddings` in
the workspace Compose environment. The distribution default remains disabled.

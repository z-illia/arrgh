# Ukrainian manga sources

Zenko, Honey Manga, and Manga.in.ua are three separate Plugin Host bundles. Each
bundle declares `uk` for content and metadata. In **Settings → Sources**, edit
the language preferences for each source independently. Chapter queries accept
`uk` and Ukrainian BCP 47 variants such as `uk-UA`. These sources provide
Ukrainian chapters. Selecting only another language yields an empty chapter list.
The account's metadata language preference can select an available alternative
title while preserving the source's Ukrainian metadata.

The plugins provide search, metadata, and chapter lists through the same Plugin
Host routes ARRgh uses for Discover, catalog enrichment, and library updates.
Catalog embeddings use the existing server configuration. The plugins use public
responses with short-lived caches, deduplicate in-flight requests, and back off
after HTTP 429 or 503. Access denials and malformed responses surface as source
errors.

| Source | Retrieval | Reader and download support |
| --- | --- | --- |
| [Zenko](https://zenko.online/) | The website's public JSON search, title, and chapter-list API. Ukrainian, English, and original titles are available when supplied. Search follows up to three result pages. | Published chapters with an available public image list and an explicit publisher download allowance can be read and downloaded in ARRgh. |
| [Honey Manga](https://honey-manga.com.ua/) | The public quick-search, title, and paginated chapter-list APIs used by the website. Paid chapters are excluded. | Read on Honey Manga. The plugin does not expose page images because ARRgh's image endpoint also makes the chapter downloadable and the source's terms did not establish download permission. |
| [Manga.in.ua](https://manga.in.ua/) | Public catalog search and chapter-list AJAX endpoints, plus structured data and visible metadata from title pages. Search follows up to three result pages. A title can exist in the catalog without any publicly listed chapters. | Read on Manga.in.ua. Its robots policy disallows automated requests to chapter pages, so the plugin uses the title page's chapter-list endpoint only. |

The metadata reflects each site's published fields. Descriptions, contributors,
genres, publication statuses, cover URLs and alternate titles can be absent.
Chapter listing omits entries that have no usable numeric chapter number. ARRgh
groups editions or parallel translations that use the same chapter number.
See [Zenko's rules](https://zenko.online/info/zahalni-pravyla),
[Honey Manga's terms](https://honey-manga.com.ua/offer), and
[Manga.in.ua's robots policy](https://manga.in.ua/robots.txt).

## Build and install locally

From the repository root, with the locked npm dependencies installed:

```sh
node plugins/ukrainian/build.mjs
node plugins/ukrainian/plugins.test.cjs
npm test --workspace plugin-host
```

Use the Plugin Host built from this checkout so it forwards per-source language
overrides. The build writes one self-contained CommonJS bundle per source to
`plugin-host/community-bundles/`. To install in Compose, copy the three files
into the Plugin Host's `/community-bundles` volume. Use a temporary filename and
rename it to the final `.js` filename after the copy so the watcher receives the
complete file.

For the local Compose installation, apply [register.sql](register.sql) to
`/data/arrgh.db` after all three IDs appear in Plugin Host's `GET /plugins`.
For example, with host access to the database volume and the SQLite CLI:

```sh
sqlite3 /path/to/arrgh.db < plugins/ukrainian/register.sql
```

The registration uses the Compose service address `http://plugin-host:4000`.
It adds enabled source records and preserves existing records, language
overrides and priorities on subsequent runs. For an installation using a
different internal Plugin Host address, use that address in the registration.
The source entries appear under **Settings → Sources** and in the **Discover**
source selector. These locally provisioned bundles have no published index
entry or release artifact.

## Live verification

The following public examples returned metadata and chapter lists through the
plugins. Counts are snapshots of chapters exposed by each source.

| Source | Manga | Manhwa | Manhua |
| --- | --- | --- | --- |
| Zenko | *One Piece Episode A* (1) | *Into the Light, Once Again* (114) | *Number One* (4) |
| Honey Manga | *One Piece* (57) | *Solo Leveling: Ragnarok* (74) | *Here U Are* (40) |
| Manga.in.ua | *One Piece* (419) | *Omniscient Reader's Viewpoint* (275) | *Here U Are* (117) |

The local WebUI rendered Discover results for all three sources. The catalog
displayed *Ван Піс* for an existing MangaUpdates *One Piece* entry outside the
library after enrichment from Manga.in.ua. Zenko contributed the Ukrainian
alias *Всезнаючий читач* to *Omniscient Reader* while enrichment was still
pending. The *Here U Are* metadata result did not gain a confirmed Ukrainian
alias, though both source searches returned *Ти тут*. Multilingual embeddings
were enabled during these checks.

A temporary Zenko library entry discovered 114 chapters. ARRgh streamed the
first page, created an 11-page CBZ, and rendered all 11 pages in the WebUI
reader. The cached cover was served as WebP. ARRgh derives usable local image
extensions when a CDN URL has an extensionless path. The temporary library entry and its files were removed
after verification.

# ReManga source plugin

[ReManga](https://remanga.org/) is a Russian manga, manhwa, manhua, and rukomis
aggregator. The plugin is a single Plugin Host bundle that declares `ru` for
content and metadata. In **Settings → Sources**, the source's language
preferences can be edited like any other community source; chapter queries
accept `ru` and Russian BCP 47 variants such as `ru-RU`. Selecting only another
language yields an empty chapter list.

The plugin provides search, metadata, and chapter lists through the same Plugin
Host routes ARRgh uses for Discover, catalog enrichment, and library updates.
Catalog embeddings use the existing server configuration. The plugin uses public
API responses with short-lived caches, deduplicates in-flight requests, and
backs off after HTTP 429 and transient 5xx responses. Access denials and malformed responses surface
as source errors.

| Retrieval | Reader and download support |
| --- | --- |
| The website's public JSON API: catalog search, title detail, per-branch chapter lists, and chapter page lists. Search follows up to two result pages (36 unique hits); the API's pagination link drops the query term, so the plugin re-sends it on every hop. Title detail supplies the HTML description, creators, genres, cover, alternative names, and translation branches used by chapter discovery. | Free chapters with a public page list can be read and downloaded in ARRgh. Paid chapters (ticket or coin purchase) still appear in the chapter list but are refused for offline access — the plugin never bypasses the paywall. Chapters that are unpublished or delayed by the publisher are omitted until they are actually released. |

The metadata reflects the site's published fields. Descriptions, creators,
genres, ratings, publication years, and cover URLs can be absent. A title may
have several translation branches; ARRgh groups branches that reuse the same
chapter number, preferring a free chapter when a duplicate is explicitly marked paid, then preserving the branch order. Chapter numbers with commas are
normalized. See ReManga's [terms of use](https://remanga.org/info/pravila) and
[robots policy](https://remanga.org/robots.txt).

## Build and install locally

From the repository root, with the locked npm dependencies installed:

```sh
node plugins/remanga/build.mjs
node plugins/remanga/plugins.test.cjs
npm test --workspace plugin-host
```

Use the Plugin Host built from this checkout so it forwards per-source language
overrides. The build writes one self-contained CommonJS bundle to
`plugin-host/community-bundles/`. To install in Compose, copy the file into the
Plugin Host's `/community-bundles` volume. Use a temporary filename and rename
it to the final `.js` filename after the copy so the watcher receives the
complete file.

For the local Compose installation, apply [register.sql](register.sql) to
`/data/arrgh.db` after the bundle appears in Plugin Host's `GET /plugins`. The
ARRgh image does not ship the SQLite CLI. Use an SQLite client with access to
the local data volume. For example, if the stack uses the
`arrgh-local_arrgh_data` volume and `arrgh-local/plugin-host:ukrainian` image:

```sh
docker run --rm -v arrgh-local_arrgh_data:/data \
  --mount "type=bind,src=$PWD/plugins/remanga/register.sql,dst=/register.sql,readonly" \
  --entrypoint node arrgh-local/plugin-host:ukrainian -e '
    const { DatabaseSync } = require("node:sqlite")
    const db = new DatabaseSync("/data/arrgh.db")
    db.exec(require("node:fs").readFileSync("/register.sql", "utf8"))
  '
```

Registration uses the Compose service address `http://plugin-host:4000`.
It creates an enabled source when needed and preserves existing settings on
subsequent runs. It clears ReManga match misses and empty search results.
The source is available in **Settings → Sources** and **Discover**.
This locally provisioned bundle has no published index entry or release
artifact.

## Limitations

ReManga does not identify the original title or supply language codes for
title names. The plugin passes those names to ARRgh’s metadata language
detector and declares Russian as the source default.
Page URLs are accepted only from ReManga and its known image hosts.
A new upstream image host will require updating the plugin.

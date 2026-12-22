# Localized titles

Open **Settings → Account → Metadata language** to set a preferred metadata
language and the order of fallback languages. The default order is
`uk → ru → en → ja`. An explicit preference is tried before that list. If
none of the languages has a known title, ARRgh shows the library title.

The library, title pages and new chapter cards show the selected name and a
second line for the source's original-language name when it differs. Open
**Aliases** on a title page to select a title for your account or edit an
alias's language for the library. Enter a language code such as `uk` or
`en-gb`, or clear the field to leave the language unknown. The library search
includes all alias spellings, including entries with an unknown language.
Language codes are matched exactly after normalization to lowercase.
Romanized names such as MangaDex's `ja-ro` and AniList's `ja-latn` have their
own codes and can be added to the priority list.

## Import and upgrade

SQLite migration 0006 extends `title_aliases` in place and adds account
preferences and selections. Existing aliases retain their IDs and text.
Back up the SQLite database before upgrading. An older ARRgh binary may
reject a database that records migration 0006, so a binary rollback should
use the pre-upgrade backup.

Adding a title or selecting **Refresh Metadata** imports aliases from source
IDs ARRgh already knows. MangaDex provides explicit language keys for primary
and alternative titles and can supply an AniList cross-reference. AniList
provides native, English, romanized and synonym titles. Its country of origin
is used for the native language code for Japan, Korea, China and Taiwan.
MangaUpdates associated names and AniList synonyms without a known language
remain searchable. Refresh adds provider names and preserves manual aliases
and language edits. The library title, file paths, chapter progress and
existing source associations keep their existing database values. Alias-based
discovery searches for missing source associations.

Descriptions remain as stored in ARRgh! 1.5.5. The metadata language preference
applies to titles and is independent of chapter language.

### Com-X plugin contract

The public Com-X catalog has Russian display names and sometimes an English
alternative. ARRgh can import explicitly identified variants from a title
already linked to a `com-x` or `comx` plugin. The plugin can expose this optional
property in its existing `GET /:plugin/manga/:id/meta` response:

```json
{
  "localized_titles": [
    { "title": "Мой домашний герой", "language": "ru" },
    { "title": "My Home Hero", "language": "en" }
  ]
}
```

`language` may be absent or null. `is_original` is optional and defaults to
false. A plugin should set it only where it knows the original-language name.
Com-X 0.4 also works with its existing metadata response. ARRgh uses the
Russian heading and keeps the plugin's untagged alternatives searchable.
During Discover search, its `localized_title` field supplies the Russian
heading even when `title` contains an alias that matched the query.

## API

- Title details expose `display_title`, nullable `original_title`,
  `localized_titles` and `display_title_selection`. The existing `title` and
  `aliases: string[]` fields keep their roles. Library items expose the same
  localization fields and new releases add `display_title` and `original_title`.
- `GET /api/settings/metadata` reads the authenticated account's preferences.
  `PUT /api/settings/metadata` accepts
  `{"preferred_metadata_language":null,"metadata_language_priority":["uk","ru","en","ja"]}`.
- `PUT /api/titles/{id}/display-title` accepts `{"mode":"auto"}`,
  `{"mode":"canonical"}` or `{"mode":"alias","alias_id":"…"}`.
- `PATCH /api/titles/{id}/localized-titles/{alias_id}` accepts
  `{"language":"uk"}` or `{"language":null}`. Manual language edits take precedence
  over future imports from the same provider.

## Discover

Use **Search source** to choose **All**, **Metadata providers**, or an enabled
source. **All** searches metadata providers and configured source plugins in
parallel. Choosing a plugin searches its catalog directly. Source options follow
the account's explicit-content setting.

Discover ranks exact title and alias matches first, followed by phrase prefixes
and matches containing the query words. It merges equivalent results and shows
the contributing catalogs on the result card. A multiword query must match the
words in at least one known title. The preferred metadata language also applies
before adding a result to the library. Variants retain the provider's language
code when available and are saved as aliases when the title is added.

Both `GET /api/discover` and `GET /api/discover/stream` accept `source=all`
(the default), `source=metadata`, or a key such as `source=source:comx`.
`GET /api/discover/sources` lists the available source choices. The stream emits
an event per searched catalog and includes the merged results so far.

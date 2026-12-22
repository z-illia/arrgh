# Interface localization

ARRgh supports English and Ukrainian in the WebUI. Choose **Interface language**
on the sign-in page or under **Settings → Account**. Account settings are saved
on the server and apply across devices. When no preference exists, ARRgh uses
the first supported browser language, with English as the default. Before
sign-in, the browser remembers the last language used on that device.

**Preferred metadata language** continues to control which title names are
displayed. The interface language controls labels, counts, dates and messages.
Titles, source names, usernames and technical logs retain their original text.

## Adding a translation

The Svelte 5 UI reads reactive translations from JSON files under
`web-svelte/src/lib/locales`. Add semantic keys to the English dictionary and
translate the same keys in Ukrainian. `t(key, { name: value })` interpolates
named values. `plural(key, count)` chooses the plural suffix using
`Intl.PluralRules` and substitutes `{count}`. Number, date and relative-time
formatting use the interface locale. Missing translations fall back to English.

The account preference is stored in `users.interface_language` by SQLite
migration 0007. The auth API accepts `interface_language` during registration
and on `PATCH /api/auth/me`. API errors expose a stable `code` alongside the
legacy `error` message. WebUI error messages use the code and support status
fallback for older servers.

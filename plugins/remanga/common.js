const LANGUAGES = Object.freeze(['ru'])

// ReManga dir slugs can look like `<13.10.2026>naruto_` — they may contain
// dots, angle brackets and underscores, not just word characters.
const SLUG = /^[a-z0-9_<][a-z0-9._<>-]{0,127}$/i
const INTEGER = /^[1-9]\d*$/
const EMPTY = new Set(['', 'not found', 'not specified', 'не найдено', 'не указан'])

function text(value) {
  if (typeof value !== 'string') return undefined
  const trimmed = value.trim()
  return trimmed && !EMPTY.has(trimmed.toLowerCase()) ? trimmed : undefined
}

function number(value) {
  const parsed = Number(value)
  return Number.isFinite(parsed) && parsed > 0 ? parsed : undefined
}

// Decode the HTML that ReManga wraps descriptions in.
function plain(value) {
  const raw = typeof value === 'string' ? value : ''
  if (!raw) return undefined
  const decoded = raw
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<\/p>/gi, '\n\n')
    .replace(/<[^>]+>/g, '')
    .replace(/&nbsp;/gi, ' ')
    .replace(/&amp;/gi, '&')
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&quot;/gi, '"')
    .replace(/&#39;|&apos;/gi, "'")
    .replace(/\n{3,}/g, '\n\n')
    .trim()
  return decoded || undefined
}

// Shared request client. Every plugin gets its own cache and its own request spacing.
function client(name, { perHost = 250, maxCache = 128, maxPending = 24 } = {}) {
  const nextAt = new Map()
  const pending = new Map()
  const cache = new Map()

  async function waitForSlot(host) {
    const now = Date.now()
    const start = Math.max(now, nextAt.get(host) ?? 0)
    nextAt.set(host, start + perHost)
    if (start > now) await new Promise(resolve => setTimeout(resolve, start - now))
  }

  async function request(url, options = {}) {
    const key = url
    const now = Date.now()
    const hit = cache.get(key)
    if (hit && hit.expires > now) return hit.value
    const running = pending.get(key)
    if (running) return running
    if (pending.size >= maxPending) throw new Error(`${name} request queue is full`)
    const host = new URL(url).host
    const work = (async () => {
      for (let attempt = 0; ; attempt++) {
        await waitForSlot(host)
        const controller = new AbortController()
        const timer = setTimeout(() => controller.abort(), options.timeout ?? 8_000)
        let backoff
        try {
          const response = await fetch(url, {
            headers: { 'user-agent': 'ARRgh/1.0 (+https://github.com/ARRgh)', accept: 'application/json' },
            redirect: 'error',
            signal: controller.signal,
          })
          if ([429, 500, 502, 503, 504].includes(response.status) && attempt < 2) {
            const retryAfter = response.headers.get('retry-after')
            backoff = retryAfter === null ? 1_000 * (attempt + 1) : /^\d+(?:\.\d+)?$/.test(retryAfter)
              ? Number(retryAfter) * 1_000 : Date.parse(retryAfter) - Date.now()
            if (!Number.isFinite(backoff)) backoff = 1_000 * (attempt + 1)
            await response.body?.cancel()
            if (backoff > 5_000) throw new Error(`${name} requested a longer retry delay (HTTP ${response.status})`)
          } else {
            if (!response.ok) {
              await response.body?.cancel()
              throw new Error(`${name} responded with HTTP ${response.status}`)
            }
            const value = await response.json()
            if (!value || typeof value !== 'object' || Array.isArray(value)) {
              throw new Error(`Invalid ${name} response`)
            }
            options.validate?.(value)
            if (options.ttl !== 0) {
              cache.set(key, { value, expires: Date.now() + (options.ttl ?? 300_000) })
              if (cache.size > maxCache) cache.delete(cache.keys().next().value)
            }
            return value
          }
        } finally {
          clearTimeout(timer)
        }
        await new Promise(resolve => setTimeout(resolve, Math.max(0, backoff)))
      }
    })().finally(() => pending.delete(key))
    pending.set(key, work)
    return work
  }

  return request
}

function supportsRussian(languages) {
  const wanted = Array.isArray(languages) ? languages : []
  return !wanted.length || wanted.some(code => String(code).toLowerCase() === 'ru' || String(code).toLowerCase().startsWith('ru-'))
}

function status(value) {
  const valueText = text(value)?.toLowerCase()
  if (!valueText) return undefined
  if (/заверш|завершин|окончан|закончен/.test(valueText)) return 'completed'
  if (/продолжа|онгоинг|выходит/.test(valueText)) return 'ongoing'
  if (/заморож|приостанов|hiatus/.test(valueText)) return 'hiatus'
  if (/брошен|заброш|cancelled/.test(valueText)) return 'cancelled'
  return undefined
}

function contentType(value) {
  const name = text(value)
  if (name === 'Манга') return 'manga'
  if (name === 'Манхва') return 'manhwa'
  if (name === 'Маньхуа') return 'manhua'
  if (name === 'Рукомикс') return 'manga'
  return undefined
}

function metadata(hit, alternativeNames = []) {
  const title = text(hit.title)
  if (!title) return null
  const seen = new Set([title.toLowerCase()])
  const names = [{ title }]
  for (const name of alternativeNames) {
    if (seen.has(name.toLowerCase())) continue
    seen.add(name.toLowerCase())
    names.push({ title: name })
  }
  return {
    ...hit,
    title,
    aliases: names.slice(1).map(name => name.title),
    localized_titles: names,
    content_language: hit.content_language ?? 'ru',
    description_language: hit.description ? hit.description_language ?? 'ru' : undefined,
    localized_descriptions: hit.description
      ? hit.localized_descriptions ?? [{ text: hit.description, language: 'ru' }]
      : undefined,
  }
}

// ReManga joins alternative names with ' / ' inside one string.
function aliases(value) {
  const raw = text(value)
  if (!raw) return []
  return raw.split(/\s+\/\s+|[;\n]+/).map(entry => text(entry)).filter(Boolean)
}

function chapter(value) {
  const id = text(value.id)
  const chapterNumber = String(value.number ?? '').trim().replace(',', '.')
  if (!/^\d+(?:\.\d+)?$/.test(chapterNumber)) return null
  const parsed = Number(chapterNumber)
  if (!id || !Number.isFinite(parsed) || parsed < 0) return null
  return {
    id,
    number: parsed,
    ...(number(value.volume) === undefined ? {} : { volume: number(value.volume) }),
    ...(text(value.title) ? { title: text(value.title) } : {}),
    ...(text(value.url) ? { url: text(value.url) } : {}),
  }
}

function list(value) {
  return Array.isArray(value) ? value : []
}

function info(id, name, languages = LANGUAGES) {
  return {
    id, name, version: '1.0.0', default_explicit: false,
    content_types: ['manga', 'manhwa', 'manhua', 'one-shot'],
    content_languages: [...languages], metadata_languages: [...languages],
  }
}

module.exports = {
  client, aliases, chapter, contentType, info, integer: INTEGER, list, metadata, number,
  plain, slug: SLUG, status, supportsRussian, text,
}

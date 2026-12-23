const contentTypes = {
  manga: 'manga', манґа: 'manga', манга: 'manga',
  manhwa: 'manhwa', manhva: 'manhwa', манхва: 'manhwa',
  manhua: 'manhua', маньхва: 'manhua',
  ваншот: 'one-shot', мальопис: 'manga', maliopys: 'manga', manga_ua: 'manga',
  вебкомікс: 'manga', comics: 'manga', доджінші: 'manga',
}

function info(id, name) {
  return {
    id, name, version: '1.0.0', default_explicit: false,
    content_types: ['manga', 'manhwa', 'manhua', 'one-shot'],
    content_languages: ['uk'], metadata_languages: ['uk'],
  }
}

// Keep traffic bounded per source and collapse concurrent requests for the same resource.
function client(name) {
  const cache = new Map()
  const pending = new Map()
  let nextRequest = 0
  let retryAfter = 0
  let queue = Promise.resolve()

  async function request(url, options) {
    if (Date.now() < retryAfter) throw new Error(`${name} is rate limited`)
    const wait = Math.max(0, nextRequest - Date.now())
    if (wait) await new Promise(resolve => setTimeout(resolve, wait))
    nextRequest = Date.now() + 250
    const response = await fetch(url, {
      redirect: 'error',
      signal: AbortSignal.timeout(8000),
      method: options.body ? 'POST' : 'GET',
      body: options.body,
      headers: { Accept: options.html ? 'text/html' : 'application/json' },
    })
    if (response.status === 429 || response.status === 503) {
      const header = response.headers.get('retry-after')
      const seconds = header && /^\d+$/.test(header) ? Number(header) * 1000 : Date.parse(header) - Date.now()
      retryAfter = Date.now() + (Number.isFinite(seconds) ? Math.max(1000, seconds) : 30_000)
    }
    if (!response.ok) throw new Error(`${name} returned HTTP ${response.status}`)
    return options.html ? response.text() : response.json()
  }

  return function get(url, options = {}) {
    const key = JSON.stringify([String(url), String(options.body ?? ''), !!options.html])
    const cached = cache.get(key)
    if (cached && cached.expires > Date.now()) return Promise.resolve(cached.value)
    if (pending.has(key)) return pending.get(key)
    if (pending.size >= 24) return Promise.reject(new Error(`${name} request queue is full`))
    const started = Date.now()
    const operation = queue.then(() => {
      if (Date.now() - started > 8000) throw new Error(`${name} request expired in queue`)
      return request(url, options)
    }).then(value => {
      if (cache.size >= 128) cache.delete(cache.keys().next().value)
      cache.set(key, { value, expires: Date.now() + (options.ttl ?? 60_000) })
      return value
    }).finally(() => pending.delete(key))
    pending.set(key, operation)
    queue = operation.catch(() => {})
    return operation
  }
}

function list(value) {
  if (!Array.isArray(value)) throw new Error('Unexpected source list response')
  return value
}

function text(value) {
  return typeof value === 'string' ? value.trim() : ''
}

function contentType(value) {
  return contentTypes[text(value).toLowerCase()]
}

function status(value) {
  const label = text(value).toLowerCase()
  if (/finished|completed|заверш|видано/.test(label)) return 'completed'
  if (/ongoing|он[ґг]оїн|видається|триває|в процесі/.test(label)) return 'ongoing'
  if (/hiatus|призупин|заморож/.test(label)) return 'hiatus'
  if (/cancel|dropped|скасован|закинут/.test(label)) return 'cancelled'
  return undefined
}

function titleVariants(title, alternatives = []) {
  const aliases = new Set([title])
  return [{ title, language: 'uk' }, ...alternatives.filter(name => {
    if (!name.title || aliases.has(name.title)) return false
    aliases.add(name.title)
    return true
  })]
}

function aliases(value) {
  return text(value).split(/\s+\/\s+|[;\n]+/).map(title => ({ title: title.trim() }))
}

function metadata(fields, alternatives = []) {
  if (!fields.title || !fields.id) throw new Error('Source response has no title or ID')
  return {
    ...fields,
    title_language: 'uk',
    description_language: fields.description ? 'uk' : undefined,
    localized_titles: titleVariants(fields.title, alternatives),
  }
}

function sourceId(value, pattern) {
  const id = String(value ?? '')
  if (!pattern.test(id)) throw new Error('Invalid source ID')
  return id
}

const uuid = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i
const integer = /^\d+$/

function supportsUkrainian(languages = ['uk']) {
  return languages.some(code => /^uk(?:-|$)/i.test(code))
}

function number(value) {
  const normalized = String(value ?? '').trim().replace(',', '.')
  return /^\d+(?:\.\d+)?$/.test(normalized) ? Number(normalized) : undefined
}

function chapter(row) {
  const chapterNumber = number(row.number)
  if (chapterNumber === undefined || !row.id) return undefined
  return { ...row, number: chapterNumber, volume: number(row.volume), title: text(row.title) || undefined }
}

function unique(rows) {
  return [...new Map(rows.filter(Boolean).map(row => [row.id, row])).values()]
}

module.exports = {
  aliases, chapter, client, contentType, info, integer, list, metadata, number, sourceId,
  status, supportsUkrainian, text, unique, uuid,
}

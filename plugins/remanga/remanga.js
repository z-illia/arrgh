const {
  aliases, chapter, client, contentType, info, integer, list, metadata, number, plain,
  slug, status, supportsRussian, text,
} = require('./common')

const ORIGIN = 'https://remanga.org'
const API = `${ORIGIN}/api/v2`
const get = client('remanga')
const TITLE_PAGE = 20
const SEARCH_CAP = 36
const SEARCH_PAGES = 2
const CHAPTERS_PATH = '/api/v2/titles/chapters/'

function cover(value) {
  for (const candidate of [value?.high, value?.mid, value?.low]) {
    const path = text(candidate)
    if (!path) continue
    const url = imageUrl(path, ORIGIN)
    if (url) return url
  }
}

function imageUrl(value, base) {
  if (!value) return undefined
  try {
    const url = new URL(value, base)
    const knownHost = url.origin === ORIGIN || /^img[0-9]+\.reimg2?\.org$/.test(url.hostname)
    if (knownHost && url.protocol === 'https:' && !url.port && !url.username && !url.password) return url.href
  } catch {
    return undefined
  }
}

function rating(row) {
  const value = number(row.avg_rating)
  const votes = number(row.total_votes)
  if (value <= 10 && Number.isSafeInteger(votes)) return { value, scale: 10, votes }
}

function available(entry) {
  const delay = entry.delay_pub_date == null ? null : Date.parse(entry.delay_pub_date)
  return entry.is_published === true && !entry.is_forbidden && !entry.is_forbidden_by_country && !entry.meta?.is_forbidden_by_country
    && (delay === null || delay <= Date.now())
}

function resultPage(payload, url) {
  if (!Array.isArray(payload.results) || !Object.hasOwn(payload, 'next')) {
    throw new Error('Invalid ReManga result page')
  }
  nextPage(payload.next, url)
}

function nextPage(next, current) {
  if (next === null) return null
  const numeric = Number.isSafeInteger(next) && next > 0
  if (!numeric && (typeof next !== 'string' || !next.trim())) {
    throw new Error('Invalid ReManga pagination URL')
  }
  const url = numeric ? new URL(current) : new URL(next, current)
  if (numeric) url.searchParams.set('page', String(next))
  if (url.origin !== ORIGIN || url.pathname !== current.pathname || url.username || url.password) {
    throw new Error('Invalid ReManga pagination URL')
  }
  url.hash = ''
  return url
}

// creators[].type: 1 = author, 2 = artist, 3 = publisher (skip), anything else = writer.
function credited(value) {
  const authors = new Set()
  const artists = new Set()
  for (const entry of Array.isArray(value) ? value : []) {
    const name = text(entry?.name)
    if (!name) continue
    if (Number(entry?.type) === 2) artists.add(name)
    else if (Number(entry?.type) !== 3) authors.add(name)
  }
  return {
    creators: authors.size ? [...authors] : undefined,
    artist: artists.size ? [...artists].join(', ') : undefined,
  }
}

function branches(value) {
  const rows = []
  const seen = new Set()
  for (const branch of Array.isArray(value) ? value : []) {
    const id = String(branch?.id ?? '')
    if (!integer.test(id) || seen.has(id)) continue
    seen.add(id)
    rows.push(id)
  }
  return rows
}

function tags(value) {
  return (Array.isArray(value) ? value : []).map(entry => text(entry?.name)).filter(Boolean)
}

async function titleRecord(id) {
  if (typeof id !== 'string' || !slug.test(id)) throw new Error('Invalid ReManga title ID')
  const detail = await get(`${API}/titles/${encodeURIComponent(id)}/`, {
    validate(detail) {
      if (detail.is_forbidden || detail.meta?.is_forbidden_by_country) {
        throw new Error('ReManga title is restricted')
      }
      if (!text(detail.main_name) || !Array.isArray(detail.branches)
        || (detail.dir != null && !slug.test(text(detail.dir) ?? ''))) {
        throw new Error('Invalid ReManga title response')
      }
    },
  })
  const alternativeNames = [text(detail.secondary_name), ...aliases(detail.another_name)].filter(Boolean)
  const description = plain(detail.description)
  return {
    ...metadata({
      id: text(detail.dir) || id,
      title: text(detail.main_name),
      content_type: contentType(detail.type?.name),
      description: description || undefined,
      localized_descriptions: description ? [{ text: description, language: 'ru' }] : undefined,
      status: status(detail.status?.name),
      rating: rating(detail),
      year: number(detail.issue_year) || undefined,
      ...credited(detail.creators),
      tags: tags(detail.genres),
      cover_url: cover(detail.cover) ?? cover(detail.img),
    }, alternativeNames),
    branches: branches(detail.branches),
  }
}

function searchHit(row) {
  const id = text(row?.dir)
  const title = text(row?.main_name)
  if (!id || !slug.test(id) || !title || row.is_forbidden || row.is_forbidden_by_country) return null
  const alternative = text(row.secondary_name)
  return metadata({
    id,
    title,
    content_type: contentType(row.type?.name),
    rating: rating(row),
    status: status(row.status?.name),
    year: number(row.issue_year) || undefined,
    tags: tags(row.genres),
    cover_url: cover(row.cover),
  }, alternative ? [alternative] : [])
}

async function search(query) {
  if (typeof query !== 'string' || !query.trim()) return []
  const results = new Map()
  let url = new URL(`${API}/search/catalog/`)
  const visited = new Set()
  for (let page = 0; url && page < SEARCH_PAGES && results.size < SEARCH_CAP; page++) {
    // Catalog pagination links omit the filter.
    url.searchParams.set('search', query.trim())
    url.searchParams.set('count', String(TITLE_PAGE))
    url.searchParams.sort()
    if (visited.has(url.href)) throw new Error('Repeated ReManga search page')
    visited.add(url.href)
    const payload = await get(url.href, { ttl: 120_000, validate: value => resultPage(value, url) })
    for (const row of payload.results) {
      const hit = searchHit(row)
      if (hit && !results.has(hit.id)) results.set(hit.id, hit)
    }
    url = nextPage(payload.next, url)
  }
  const normalized = value => value.normalize('NFKC').trim().toLowerCase().replace(/\s+/g, ' ')
  const exact = []
  const other = []
  const wanted = normalized(query)
  for (const hit of results.values()) {
    const matches = [hit.title, ...hit.aliases].some(title => normalized(title) === wanted)
    const bucket = matches ? exact : other
    bucket.push(hit)
  }
  return [...exact, ...other].slice(0, SEARCH_CAP)
}

async function meta(id) {
  const { branches: branchIds, ...hit } = await titleRecord(id)
  return hit
}

// The chapters endpoint requires branch_id; a title may have several translation branches.
async function chaptersForBranch(title, branchId) {
  let url = new URL(CHAPTERS_PATH, ORIGIN)
  url.searchParams.set('page', '1')
  const rows = []
  const visited = new Set()
  while (url) {
    url.searchParams.set('branch_id', branchId)
    url.searchParams.set('count', String(TITLE_PAGE))
    url.searchParams.sort()
    if (visited.has(url.href) || visited.size >= 250) {
      throw new Error('ReManga chapter pagination did not finish')
    }
    visited.add(url.href)
    const payload = await get(url.href, { ttl: 120_000, validate: value => resultPage(value, url) })
    for (const entry of payload.results) {
      const id = String(entry?.id ?? '')
      if (!integer.test(id) || !available(entry)) continue
      const row = chapter({
        id,
        number: entry.chapter,
        volume: entry.tome,
        title: entry.name,
        url: `${ORIGIN}/manga/${encodeURIComponent(title)}/${id}`,
      })
      if (row) rows.push({ ...row, paid: entry.is_paid !== false })
    }
    url = nextPage(payload.next, url)
  }
  return rows
}

async function chapters(id, languages = ['ru']) {
  if (!supportsRussian(languages)) return []
  const detail = await titleRecord(id)
  // The server keys chapters by (title, number) only — dedupe across branches.
  const rows = new Map()
  for (const branchId of detail.branches) {
    for (const row of await chaptersForBranch(detail.id, branchId)) {
      const existing = rows.get(row.number)
      if (!existing || (existing.paid && !row.paid)) rows.set(row.number, row)
    }
  }
  return [...rows.values()].sort((left, right) => left.number - right.number)
    .map(({ paid, ...row }) => row)
}

// pages arrives nested ([[page], [page], ...]) — flatten to a flat list of image URLs.
async function pages(id) {
  if (!integer.test(String(id ?? ''))) throw new Error('Invalid ReManga chapter ID')
  const detail = await get(`${API}/titles/chapters/${encodeURIComponent(String(id))}/`, { ttl: 0 })
  if (detail.is_paid === true) throw new Error('ReManga does not permit offline access to paid chapters')
  if (detail.is_paid !== false || !available(detail)) {
    throw new Error('ReManga chapter is unavailable or restricted')
  }
  const entries = list(detail.pages).flat(Infinity)
  if (!entries.length) throw new Error('ReManga chapter has no accessible pages')
  const urls = entries.map(entry => imageUrl(text(entry?.link)))
  if (urls.some(url => !url)) throw new Error('ReManga chapter has an incomplete page list')
  return urls
}

module.exports = {
  info: info('remanga', 'ReManga'),
  search,
  meta,
  chapters,
  pages,
}

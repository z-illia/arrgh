const {
  aliases, chapter, client, contentType, info, list, metadata, number, status,
  supportsUkrainian, text, unique,
} = require('./common')

const site = 'https://manga.in.ua'
const get = client('Manga.in.ua')
const titlePath = /^\/mangas\/[\w-]+\/(\d+)-[^/?#]+\.html$/
const chapterPath = /^\/chapters\/\d+-[^/?#]+\.html$/

function localUrl(value, pattern) {
  if (!text(value)) return undefined
  const url = new URL(value, site)
  if (url.origin !== site || url.search || url.hash || !pattern.test(url.pathname)) return undefined
  return url
}

function cover(value) {
  return localUrl(value, /^\/uploads\//)?.href
}

function decodeHtml(value) {
  const entities = { amp: '&', quot: '"', apos: "'", lt: '<', gt: '>', nbsp: ' ', rsquo: '’' }
  return value.replace(/&(#x[\da-f]+|#\d+|[a-z]+);/gi, (match, key) => {
    if (!key.startsWith('#')) return entities[key.toLowerCase()] ?? match
    const code = key[1].toLowerCase() === 'x' ? parseInt(key.slice(2), 16) : Number(key.slice(1))
    return code <= 0x10ffff ? String.fromCodePoint(code) : match
  })
}

function parseTitle(html, url) {
  const data = [...html.matchAll(/<script\b[^>]*\btype=["']application\/ld\+json["'][^>]*>([\s\S]*?)<\/script>/gi)]
    .map(match => {
      try { return JSON.parse(match[1]) } catch { return null }
    }).find(value => value?.['@type'] === 'ComicSeries' || value?.['@type'] === 'Book')
  if (!data || !text(data.name)) throw new Error('Manga.in.ua title metadata is unavailable')
  const kind = html.match(/class="[^"]*\bmt-tag--type\b[^"]*"[^>]*>([^<]+)/)?.[1]
  const originalStatus = html.match(/<dt[^>]*>Оригінал<\/dt>\s*<dd[^>]*>([^<]+)/)?.[1]
  const description = html.match(/class="[^"]*\bmt-desc\b[^"]*"[^>]*>([\s\S]*?)<\/div>/)?.[1]
  const authors = [data.author ?? []].flat().map(person => text(person?.name ?? person)).filter(Boolean)
  const titleAliases = [data.alternateName ?? []].flat().flatMap(aliases)
  return metadata({
    id: url.pathname, url: url.href, title: data.name, content_type: contentType(kind),
    description: description ? decodeHtml(description.replace(/<br\s*\/?>/gi, '\n').replace(/<[^>]+>/g, '')).trim()
      : text(data.description) || undefined,
    cover_url: cover(data.image), author: authors.join(', ') || undefined, creators: authors,
    year: number(text(data.startDate).slice(0, 4)), status: status(originalStatus),
    tags: [data.genre ?? []].flat().filter(tag => typeof tag === 'string'),
  }, titleAliases)
}

module.exports = {
  info: { ...info('manga-in-ua', 'Manga.in.ua'), metadata_only: true },
  async search(query) {
    const results = []
    for (let page = 1; page <= 3; page++) {
      const params = new URLSearchParams({ mode: 'catalog', sort: 'pop', page: String(page), per: '24', q: query })
      const response = await get(`${site}/engine/ajax/mgsearch.php?${params}`)
      const rows = list(response.items)
      for (const row of rows) {
        const url = localUrl(row.url, titlePath)
        const type = contentType(row.type)
        if (!url || !type || !text(row.name)) continue
        results.push(metadata({
          id: url.pathname, url: url.href, title: row.name, content_type: type,
          is_explicit: row.adult === true, cover_url: cover(row.img), year: number(row.year),
        }, aliases(row.alt)))
      }
      if (page >= Number(response.pages ?? 1) || !rows.length) break
    }
    return unique(results)
  },
  async meta(id) {
    const url = localUrl(id, titlePath)
    if (!url) throw new Error('Invalid Manga.in.ua title ID')
    return parseTitle(await get(url, { html: true, ttl: 300_000 }), url)
  },
  async chapters(id, languages) {
    if (!supportsUkrainian(languages)) return []
    const url = localUrl(id, titlePath)
    if (!url) throw new Error('Invalid Manga.in.ua title ID')
    const newsId = url.pathname.match(titlePath)[1]
    const response = await get(`${site}/engine/ajax/controller.php?mod=mgchapters`, {
      body: new URLSearchParams({ news_id: newsId }),
    })
    return unique(list(response.chapters).map(row => {
      const link = localUrl(row.link, chapterPath)
      if (!link) return undefined
      return chapter({ id: link.pathname, url: link.href, number: row.num, volume: row.tom, title: row.name })
    }))
  },
}

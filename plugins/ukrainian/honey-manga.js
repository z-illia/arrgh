const {
  aliases, chapter, client, contentType, info, list, metadata, number, sourceId,
  status, supportsUkrainian, text, unique, uuid,
} = require('./common')

const site = 'https://honey-manga.com.ua'
const api = 'https://data.api.honey-manga.com.ua'
const searchApi = 'https://search.api.honey-manga.com.ua'
const get = client('Honey Manga')

function title(row) {
  const id = sourceId(row.id, uuid)
  const cover = row.posterId || row.posterUrl
  return metadata({
    id, title: text(row.title), url: `${site}/book/${id}`,
    content_type: contentType(row.type), description: text(row.description) || undefined,
    is_explicit: !!row.isAdultCover || !!row.adult && row.adult === '18+',
    cover_url: uuid.test(text(cover)) ? `https://hmvolumestorage.b-cdn.net/public-resources/${cover}` : undefined,
    author: row.authors?.join(', ') || undefined,
    creators: [...(row.authors ?? []), ...(row.artists ?? [])],
    tags: [...new Set([...(row.genres ?? []), ...(row.tags ?? [])])],
    status: status(row.titleStatus),
  }, aliases(row.alternativeTitle))
}

module.exports = {
  info: { ...info('honey-manga', 'Honey Manga'), metadata_only: true },
  async search(query) {
    const rows = list(await get(`${searchApi}/v2/manga/pattern?${new URLSearchParams({ query })}`))
    return unique(rows.filter(row => contentType(row.type)).map(title))
  },
  async meta(id) {
    return title(await get(`${api}/manga/${sourceId(id, uuid)}`, { ttl: 300_000 }))
  },
  async chapters(id, languages) {
    if (!supportsUkrainian(languages)) return []
    const project = sourceId(id, uuid)
    const results = []
    const seen = new Set()
    const pageSize = 100
    for (let page = 1; page <= 50; page++) {
      const params = new URLSearchParams({ page: String(page), pageSize: String(pageSize), sortOrder: 'DESC' })
      const response = await get(`${api}/v3/comics/${project}/chapters?${params}`)
      const rows = list(response.data)
      const total = number(response.total)
      if (total === undefined) throw new Error('Honey Manga chapter total is missing')
      for (const row of rows) {
        const id = sourceId(row.id, uuid)
        seen.add(id)
        if (row.isMonetized !== false) continue
        const main = number(row.chapterNum)
        const sub = number(row.subChapterNum)
        if (main === undefined) continue
        results.push(chapter({
          id, volume: row.volume, number: sub ? `${main}.${sub}` : main,
          title: row.title, url: `${site}/read/${id}/${project}`,
        }))
      }
      if (seen.size >= total) return unique(results)
      if (!rows.length) break
    }
    throw new Error('Honey Manga chapter listing ended before all chapters were returned')
  },
}

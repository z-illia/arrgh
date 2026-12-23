const {
  aliases, chapter, client, contentType, info, integer, list, metadata, sourceId,
  status, supportsUkrainian, text, unique, uuid,
} = require('./common')

const api = 'https://api.zenko.online'
const site = 'https://zenko.online'
const storage = 'https://storage.zenko.online'
const get = client('Zenko')

function image(key) {
  return uuid.test(text(key)) ? `${storage}/${key}` : undefined
}

function title(row) {
  const id = sourceId(row.id, integer)
  const original = text(row.originalName)
  const language = /[\p{Script=Hiragana}\p{Script=Katakana}]/u.test(original) ? 'ja'
    : /\p{Script=Hangul}/u.test(original) ? 'ko' : undefined
  const authors = row.writers?.map(person => person.name).filter(Boolean) ?? []
  const artists = row.painters?.map(person => person.name).filter(Boolean) ?? []
  return metadata({
    id, title: text(row.name), url: `${site}/titles/${id}`,
    content_type: contentType(row.category), is_explicit: Number(row.ageLimit) >= 18,
    description: text(row.description) || undefined, cover_url: image(row.coverImg),
    author: authors.join(', ') || undefined, creators: [...authors, ...artists],
    year: row.releaseYear || undefined, status: status(row.status),
    tags: [...(row.genres ?? []), ...(row.tags ?? [])].filter(tag => !tag.isSpoiler).map(tag => tag.name).filter(Boolean),
  }, [
    ...aliases(row.engName).map(name => ({ ...name, language: 'en' })),
    { title: original, language, is_original: true },
  ])
}

module.exports = {
  info: info('zenko', 'Zenko'),
  async search(query) {
    const results = []
    for (let offset = 0; offset < 36; offset += 12) {
      const params = new URLSearchParams({ query, type: 'title', offset: String(offset), limit: '12' })
      const response = await get(`${api}/search?${params}`)
      const group = response.groups?.titles
      if (!group && response.groups) break
      const entries = list(group?.data)
      results.push(...entries.map(hit => hit.title).filter(row => row && contentType(row.category)).map(title))
      if (!group.hasNextPage || !entries.length) break
    }
    return unique(results)
  },
  async meta(id) {
    const row = await get(`${api}/titles/${sourceId(id, integer)}`, { ttl: 300_000 })
    if (row.visibilityStatus !== 'VISIBLE') throw new Error('Zenko title is unavailable')
    return title(row)
  },
  async chapters(id, languages) {
    if (!supportsUkrainian(languages)) return []
    const rows = list(await get(`${api}/titles/${sourceId(id, integer)}/chapters`))
    return unique(rows.filter(isPublic).map(row => {
      const parts = text(row.name).split('@#%&;№%#&**#!@')
      const [volume, number, name] = parts.length > 1 ? parts : [undefined, parts[0]]
      return chapter({
        id: sourceId(row.id, integer), volume, number, title: name,
        url: `${site}/titles/${id}/${row.id}`,
      })
    }))
  },
  async pages(id) {
    const row = await get(`${api}/chapters/${sourceId(id, integer)}`)
    if (!isPublic(row) || row.publisher?.isPDFDisabled !== false || row.publisher.visibilityStatus !== 'VISIBLE') {
      throw new Error('Zenko chapter does not permit offline access')
    }
    const pages = list(row.pages).slice().sort((a, b) => a.order - b.order).map(page => image(page.content))
    if (!pages.length || pages.some(page => !page)) throw new Error('Zenko chapter has no complete public image set')
    return pages
  },
}

function isPublic(row) {
  return row.isPublished === true
    && (row.publicationDate == null || Number(row.publicationDate) * 1000 <= Date.now())
}

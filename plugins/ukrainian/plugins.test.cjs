const assert = require('node:assert/strict')
const { test } = require('node:test')
const { checkPlugin } = require('arrgh-plugin-sdk')
const { client } = require('./common')
const zenko = require('./zenko')
const honey = require('./honey-manga')
const manga = require('./manga-in-ua')

const project = '00048efd-11f8-4dda-b272-b6b60e82a517'
const publicChapter = '46fb0b2a-b4ad-4a5b-96de-dc0b5a1d6d5c'
const lockedChapter = '46fb0b2a-b4ad-4a5b-96de-dc0b5a1d6d5d'
const titlePath = '/mangas/drama/42-example.html'

function mockFetch(t, handler) {
  t.mock.method(globalThis, 'fetch', async (url, options) => {
    const value = await handler(new URL(url), options)
    if (value instanceof Response) return value
    return typeof value === 'string' ? new Response(value) : Response.json(value)
  })
}

test('all three bundles implement the source contract and declare Ukrainian', () => {
  for (const plugin of [zenko, honey, manga]) {
    assert.deepEqual(checkPlugin(plugin), [])
    assert.deepEqual(plugin.info.content_languages, ['uk'])
    assert.deepEqual(plugin.info.metadata_languages, ['uk'])
  }
})

test('Zenko searches another offset, maps metadata, and rejects restricted downloads', async t => {
  const row = {
    id: 42, name: 'Приклад', engName: 'Example', originalName: '예시',
    category: 'MANHVA', visibilityStatus: 'VISIBLE', coverImg: project, description: 'Опис',
    status: 'FINISHED', writers: [{ name: 'Writer' }], painters: [{ name: 'Artist' }],
    genres: [{ name: 'Фентезі' }], tags: [{ name: 'Spoiler', isSpoiler: true }],
  }
  const publicRow = { id: 71, name: '2@#%&;№%#&**#!@3.5@#%&;№%#&**#!@Назва', isPublished: true }
  const offsets = []
  mockFetch(t, url => {
    if (url.pathname === '/search') {
      offsets.push(url.searchParams.get('offset'))
      return { groups: { titles: { data: [{ title: row }], hasNextPage: offsets.length === 1 } } }
    }
    if (url.pathname === '/titles/42') return row
    if (url.pathname === '/titles/42/chapters') return [publicRow, { id: 72, isPublished: false }]
    assert.match(url.pathname, /^\/chapters\/7[13]$/)
    return {
      ...publicRow,
      publisher: { isPDFDisabled: url.pathname.endsWith('73'), visibilityStatus: 'VISIBLE' },
      pages: [{ order: 2, content: publicChapter }, { order: 1, content: project }],
    }
  })
  assert.equal((await zenko.search('Example')).length, 1)
  assert.deepEqual(offsets, ['0', '12'])
  const meta = await zenko.meta('42')
  assert.equal(meta.localized_titles[2].language, 'ko')
  assert.equal(meta.localized_titles[2].is_original, true)
  assert.deepEqual(meta.creators, ['Writer', 'Artist'])
  assert.deepEqual(meta.tags, ['Фентезі'])
  assert.equal(meta.status, 'completed')
  assert.deepEqual(await zenko.chapters('42', ['en']), [])
  const chapters = await zenko.chapters('42', ['uk-UA'])
  assert.deepEqual(chapters.map(({ number, volume, title }) => [number, volume, title]), [[3.5, 2, 'Назва']])
  assert.deepEqual(await zenko.pages('71'), [project, publicChapter].map(id => 'https://storage.zenko.online/' + id))
  await assert.rejects(zenko.pages('73'), /does not permit offline/)
})

test('Honey Manga follows chapter pagination without exposing paid chapters', async t => {
  const title = {
    id: project, title: 'Приклад', alternativeTitle: 'Example / 예시', type: 'Маньхва',
    titleStatus: 'Онґоїнґ', authors: ['Writer'], artists: ['Artist'], adult: 'NONE',
  }
  const pages = []
  mockFetch(t, url => {
    if (url.pathname === '/v2/manga/pattern') return [title]
    if (url.pathname.startsWith('/manga/')) return title
    const page = url.searchParams.get('page')
    pages.push(page)
    return {
      total: 2,
      data: [{ id: page === '1' ? publicChapter : lockedChapter, volume: 2, chapterNum: 3,
        subChapterNum: 2, isMonetized: page === '2' }],
    }
  })
  const results = await honey.search('Example')
  assert.equal(results[0].content_type, 'manhua')
  assert.equal(results[0].localized_titles.length, 3)
  assert.equal((await honey.meta(project)).author, 'Writer')
  assert.deepEqual((await honey.chapters(project)).map(row => row.number), [3.2])
  assert.deepEqual(pages, ['1', '2'])
  assert.equal(honey.pages, undefined)
})

test('Manga.in.ua parses public HTML metadata and rejects foreign title and chapter URLs', async t => {
  const searchItem = { url: titlePath, name: 'Приклад', type: 'Манґа', img: '/uploads/cover.webp' }
  mockFetch(t, (url, options) => {
    if (url.pathname.endsWith('mgsearch.php')) return { pages: 1, items: [searchItem, { ...searchItem, url: 'https://invalid.example' + titlePath }] }
    if (url.pathname === titlePath) {
      return '<script type="application/ld+json">' + JSON.stringify({
        '@type': 'ComicSeries', name: 'Приклад', alternateName: ['Example'],
        author: { name: 'Writer' }, startDate: '2005', genre: ['Пригоди'], image: '/uploads/cover.webp',
      }) + '</script><span class="mt-tag--type">Манґа</span><dt>Оригінал</dt><dd>Зараз видається</dd>'
        + '<div class="prose mt-desc">Початок &amp; кінець</div>'
    }
    assert.equal(options.method, 'POST')
    assert.equal(String(options.body), 'news_id=42')
    return { chapters: [
      { id: 1, num: '3,5', tom: '2', link: '/chapters/24-example.html' },
      { id: 2, num: '4', link: 'https://invalid.example/chapters/41-example.html' },
    ] }
  })
  assert.equal((await manga.search('Example')).length, 1)
  const meta = await manga.meta(titlePath)
  assert.equal(meta.description, 'Початок & кінець')
  assert.equal(meta.status, 'ongoing')
  assert.equal(meta.author, 'Writer')
  assert.equal(meta.year, 2005)
  assert.deepEqual((await manga.chapters(titlePath)).map(row => row.number), [3.5])
  await assert.rejects(manga.meta('https://invalid.example' + titlePath), /Invalid/)
  assert.equal(manga.pages, undefined)
})

test('client coalesces requests, keeps successes, and backs off on rate limits', async t => {
  let requests = 0
  mockFetch(t, url => {
    requests++
    return url.pathname === '/limit'
      ? new Response('', { status: 429, headers: { 'retry-after': '20' } })
      : { ok: true }
  })
  const get = client('Test')
  const url = 'https://example.test/success'
  assert.deepEqual(await Promise.all([get(url), get(url)]), [{ ok: true }, { ok: true }])
  await get(url)
  await assert.rejects(get('https://example.test/limit'), /429/)
  await assert.rejects(get('https://example.test/limit'), /rate limited/)
  assert.equal(requests, 2)
})

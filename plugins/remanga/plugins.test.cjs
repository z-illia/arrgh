const assert = require('node:assert/strict')
const { test } = require('node:test')
const { checkPlugin } = require('arrgh-plugin-sdk')
const { client } = require('./common')
const remanga = require('./remanga')

function mockFetch(t, handler) {
  t.mock.method(globalThis, 'fetch', async (url, options) => {
    const value = await handler(new URL(url), options)
    if (value instanceof Response) return value
    return typeof value === 'string' ? new Response(value) : Response.json(value)
  })
}

const ORIGIN = 'https://remanga.org'

test('the bundle implements the source contract and declares Russian', () => {
  assert.deepEqual(checkPlugin(remanga), [])
  assert.deepEqual(remanga.info.content_languages, ['ru'])
  assert.deepEqual(remanga.info.metadata_languages, ['ru'])
  assert.equal(remanga.info.default_explicit, false)
})

test('search re-appends the query across pagination and skips forbidden rows', async t => {
  const queries = []
  mockFetch(t, url => {
    assert.equal(url.origin, ORIGIN)
    assert.equal(url.pathname, '/api/v2/search/catalog/')
    queries.push(url.searchParams.get('search'))
    if (url.searchParams.get('page') !== '2') {
      return {
        next: `${ORIGIN}/api/v2/search/catalog/?count=20&page=2`,
        results: [
          {
            dir: 'alpha-search', main_name: 'Альфа', secondary_name: 'Alpha',
            type: { id: 2, name: 'Манхва' }, status: { id: 2, name: 'Онгоинг' },
            translate_status: { id: 1, name: 'Завершено' },
            cover: { low: '/media/low.jpg', mid: '/media/mid.jpg', high: '/media/high.jpg' },
            issue_year: 2021, avg_rating: 9.2, total_votes: 50,
            genres: [{ id: 1, name: 'Драма' }], is_forbidden: false,
          },
          {
            dir: 'beta-search', main_name: 'Бета', type: { id: 1, name: 'Манга' },
            cover: { low: '/media/beta.jpg' }, avg_rating: 0, total_votes: 0,
            status: { id: 3, name: 'Заморожено' }, genres: [], is_forbidden: false,
          },
          { dir: 'gamma-search', main_name: 'Гамма', is_forbidden: true, cover: {} },
        ],
      }
    }
    return {
      next: null,
      results: [
        { dir: 'delta-search', main_name: 'Дельта', type: { id: 3, name: 'Маньхуа' }, cover: { mid: '/media/delta.jpg' }, is_forbidden: false },
      ],
    }
  })
  const results = await remanga.search('Пример')
  // ReManga's `next` link drops the query term; every hop must re-send it.
  assert.deepEqual(queries, ['Пример', 'Пример'])
  assert.equal(results.length, 3)
  const [alpha, beta, delta] = results
  assert.equal(alpha.id, 'alpha-search')
  assert.equal(alpha.content_type, 'manhwa')
  assert.equal(alpha.status, 'ongoing')
  assert.deepEqual(alpha.rating, { value: 9.2, scale: 10, votes: 50 })
  assert.deepEqual(alpha.localized_titles.map(entry => entry.title), ['Альфа', 'Alpha'])
  assert.equal(alpha.cover_url, `${ORIGIN}/media/high.jpg`)
  assert.equal(beta.rating, undefined)
  assert.equal(beta.status, 'hiatus')
  assert.equal(beta.cover_url, `${ORIGIN}/media/beta.jpg`)
  assert.equal(delta.content_type, 'manhua')
  assert.equal(delta.cover_url, `${ORIGIN}/media/delta.jpg`)
})

test('meta maps detail fields and chapters gate on language, dedupe, and filtering', async t => {
  const future = new Date(Date.now() + 86_400_000).toISOString()
  const past = new Date(Date.now() - 86_400_000).toISOString()
  const branchPages = { 11: 1, 12: 1 }
  mockFetch(t, url => {
    if (url.pathname === '/api/v2/titles/example-title/') {
      return {
        dir: 'example-title', main_name: 'Пример', secondary_name: 'Example', another_name: 'Example / Приклад',
        avg_rating: '9.0', total_votes: 10,
        description: '<p>Описание &amp; details<br>вторая строка</p>',
        type: { id: 1, name: 'Манга' }, status: { id: 2, name: 'Онгоинг' },
        translate_status: { id: 2, name: 'Продолжается выход' }, issue_year: 2020,
        creators: [
          { name: 'Writer', type: 1 }, { name: 'Artist', type: 2 },
          { name: 'Publisher Co', type: 3 }, { name: 'Editor', type: 7 },
        ],
        genres: [{ id: 1, name: 'Боевики' }, { id: 2, name: 'Фэнтези' }],
        cover: { low: '/media/low.jpg', mid: '/media/mid.jpg', high: '/media/high.jpg' },
        branches: [{ id: 11 }, { id: 12 }, { id: 11 }],
      }
    }
    assert.equal(url.pathname, '/api/v2/titles/chapters/')
    const branch = url.searchParams.get('branch_id')
    const page = Number(url.searchParams.get('page'))
    assert.ok(branch === '11' || branch === '12', `unexpected branch_id ${branch}`)
    if (branch === '11') {
      branchPages[11] = page
      return page === 1
        ? {
            next: 2,
            results: [
              { id: 10, chapter: '1', name: '', is_published: true },
              { id: 11, chapter: '2', tome: 1, name: 'Название', is_published: true, is_paid: true },
            ],
          }
        : {
            next: null,
            results: [
              { id: 12, chapter: '2.5', is_published: false },
              { id: 13, chapter: '3', is_published: true, delay_pub_date: future },
              { id: 14, chapter: '2.75', is_published: true, delay_pub_date: past },
            ],
          }
    }
    assert.equal(branch, '12')
    return {
      next: null,
      results: [
        { id: 20, chapter: '2,0', tome: 1, name: 'Название', is_published: true, is_paid: false },
        { id: 21, chapter: '5', is_published: true },
      ],
    }
  })
  const meta = await remanga.meta('example-title')
  assert.equal(meta.id, 'example-title')
  assert.equal(meta.title, 'Пример')
  assert.deepEqual(meta.localized_titles.map(entry => entry.title), ['Пример', 'Example', 'Приклад'])
  assert.equal(meta.description, 'Описание & details\nвторая строка')
  assert.equal(meta.description_language, 'ru')
  assert.deepEqual(meta.rating, { value: 9, scale: 10, votes: 10 })
  assert.equal(meta.localized_titles[1].language, undefined)
  assert.equal(meta.content_type, 'manga')
  assert.equal(meta.status, 'ongoing')
  assert.equal(meta.year, 2020)
  assert.deepEqual(meta.creators, ['Writer', 'Editor'])
  assert.equal(meta.artist, 'Artist')
  assert.deepEqual(meta.tags, ['Боевики', 'Фэнтези'])
  assert.equal(meta.cover_url, `${ORIGIN}/media/high.jpg`)
  assert.equal(meta.branches, undefined)
  // Only Russian chapter queries are served; anything else yields an empty list.
  assert.deepEqual(await remanga.chapters('example-title', ['en']), [])
  const chapters = await remanga.chapters('example-title', ['ru-RU'])
  assert.deepEqual(chapters.map(({ id, number }) => [id, number]), [['10', 1], ['20', 2], ['14', 2.75], ['21', 5]])
  assert.equal(chapters[1].volume, 1)
  assert.equal(chapters[1].title, 'Название')
  assert.equal(chapters[0].url, `${ORIGIN}/manga/example-title/10`)
  assert.deepEqual(branchPages, { 11: 2, 12: 1 })
})

test('pages flatten nested lists and refuse paid or empty chapters', async t => {
  mockFetch(t, url => {
    assert.equal(url.origin, ORIGIN)
    // The chapter-detail URL ends with a trailing slash: /api/v2/titles/chapters/<id>/
    const id = url.pathname.match(/\/chapters\/(\d+)\/?$/)?.[1]
    if (id === '101') {
      return {
        is_paid: false, is_published: true,
        pages: [
          [{ id: 1, link: 'https://img3.reimg2.org/1.jpg', height: 100, width: 50 }],
          [{ id: 2, link: 'https://img3.reimg2.org/2.jpg' }],

        ],
      }
    }
    if (id === '102') return { is_paid: true, purchase_type: 'coin', pages: [] }
    if (id === '103') return { is_paid: false, is_published: true, pages: [] }
    if (id === '106') return { is_paid: false, is_published: true, pages: [{ link: 'https://other.example/cover.jpg' }] }
    if (id === '104') return { is_paid: false, is_published: false, pages: [{ link: 'https://img3.reimg2.org/1.jpg' }] }
    return { is_paid: false, is_published: true, pages: [{ link: 'https://img3.reimg2.org/1.jpg' }, { link: '/relative' }] }
  })
  assert.deepEqual(await remanga.pages('101'), ['https://img3.reimg2.org/1.jpg', 'https://img3.reimg2.org/2.jpg'])
  await assert.rejects(remanga.pages('102'), /does not permit offline access to paid chapters/)
  await assert.rejects(remanga.pages('103'), /no accessible pages/)
  await assert.rejects(remanga.pages('104'), /unavailable or restricted/)
  await assert.rejects(remanga.pages('105'), /incomplete page list/)
  await assert.rejects(remanga.pages('106'), /incomplete page list/)
  await assert.rejects(remanga.pages('not-a-number'), /Invalid ReManga chapter ID/)
})

test('client coalesces identical requests and backs off on rate limits', async t => {
  let requests = 0
  mockFetch(t, url => {
    requests++
    return url.pathname === '/limited'
      ? new Response('', { status: 429, headers: { 'retry-after': '0.05' } })
      : { ok: true }
  })
  const get = client('Test')
  const url = 'https://example.test/success'
  assert.deepEqual(await Promise.all([get(url), get(url)]), [{ ok: true }, { ok: true }])
  assert.equal(requests, 1)
  assert.deepEqual(await get(url), { ok: true })
  assert.equal(requests, 1, 'cached response must not re-hit the network')
  await assert.rejects(get('https://example.test/limited'), /HTTP 429/)
  assert.equal(requests, 4)
})

test('search caps unique results, handles empty results, and rejects foreign pagination', async t => {
  let calls = 0
  mockFetch(t, url => {
    calls++
    const query = url.searchParams.get('search')
    if (query === 'empty') return { next: null, results: [] }
    if (query === 'foreign') return { next: 'https://other.example/api/v2/search/catalog/', results: [] }
    const page = Number(url.searchParams.get('page') ?? 1)
    return {
      next: `/api/v2/search/catalog/?page=${page + 1}`,
      results: [null, {}, ...Array.from({ length: 20 }, (_, i) => ({
        dir: `valid-${i + (page - 1) * 19}`, main_name: `Title ${i}`,
      }))],
    }
  })
  assert.deepEqual(await remanga.search(' '), [])
  assert.deepEqual(await remanga.search('empty'), [])
  const hits = await remanga.search('cap')
  assert.equal(hits.length, 36)
  assert.equal(new Set(hits.map(hit => hit.id)).size, 36)
  await assert.rejects(remanga.search('foreign'), /Invalid ReManga pagination URL/)
  assert.equal(calls, 4)
})

test('an exact title on the last row survives the search cap', async t => {
  mockFetch(t, url => {
    const page = Number(url.searchParams.get('page') ?? 1)
    const offset = page === 1 ? 0 : 20
    const results = Array.from({ length: page === 1 ? 20 : 17 }, (_, i) => ({
      dir: `ranked-${i + offset}`,
      main_name: i + offset === 36 ? 'Точное название' : `Related work ${i + offset}`,
    }))
    return { next: page === 1 ? '/api/v2/search/catalog/?page=2' : null, results }
  })
  const hits = await remanga.search('точное название')
  assert.equal(hits.length, 36)
  assert.equal(hits[0].id, 'ranked-36')
  assert.equal(hits[1].localized_titles[0].language, undefined)
})

test('malformed and incomplete responses fail without poisoning the request cache', async t => {
  const responses = ['{"results":', {}, { results: [] }, { next: null, results: [] }]
  mockFetch(t, () => responses.shift())
  await assert.rejects(remanga.search('recovery'), SyntaxError)
  await assert.rejects(remanga.search('recovery'), /Invalid ReManga result page/)
  await assert.rejects(remanga.search('recovery'), /Invalid ReManga result page/)
  assert.deepEqual(await remanga.search('recovery'), [])
})

test('chapter discovery validates numbers and IDs and rejects a pagination loop', async t => {
  mockFetch(t, url => {
    if (url.pathname.endsWith('/incomplete-chapters/')) {
      return { main_name: 'Minimal title', branches: [{ id: 31 }, { id: '31' }] }
    }
    if (url.pathname.endsWith('/loop-chapters/')) return { main_name: 'Loop', branches: [{ id: 32 }] }
    const branch = url.searchParams.get('branch_id')
    if (branch === '32') return { next: 1, results: [] }
    return {
      next: null,
      results: [
        null,
        { is_published: true, chapter: '1' },
        { id: 30, is_published: true, chapter: '' },
        { id: 31, is_published: true, chapter: '0' },
        { id: 32, is_published: true, chapter: '1,25' },
      ],
    }
  })
  assert.deepEqual((await remanga.chapters('incomplete-chapters')).map(({ id, number }) => [id, number]),
    [['31', 0], ['32', 1.25]])
  await assert.rejects(remanga.chapters('loop-chapters'), /pagination did not finish/)
})

test('client retries transient HTTP failures and releases failed network requests', async t => {
  const get = client('Test', { perHost: 0 })
  let calls = 0
  mockFetch(t, () => {
    calls++
    if (calls === 1) throw new TypeError('network disconnected')
    if (calls === 2) return new Response('', { status: 503, headers: { 'Retry-After': '0' } })
    if (calls === 3) return new Response('', { status: 502, headers: { 'Retry-After': '0' } })
    if (calls === 4) return { recovered: true }
    return { recovered: false }
  })
  const url = 'https://example.test/recover'
  await assert.rejects(get(url), /network disconnected/)
  assert.deepEqual(await get(url, { ttl: 0 }), { recovered: true })
  assert.deepEqual(await get(url, { ttl: 0 }), { recovered: false })
})

test('page access is checked again after a chapter becomes paid', async t => {
  let paid = false
  mockFetch(t, () => ({
    is_published: true,
    is_paid: paid,
    pages: [[{ link: 'https://img3.reimg.org/page.jpg' }]],
  }))
  assert.equal((await remanga.pages('500')).length, 1)
  paid = true
  await assert.rejects(remanga.pages('500'), /does not permit offline access to paid chapters/)
})

test('title detail requires a branch list but permits missing optional metadata', async t => {
  let requests = 0
  mockFetch(t, () => ++requests === 1
    ? { main_name: 'Минимум' }
    : { main_name: 'Минимум', branches: [] })
  await assert.rejects(remanga.chapters('minimal-detail'), /Invalid ReManga title response/)
  const meta = await remanga.meta('minimal-detail')
  assert.equal(meta.title, 'Минимум')
  assert.equal(meta.description, undefined)
  assert.equal(meta.rating, undefined)
  assert.deepEqual(await remanga.chapters('minimal-detail'), [])
})

test('the timeout also covers an incomplete response body', async t => {
  const get = client('Test', { perHost: 0 })
  t.mock.method(globalThis, 'fetch', async (_url, { signal }) => {
    const body = new ReadableStream({
      start(controller) {
        controller.enqueue(new TextEncoder().encode('{"unfinished":'))
        signal.addEventListener('abort', () => controller.error(signal.reason), { once: true })
      },
    })
    return new Response(body)
  })
  await assert.rejects(get('https://example.test/incomplete', { timeout: 20 }), { name: 'AbortError' })
})

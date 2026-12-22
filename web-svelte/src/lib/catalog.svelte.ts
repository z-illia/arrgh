import { api, type SearchResult } from './api'

const requests = new Map<string, ReturnType<typeof api.getCatalogItem>>()

function fetchItem(source: string, id: string, query: string) {
  const key = JSON.stringify([source, id, query])
  let request = requests.get(key)
  if (!request) {
    request = api.getCatalogItem(source, id, query).finally(() => requests.delete(key))
    requests.set(key, request)
  }
  return request
}

/** Keep the listing usable immediately and refresh only mounted, visible results. */
export function catalogItem(
  initial: () => SearchResult,
  element?: () => HTMLElement | undefined,
  query = () => '',
) {
  let visible = $state(!element)
  let refreshed = $state.raw<SearchResult>()

  $effect(() => {
    const node = element?.()
    if (!node || typeof IntersectionObserver === 'undefined') return
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting
    })
    observer.observe(node)
    return () => observer.disconnect()
  })

  $effect(() => {
    const { source, mangaupdates_id: id } = initial()
    const q = query()
    if (!visible || !source || !id) return

    let active = true
    let timer: ReturnType<typeof setTimeout>
    async function refresh() {
      try {
        const { item, pending, retry_after_ms } = await fetchItem(source, id, q)
        if (!active) return
        refreshed = item
        if (pending || retry_after_ms) timer = setTimeout(refresh, pending ? 2500 : retry_after_ms)
      } catch {
        // The listing already contains the available metadata.
      }
    }
    void refresh()
    return () => {
      active = false
      clearTimeout(timer)
    }
  })

  return {
    get current() {
      const result = initial()
      return refreshed?.source === result.source && refreshed.mangaupdates_id === result.mangaupdates_id
        ? refreshed : result
    },
  }
}

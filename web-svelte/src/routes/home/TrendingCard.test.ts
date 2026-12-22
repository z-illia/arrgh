import { render, screen } from '@testing-library/svelte'
import { describe, expect, it, vi } from 'vitest'

vi.mock('../../lib/api', () => ({
  api: {
    proxyImageUrl: (url: string) =>
      url.startsWith('/api/') ? url : `/api/media/proxy?url=${encodeURIComponent(url)}`,
    coverUrl: (id: string) => `/covers/${id}`,
  },
}))

import TrendingCard from './TrendingCard.svelte'
import type { SearchResult } from '../../lib/api'

function makeResult(overrides: Partial<SearchResult> = {}): SearchResult {
  return {
    mangaupdates_id: 't1', title: 'Berserk',
    description: null, cover_url: null, status: 'ongoing',
    author: 'Miura, Kentaro', year: 1989, tags: null, content_type: 'manga',
    in_library: false, library_id: null,
    is_explicit: false,
    source: 'mangaupdates',
    ...overrides,
  }
}

describe('TrendingCard', () => {
  it('renders skeleton pulse when cover_url is null', () => {
    const { container } = render(TrendingCard, { result: makeResult({ cover_url: null }), onClick: () => {} })
    expect(container.querySelector('.animate-pulse')).toBeTruthy()
    expect(screen.queryByRole('img')).toBeNull()
  })

  it('renders img when cover_url is set', () => {
    const { container } = render(TrendingCard, {
      result: makeResult({ cover_url: 'https://cdn.example.com/cover.jpg' }), onClick: () => {},
    })
    const img = container.querySelector('img')
    expect(img).toBeTruthy()
    expect(img!.src).toContain('proxy')
  })

  it('renders /api/ cover_url directly without double-proxying', () => {
    const { container } = render(TrendingCard, {
      result: makeResult({ cover_url: '/api/media/meta-cover?key=berserk' }), onClick: () => {},
    })
    const img = container.querySelector('img')
    expect(img).toBeTruthy()
    expect(img!.src).toContain('/api/media/meta-cover')
    expect(img!.src).not.toContain('proxy')
  })

  it('shows book emoji on img error not skeleton', async () => {
    const { container } = render(TrendingCard, {
      result: makeResult({ cover_url: 'https://cdn.example.com/broken.jpg' }), onClick: () => {},
    })
    const img = container.querySelector('img')!
    img.dispatchEvent(new Event('error', { bubbles: true }))

    await vi.waitFor(() => {
      expect(container.querySelector('img')).toBeNull()
      expect(container.querySelector('.animate-pulse')).toBeNull()
      expect(screen.getByText('📖')).toBeTruthy()
    })
  })

  it('shows title and author below cover', () => {
    render(TrendingCard, { result: makeResult(), onClick: () => {} })
    expect(screen.getByText('Berserk')).toBeTruthy()
    expect(screen.getByText('Miura, Kentaro')).toBeTruthy()
  })

  it('shows the localized title and provider rating', () => {
    render(TrendingCard, {
      result: makeResult({
        display_title: 'Локалізована назва',
        rating: { source: 'anilist', value: 86, scale: 100, votes: 125, normalized: 8.6 },
      }),
      onClick: () => {},
    })
    expect(screen.getByText('Локалізована назва')).toBeInTheDocument()
    expect(screen.getByText('8.6/10 · anilist')).toBeInTheDocument()
  })

  it('shows 18+ pill when is_explicit is true', () => {
    render(TrendingCard, { result: makeResult({ is_explicit: true }), onClick: () => {} })
    expect(screen.getByText('18+')).toBeInTheDocument()
  })

  it('does not show 18+ pill when is_explicit is false', () => {
    render(TrendingCard, { result: makeResult({ is_explicit: false }), onClick: () => {} })
    expect(screen.queryByText('18+')).not.toBeInTheDocument()
  })
})

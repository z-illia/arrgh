import { afterEach, describe, expect, it } from 'vitest'
import en from './locales/en.json'
import uk from './locales/uk.json'
import { date, detectLocale, number, setLocale, t, translate } from './i18n.svelte'

afterEach(() => setLocale('en'))

describe('interface localization', () => {
  it('keeps complete dictionaries with matching placeholders', () => {
    expect(Object.keys(uk).sort()).toEqual(Object.keys(en).sort())
    for (const key of Object.keys(en) as (keyof typeof en)[]) {
      expect(uk[key].trim(), key).not.toBe('')
      expect(uk[key].match(/\{\w+\}/g)?.sort(), key)
        .toEqual(en[key].match(/\{\w+\}/g)?.sort())
    }
  })

  it('selects the first supported browser language and falls back to English', () => {
    expect(detectLocale(['de-DE', 'uk-UA', 'en-US'])).toBe('uk')
    expect(detectLocale(['de-DE', 'fr-FR'])).toBe('en')
  })

  it('falls back to English for a missing translation and gives unknown keys a stable value', () => {
    const dictionary: Record<string, string> = uk
    const previous = dictionary['nav.home']
    delete dictionary['nav.home']
    try {
      expect(translate('uk', 'nav.home')).toBe('Home')
      expect(translate('uk', 'missing.key')).toBe('missing.key')
    } finally {
      dictionary['nav.home'] = previous
    }
  })

  it('selects Ukrainian plural categories and interpolates parameters', () => {
    expect([1, 2, 5, 11, 21, 24].map((count) => translate('uk', 'library.saved', {}, count)))
      .toEqual([
        'Збережено 1 тайтл', 'Збережено 2 тайтли', 'Збережено 5 тайтлів',
        'Збережено 11 тайтлів', 'Збережено 21 тайтл', 'Збережено 24 тайтли',
      ])
    expect(translate('uk', 'alias.remove', { name: 'Naruto' })).toBe('Видалити альтернативну назву «Naruto»')
  })

  it('formats dates, times and numbers using the chosen interface locale', () => {
    setLocale('uk')
    expect(t('nav.home')).toBe('Головна')
    expect(number(1234.5)).toBe(new Intl.NumberFormat('uk').format(1234.5))
    const value = new Date('2026-12-22T08:37:00Z')
    const options = { dateStyle: 'long', timeStyle: 'short', timeZone: 'UTC' } as const
    expect(date(value, options)).toBe(new Intl.DateTimeFormat('uk', options).format(value))
    expect(document.documentElement.lang).toBe('uk')
  })
})

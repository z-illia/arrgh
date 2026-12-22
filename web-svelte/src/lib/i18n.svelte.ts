import en from './locales/en.json'
import uk from './locales/uk.json'

export type Locale = 'en' | 'uk'
type Value = string | number
type Params = Record<string, Value>
const dictionaries: Record<Locale, Record<string, string>> = { en, uk }
const preferenceKey = 'arrgh_interface_language'

export function detectLocale(languages: readonly string[]): Locale {
  for (const language of languages) {
    const base = language.toLowerCase().split(/[-_]/)[0]
    if (base === 'en' || base === 'uk') return base
  }
  return 'en'
}

export function isLocale(value: unknown): value is Locale {
  return value === 'en' || value === 'uk'
}

function browserLocale(): Locale {
  return typeof navigator === 'undefined' ? 'en' : detectLocale(navigator.languages ?? [navigator.language])
}

function rememberedLocale(): Locale {
  try {
    const value = localStorage.getItem(preferenceKey)
    if (isLocale(value)) return value
  } catch {
    // Storage may be disabled.
  }
  return browserLocale()
}

export const i18n = $state<{ locale: Locale }>({ locale: rememberedLocale() })

export function setLocale(locale: Locale): void {
  i18n.locale = locale
  if (typeof document !== 'undefined') document.documentElement.lang = locale
  try { localStorage.setItem(preferenceKey, locale) } catch { /* storage is optional */ }
}

export function applyAccountLocale(locale: unknown): void {
  if (isLocale(locale)) setLocale(locale)
  else if (locale === null) setLocale(browserLocale())
}

export function translate(locale: Locale, key: string, params: Params = {}, count?: number): string {
  const lookup = (lang: Locale) => {
    const dictionary = dictionaries[lang]
    const plural = count === undefined ? undefined : new Intl.PluralRules(lang).select(count)
    const read = (messageKey: string) => Object.hasOwn(dictionary, messageKey) ? dictionary[messageKey] : undefined
    return (plural === undefined ? undefined : read(`${key}.${plural}`) ?? read(`${key}.other`)) ?? read(key)
  }
  const message = lookup(locale) ?? lookup('en') ?? key
  const values = count === undefined ? params : { count, ...params }
  return message.replace(/\{([a-zA-Z][\w]*)\}/g, (placeholder, name: string) => {
    if (!Object.hasOwn(values, name)) return placeholder
    const value = values[name]
    return typeof value === 'number' ? new Intl.NumberFormat(locale).format(value) : value
  })
}

export function t(key: string, params?: Params): string {
  return translate(i18n.locale, key, params)
}

export function plural(key: string, count: number, params?: Params): string {
  return translate(i18n.locale, key, params, count)
}

export function number(value: number, options?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(i18n.locale, options).format(value)
}

export function date(value: Date | string, options?: Intl.DateTimeFormatOptions): string {
  const parsed = value instanceof Date ? value : new Date(value)
  return Number.isNaN(parsed.getTime()) ? '—' : new Intl.DateTimeFormat(i18n.locale, options).format(parsed)
}

export function relative(value: number, unit: Intl.RelativeTimeFormatUnit): string {
  return new Intl.RelativeTimeFormat(i18n.locale, { numeric: 'auto' }).format(value, unit)
}

export function contentType(value: string): string {
  const key = `type.${value.toLowerCase()}`
  return Object.hasOwn(en, key) ? t(key) : value
}

export function statusText(value: string): string {
  const key = `status.${value.toLowerCase()}`
  return Object.hasOwn(en, key) ? t(key) : t('common.unknown')
}

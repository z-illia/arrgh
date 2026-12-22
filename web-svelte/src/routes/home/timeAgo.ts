import { i18n, plural, relative, t } from '../../lib/i18n.svelte'

export function timeAgo(iso: string): string {
  const diff = Date.now() - new Date(iso).getTime()
  if (!Number.isFinite(diff)) return t('time.invalid')
  const minutes = Math.max(0, Math.floor(diff / 60000))
  if (minutes < 1) return t('time.now')
  const hours = Math.floor(minutes / 60)
  const days = Math.floor(hours / 24)
  if (i18n.locale === 'uk') {
    return days ? relative(-days, 'day') : hours ? relative(-hours, 'hour') : relative(-minutes, 'minute')
  }
  if (minutes < 60) return plural('time.minutes', minutes)
  if (hours < 24) return plural('time.hours', hours)
  return days === 1 ? t('time.yesterday') : plural('time.days', days)
}

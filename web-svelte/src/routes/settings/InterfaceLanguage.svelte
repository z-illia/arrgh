<script lang="ts">
  import { api } from '../../lib/api'
  import { i18n, isLocale, setLocale, t } from '../../lib/i18n.svelte'

  let { account = false }: { account?: boolean } = $props()
  let saving = $state(false)
  let failed = $state(false)

  async function change(event: Event) {
    const select = event.currentTarget as HTMLSelectElement
    const locale = select.value
    if (!isLocale(locale) || saving) return
    const previous = i18n.locale
    setLocale(locale)
    failed = false
    if (!account) return
    saving = true
    try {
      await api.setInterfaceLanguage(locale)
    } catch {
      setLocale(previous)
      failed = true
    } finally {
      saving = false
    }
  }
</script>

<div class="space-y-1">
  <label class="grid gap-1 text-sm">
    {t('settings.interfaceLanguage')}
    <select value={i18n.locale} onchange={change} disabled={saving} class="min-w-0 rounded-md border border-border bg-muted px-2 py-1.5">
      <option value="en" lang="en">English</option>
      <option value="uk" lang="uk">Українська</option>
    </select>
  </label>
  {#if account}<p class="text-xs text-muted-foreground">{t('settings.interfaceHint')}</p>{/if}
  {#if failed}<p role="alert" class="text-sm text-destructive">{t('common.savingError')}</p>{/if}
</div>

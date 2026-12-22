<script lang="ts">
  import { errorKey } from '../../lib/apiErrors'
  import { t } from "../../lib/i18n.svelte"
  import { onMount } from 'svelte'
  import { api } from '../../lib/api'
  import Button from '../../lib/components/ui/Button.svelte'
  import type { MetadataPreferences } from '../../lib/types'

  let preferred = $state('')
  let priority = $state('')
  let ratings = $state('')
  let ratingsChanged = $state(false)
  let loading = $state(true)
  let loaded = $state(false)
  let saving = $state(false)
  let error = $state('')
  let saved = $state(false)

  function apply(preferences: MetadataPreferences) {
    preferred = preferences.preferred_metadata_language ?? ''
    priority = preferences.metadata_language_priority.join(', ')
    ratings = preferences.rating_source_priority?.join(', ') ?? ''
  }

  onMount(() => {
    api.getMetadataPreferences()
      .then((preferences) => {
        apply(preferences)
        loaded = true
      })
      .catch(() => (error = 'metadata.loadError'))
      .finally(() => (loading = false))
  })

  async function save() {
    saving = true
    error = ''
    saved = false
    try {
      apply(await api.saveMetadataPreferences({
        preferred_metadata_language: preferred.trim() || null,
        metadata_language_priority: priority.split(',').map((code) => code.trim()).filter(Boolean),
        ...(ratings.trim() || ratingsChanged ? { rating_source_priority: ratings.split(',').map((source) => source.trim()).filter(Boolean) } : {}),
      }))
      saved = true
    } catch (e) {
      error = errorKey(e, 'metadata.saveError')
    } finally {
      saving = false
    }
  }
</script>

<section>
  <h2 class="text-xs font-semibold uppercase tracking-widest text-muted-foreground mb-3">{t("metadata.heading")}</h2>
  {#if loading}
    <p class="text-sm text-muted-foreground">{t("metadata.loading")}</p>
  {:else if loaded}
    <form class="space-y-3" oninput={() => (saved = false)} onsubmit={(event) => {
      event.preventDefault()
      void save()
    }}>
      <label class="grid gap-1 text-sm">
        {t("metadata.preferred")}
        <input bind:value={preferred} placeholder={t("metadata.usePriority")} maxlength="35" disabled={saving}
          class="bg-muted rounded-md p-2" />
      </label>
      <label class="grid gap-1 text-sm">
        {t("metadata.priority")}
        <input bind:value={priority} placeholder="uk, ru, en, ja" required disabled={saving}
          class="bg-muted rounded-md p-2" />
        <span class="text-xs text-muted-foreground">{t("metadata.tip")}</span>
      </label>
      <label class="grid gap-1 text-sm">
        {t("metadata.ratingPriority")}
        <input bind:value={ratings} oninput={() => (ratingsChanged = true)} placeholder="anilist, mangaupdates, mangadex" disabled={saving}
          class="bg-muted rounded-md p-2" />
      </label>
      <Button type="submit" disabled={saving}>{saving ? t("common.saving") : t("metadata.save")}</Button>
      {#if saved}<span role="status" class="ml-2 text-sm text-muted-foreground">{t("common.saved")}</span>{/if}
    </form>
  {/if}
  {#if error}<p role="alert" class="mt-2 text-sm text-destructive">{t(error)}</p>{/if}
</section>

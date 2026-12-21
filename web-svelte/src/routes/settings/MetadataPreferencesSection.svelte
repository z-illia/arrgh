<script lang="ts">
  import { onMount } from 'svelte'
  import { api } from '../../lib/api'
  import Button from '../../lib/components/ui/Button.svelte'
  import type { MetadataPreferences } from '../../lib/types'

  let preferred = $state('')
  let priority = $state('')
  let loading = $state(true)
  let loaded = $state(false)
  let saving = $state(false)
  let error = $state('')
  let saved = $state(false)

  function apply(preferences: MetadataPreferences) {
    preferred = preferences.preferred_metadata_language ?? ''
    priority = preferences.metadata_language_priority.join(', ')
  }

  onMount(() => {
    api.getMetadataPreferences()
      .then((preferences) => {
        apply(preferences)
        loaded = true
      })
      .catch(() => (error = 'Failed to load metadata preferences.'))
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
      }))
      saved = true
    } catch (e) {
      error = e instanceof Error ? e.message : 'Failed to save metadata preferences.'
    } finally {
      saving = false
    }
  }
</script>

<section>
  <h2 class="text-xs font-semibold uppercase tracking-widest text-muted-foreground mb-3">Metadata language</h2>
  {#if loading}
    <p class="text-sm text-muted-foreground">Loading preferences…</p>
  {:else if loaded}
    <form class="space-y-3" oninput={() => (saved = false)} onsubmit={(event) => {
      event.preventDefault()
      void save()
    }}>
      <label class="grid gap-1 text-sm">
        Preferred metadata language
        <input bind:value={preferred} placeholder="Use priority order" maxlength="35" disabled={saving}
          class="bg-muted rounded-md p-2" />
      </label>
      <label class="grid gap-1 text-sm">
        Language priority
        <input bind:value={priority} placeholder="uk, ru, en, ja" required disabled={saving}
          class="bg-muted rounded-md p-2" />
        <span class="text-xs text-muted-foreground">Enter language codes separated by commas, highest priority first.</span>
      </label>
      <Button type="submit" disabled={saving}>{saving ? 'Saving…' : 'Save metadata preferences'}</Button>
      {#if saved}<span role="status" class="ml-2 text-sm text-muted-foreground">Saved</span>{/if}
    </form>
  {/if}
  {#if error}<p role="alert" class="mt-2 text-sm text-destructive">{error}</p>{/if}
</section>

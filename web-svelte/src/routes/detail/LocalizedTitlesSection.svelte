<script lang="ts">
  import { t } from "../../lib/i18n.svelte"
  import Button from '../../lib/components/ui/Button.svelte'
  import type { DisplayTitleSelection, Title } from '../../lib/types'

  let { manga, pending, error, onSelect, onEdit, onRemove }: {
    manga: Title
    pending: boolean
    error: string
    onSelect: (selection: DisplayTitleSelection) => void
    onEdit: (aliasId: string, language: string | null) => void
    onRemove: (alias: string) => void
  } = $props()

  const aliases = $derived(manga.localized_titles ?? [])
  const selection = $derived(manga.display_title_selection)
  const selected = $derived(selection?.mode === 'alias' ? selection.alias_id : selection?.mode ?? 'auto')

  function select(value: string) {
    const mode = value === 'auto' || value === 'canonical' ? value : 'alias'
    onSelect(mode === 'alias' ? { mode, alias_id: value } : { mode })
  }
</script>

<div class="mb-3 rounded-lg bg-card border border-border p-4 space-y-3">
  <label class="grid gap-1 text-xs font-semibold">
    {t("alias.display")}
    <select class="bg-muted rounded-md p-2" value={selected} disabled={pending}
      onchange={(event) => {
        select(event.currentTarget.value)
        event.currentTarget.value = selected
      }}>
      <option value="auto">{t("alias.preferences")}</option>
      <option value="canonical">{manga.title} {t("alias.libraryTitle")}</option>
      {#each aliases as alias (alias.id)}
        <option value={alias.id}>{alias.alias} ({[alias.language ?? t('common.unknown'), alias.source].filter(Boolean).join(', ')})</option>
      {/each}
    </select>
  </label>

  {#each aliases as alias, index (alias.id)}
    <form class="flex flex-wrap items-end gap-2 border-t border-border pt-2"
      onsubmit={(event) => {
        event.preventDefault()
        const language = String(new FormData(event.currentTarget).get('language') ?? '').trim()
        onEdit(alias.id, language || null)
      }}>
      <div class="flex-1 min-w-32">
        <p class="text-sm">{alias.alias}</p>
        {#if alias.source || alias.is_original}
          <p class="text-xs text-muted-foreground">
            {[alias.source, alias.is_original ? t("alias.original") : null].filter(Boolean).join(' · ')}
          </p>
        {/if}
      </div>
      <label class="grid gap-1 text-xs">
        {t("common.language")}
        {#key alias.language}
          <input name="language" value={alias.language ?? ''} placeholder={t("common.unknown")} maxlength="35"
            disabled={pending} class="w-24 bg-muted rounded-md p-1.5" />
        {/key}
      </label>
      <Button size="sm" variant="outline" type="submit" disabled={pending}>{t("common.save")}</Button>
      {#if aliases.findIndex((candidate) => candidate.alias === alias.alias) === index}
        <Button size="sm" variant="ghost" type="button" disabled={pending}
          aria-label={t('alias.remove', { name: alias.alias })} onclick={() => onRemove(alias.alias)}>{t("common.remove")}</Button>
      {/if}
    </form>
  {/each}

  {#if error}
    <p role="alert" class="text-sm text-destructive">{error}</p>
  {/if}
</div>

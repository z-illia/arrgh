<script lang="ts">
  import { number, statusText, t } from "../../lib/i18n.svelte"
  import { Check, Plus } from '@lucide/svelte'
  import { api, type SearchResult } from '../../lib/api'
  import { catalogItem } from '../../lib/catalog.svelte'
  import Button from '../../lib/components/ui/Button.svelte'
  import Badge from '../../lib/components/ui/Badge.svelte'
  import ContentTypePill from '../../lib/components/ContentTypePill.svelte'

  let {
    result: initial,
    query,
    onDetails,
    inLibrary,
    addingId,
    libraryId,
    onAdd,
    onView,
  }: {
    result: SearchResult
    query: string
    onDetails: () => void
    inLibrary: boolean
    addingId: string | null
    libraryId?: string
    onAdd: () => void
    onView: (id: string) => void
  } = $props()

  let row: HTMLDivElement | undefined = $state()
  const item = catalogItem(() => initial, () => row, () => query)
  const result = $derived(item.current)

  const coverSrc = $derived(result.cover_url ? api.proxyImageUrl(result.cover_url) : null)
  const isAdding = $derived(addingId === result.mangaupdates_id)
</script>

<div bind:this={row} class="flex gap-3 rounded-lg border border-border bg-card p-3">
  {#if coverSrc}
    <img
      src={coverSrc}
      alt=""
      class="w-14 shrink-0 rounded aspect-[2/3] object-cover bg-muted"
      onerror={(e) => ((e.target as HTMLImageElement).style.visibility = 'hidden')}
    />
  {:else}
    <div data-testid="cover-placeholder" class="w-14 shrink-0 rounded aspect-[2/3] bg-muted"></div>
  {/if}

  <div class="flex-1 min-w-0 space-y-1.5">
    <button type="button" class="font-medium text-sm leading-tight line-clamp-2 text-left hover:underline" onclick={onDetails}>{result.display_title ?? result.title}</button>
    {#if result.original_title && result.original_title !== (result.display_title ?? result.title)}
      <p class="text-xs text-muted-foreground">{result.original_title}</p>
    {/if}

    <div class="flex gap-1.5 flex-wrap items-center">
      <ContentTypePill type={result.content_type} />
      <span class="text-xs text-muted-foreground">{result.matched_sources?.join(', ') || result.source_label || result.source}</span>
      {#if result.is_explicit}
        <span class="inline-flex items-center px-1.5 py-px rounded text-[10px] font-bold bg-red-500/15 text-red-400">18+</span>
      {/if}
      {#if result.status && result.status !== 'unknown'}
        <Badge variant="secondary" class="capitalize text-xs">{statusText(result.status)}</Badge>
      {/if}
      {#if result.via_source}
        <span
          data-testid="via-source-badge"
          class="inline-flex items-center px-1.5 py-px rounded text-[10px] font-bold bg-muted text-muted-foreground"
          title={t('discover.directHint', { source: result.source_label ?? result.source })}
        >
          {t("discover.direct")}
        </span>
      {/if}
      {#if result.author}
        <span class="text-xs text-muted-foreground">{result.author}</span>
      {/if}
      {#if result.rating}
        <span class="text-xs text-muted-foreground">{result.rating.normalized.toFixed(1)}/10 · {result.rating.source}</span>
      {/if}
      {#if result.year}
        <span class="text-xs text-muted-foreground">{number(result.year, { useGrouping: false })}</span>
      {/if}
    </div>

    {#if result.description}
      <p class="text-xs text-muted-foreground line-clamp-3">{result.description}</p>
    {/if}
  </div>

  <div class="shrink-0 flex items-start pt-0.5">
    {#if inLibrary}
      <Button size="sm" variant="secondary" onclick={() => libraryId && onView(libraryId)} class="gap-1">
        <Check class="w-3 h-3" />
        {t("common.inLibrary")}
      </Button>
    {:else}
      <Button size="sm" onclick={onAdd} disabled={isAdding} class="gap-1">
        {#if isAdding}
          …
        {:else}
          <Plus class="w-3 h-3" /> {t("common.add")}
        {/if}
      </Button>
    {/if}
  </div>
</div>

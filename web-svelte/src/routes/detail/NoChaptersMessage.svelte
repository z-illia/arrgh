<script lang="ts">
  import { t } from "../../lib/i18n.svelte"
  import { RefreshCw } from '@lucide/svelte'

  let {
    hasSyncWarnings,
    isSyncing,
    isPending,
    isRemoteSource,
    onSync,
  }: {
    hasSyncWarnings: boolean
    isSyncing: boolean
    isPending: boolean
    isRemoteSource: boolean
    onSync: () => void
  } = $props()
</script>

{#if isSyncing || isPending}
  <p class="text-sm text-muted-foreground py-4 flex items-center gap-2">
    <RefreshCw class="w-3.5 h-3.5 animate-spin" /> {t("detail.fetchChapters")}
  </p>
{:else if hasSyncWarnings}
  <p class="text-sm text-muted-foreground py-4">
    {t("detail.noSources")}
    {#if isRemoteSource}
      <button onclick={onSync} class="underline hover:text-foreground">{t("common.retryLink")}</button>
    {/if}
  </p>
{:else}
  <p class="text-sm text-muted-foreground py-4">
    {t("detail.noChapters")}{#if isRemoteSource}<button onclick={onSync} class="underline hover:text-foreground ml-1">{t("detail.syncLink")}</button>{/if}
  </p>
{/if}

<script lang="ts">
  import { errorText, errorStatus } from '../../lib/apiErrors'
  import { contentType, t } from "../../lib/i18n.svelte"
  import { LoaderCircle, Globe, KeyRound, Plus, Trash2, PackageSearch, Download, CircleCheck, X } from '@lucide/svelte'
  import { api, type SourceRow, type PluginIndexEntry } from '../../lib/api'
  import { cn } from '../../lib/utils'

  let sources = $state<SourceRow[]>([])
  let loading = $state(true)
  let url = $state('')
  let apiKey = $state('')
  let adding = $state(false)
  let addError = $state('')
  let browseOpen = $state(false)

  let browseEntries = $state<PluginIndexEntry[]>([])
  let browseLoading = $state(true)
  let installing = $state<string | null>(null)
  let browseError = $state('')

  let languageError = $state('')
  let savingLanguages = $state<string | null>(null)

  async function saveLanguages(event: SubmitEvent, id: string) {
    event.preventDefault()
    if (!(event.currentTarget instanceof HTMLFormElement)) return
    const data = new FormData(event.currentTarget)
    const codes = (key: string) => data.has(`${key}_auto`) ? null :
      String(data.get(key) ?? '').split(',').map((value) => value.trim()).filter(Boolean)
    savingLanguages = id
    languageError = ''
    try {
      await api.setSourceLanguages(id, {
        content_languages: codes('content_languages'),
        metadata_languages: codes('metadata_languages'),
      })
      reload()
    } catch (error) {
      languageError = errorText(error, 'metadata.saveError')
    } finally {
      savingLanguages = null
    }
  }

  function reload() {
    loading = true
    api.listSources()
      .then((d) => (sources = d))
      .catch(() => {})
      .finally(() => (loading = false))
  }

  reload()

  async function handleAdd(e: SubmitEvent) {
    e.preventDefault()
    addError = ''
    adding = true
    try {
      await api.addSource(url.trim(), apiKey.trim() || undefined)
      url = ''
      apiKey = ''
      reload()
    } catch (err: unknown) {
      addError = errorStatus(err) === 502 ? t('sources.unreachable') : errorText(err, 'sources.addFailed')
    } finally {
      adding = false
    }
  }

  async function handleToggle(id: string, enabled: boolean) {
    await api.patchSource(id, !enabled)
    reload()
  }

  async function handleDelete(id: string) {
    await api.deleteSource(id)
    reload()
  }

  async function handleInstall(pluginId: string) {
    installing = pluginId
    try {
      await api.installPlugin(pluginId)
      reload()
    } catch (error) {
      browseError = errorText(error, 'plugins.actionFailed')
    } finally {
      installing = null
    }
  }

  function openBrowse() {
    browseOpen = true
    browseLoading = true
    browseError = ''
    api.listPluginIndex()
      .then((d) => (browseEntries = d))
      .catch(() => (browseError = t("sources.catalogFailed")))
      .finally(() => (browseLoading = false))
  }

  const installedPluginIds = $derived(new Set(
    sources.map((s) => {
      const parts = s.base_url.split('/')
      return parts[parts.length - 1]
    })
  ))
</script>

<section class="space-y-4">
  <p class="text-xs text-muted-foreground">
    {t("sources.intro")}
  </p>

  <div class="flex items-center justify-between">
    <span class="text-xs font-medium text-muted-foreground">{t("sources.installed")}</span>
    <button
      type="button"
      onclick={openBrowse}
      class="flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-muted border border-border text-xs font-medium text-foreground hover:bg-muted/70 transition-colors"
    >
      <PackageSearch class="w-3.5 h-3.5 text-primary" />
      {t("sources.browse")}
    </button>
  </div>

  {#if loading}
    <LoaderCircle class="w-4 h-4 animate-spin text-muted-foreground" />
  {:else if sources.length === 0}
    <p class="text-sm text-muted-foreground">{t("sources.empty")}</p>
  {:else}
    <div class="space-y-1.5">
      {#each sources as source (source.id)}
        <div class="px-3 py-2 rounded-lg bg-muted/50">
        <div class="flex items-center gap-2">
          <div class="flex-1 min-w-0">
            <div class="flex items-center gap-2">
              <p class="text-sm font-medium truncate">{source.name}</p>
              {#if source.has_api_key}
                <span title={t("sources.apiKeyUsed")}><KeyRound class="w-3 h-3 text-muted-foreground shrink-0" /></span>
              {/if}
              {#if source.is_community}
                <span class="px-1.5 py-0 rounded-full bg-primary/15 text-primary text-[10px] font-medium shrink-0">{t("sources.community")}</span>
              {/if}
            </div>
            <div class="flex items-center gap-1.5 mt-0.5 flex-wrap">
              <p class="text-xs text-muted-foreground truncate">{source.base_url}</p>
              {#each source.content_types as ct (ct)}
                <span class="px-1.5 py-0 rounded-full bg-card border border-border text-[10px] text-muted-foreground">{contentType(ct)}</span>
              {/each}
            </div>
          </div>

          <button
            type="button"
            title={source.enabled ? t("sources.disable") : t("sources.enable")}
            onclick={() => handleToggle(source.id, source.enabled)}
            class={cn(
              'relative w-8 h-[18px] rounded-full transition-colors shrink-0 overflow-hidden',
              source.enabled ? 'bg-primary' : 'bg-muted border border-border',
            )}
          >
            <span class={cn(
              'absolute top-[2px] left-0 w-3.5 h-3.5 rounded-full bg-white shadow transition-transform',
              source.enabled ? 'translate-x-[16px]' : 'translate-x-[2px]',
            )}></span>
          </button>

          {#if source.is_community}
            <button
              type="button"
              title={t("sources.removePlugin")}
              onclick={() => handleDelete(source.id)}
              class="w-6 h-6 flex items-center justify-center rounded-md text-muted-foreground hover:text-destructive hover:bg-destructive/10 transition-colors"
            >
              <Trash2 class="w-3.5 h-3.5" />
            </button>
          {/if}
        </div>
        <details class="mt-2 text-xs">
          <summary class="cursor-pointer">{t("sources.languages")}</summary>
          <form class="space-y-2 py-2" onsubmit={(event) => saveLanguages(event, source.id)}>
            {#each (['content_languages', 'metadata_languages'] as const) as key (key)}
              <div class="flex flex-wrap items-center gap-2">
                <label>
                  {t(key === 'content_languages' ? "sources.contentLanguages" : "sources.metadataLanguages")}
                  <input class="rounded bg-background px-2 py-1" name={key} value={source[key]?.join(', ') ?? ''}
                    placeholder={source[key === 'content_languages' ? 'manifest_content_languages' : 'manifest_metadata_languages']?.join(', ') || 'uk, en'} />
                </label>
                <label class="flex items-center gap-1">
                  <input type="checkbox" name={`${key}_auto`} checked={source[key] == null} />
                  {t("sources.detectLanguages")}
                </label>
              </div>
            {/each}
            <p class="text-muted-foreground">{t("sources.languagesHint")}</p>
            <button type="submit" disabled={savingLanguages !== null} class="rounded bg-primary text-primary-foreground px-2 py-1">{t("metadata.save")}</button>
            {#if languageError}<p role="alert" class="text-destructive">{languageError}</p>{/if}
          </form>
        </details>
        </div>
      {/each}
    </div>
  {/if}

  <form onsubmit={handleAdd} class="space-y-2 pt-2 border-t border-border">
    <p class="text-xs font-medium text-muted-foreground">{t("sources.addCustom")}</p>
    <div class="flex flex-wrap gap-2">
      <div class="relative min-w-32 flex-1">
        <Globe class="absolute left-2.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-muted-foreground pointer-events-none" />
        <input
          class="w-full pl-8 pr-3 py-1.5 rounded-md bg-muted border border-border text-sm placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-ring"
          placeholder="http://localhost:4000"
          bind:value={url}
          required
        />
      </div>
      <div class="relative min-w-28 flex-1 sm:w-40 sm:flex-none">
        <KeyRound class="absolute left-2.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-muted-foreground pointer-events-none" />
        <input
          class="w-full pl-8 pr-3 py-1.5 rounded-md bg-muted border border-border text-sm placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-ring"
          placeholder={t("sources.apiKey")}
          bind:value={apiKey}
        />
      </div>
      <button
        type="submit"
        disabled={adding}
        class="flex items-center gap-1 px-3 py-1.5 rounded-md bg-primary text-primary-foreground text-sm font-medium hover:bg-primary/90 disabled:opacity-60 transition-colors"
      >
        {#if adding}
          <LoaderCircle class="w-3.5 h-3.5 animate-spin" />
        {:else}
          <Plus class="w-3.5 h-3.5" />
        {/if}
        {t("common.add")}
      </button>
    </div>
    {#if addError}
      <p class="text-xs text-destructive">{addError}</p>
    {/if}
  </form>

  {#if browseOpen}
    <div
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm"
      role="presentation"
      onclick={(e) => { if (e.target === e.currentTarget) browseOpen = false }}
    >
      <div class="relative w-full max-w-lg mx-4 bg-card border border-border rounded-2xl shadow-2xl overflow-hidden">
        <div class="flex items-center justify-between px-5 py-4 border-b border-border">
          <div class="flex items-center gap-2">
            <PackageSearch class="w-4 h-4 text-primary" />
            <h2 class="text-sm font-semibold">{t("sources.browseTitle")}</h2>
          </div>
          <button
            type="button"
            onclick={() => (browseOpen = false)}
            class="w-6 h-6 flex items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-muted transition-colors"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <div class="max-h-[60vh] overflow-y-auto p-4 space-y-2">
          {#if browseLoading}
            <div class="flex justify-center py-8">
              <LoaderCircle class="w-5 h-5 animate-spin text-muted-foreground" />
            </div>
          {:else if browseError}
            <p class="text-sm text-destructive text-center py-4">{browseError}</p>
          {:else if browseEntries.length === 0}
            <p class="text-sm text-muted-foreground text-center py-4">{t("sources.noPlugins")}</p>
          {:else}
            {#each browseEntries as entry (entry.id)}
              {@const isInstalled = installedPluginIds.has(entry.id)}
              {@const isBusy = installing === entry.id}
              {@const canInstall = !entry.bundled && !!entry.download_url && !isInstalled}
              <div class="flex items-start gap-3 px-3 py-2.5 rounded-lg bg-muted/40 hover:bg-muted/70 transition-colors">
                <div class="flex-1 min-w-0">
                  <div class="flex items-center gap-2 flex-wrap">
                    <p class="text-sm font-medium">{entry.name}</p>
                    <span class="text-[10px] text-muted-foreground">v{entry.version}</span>
                    {#if entry.bundled}
                      <span class="px-1.5 rounded-full bg-muted border border-border text-[10px] text-muted-foreground">{t("sources.bundled")}</span>
                    {/if}
                    {#if entry.default_explicit}
                      <span class="px-1.5 rounded-full bg-destructive/15 text-destructive text-[10px]">18+</span>
                    {/if}
                    {#each entry.content_types as ct (ct)}
                      <span class="px-1.5 rounded-full bg-card border border-border text-[10px] text-muted-foreground">{contentType(ct)}</span>
                    {/each}
                  </div>
                  {#if entry.description}
                    <p class="text-xs text-muted-foreground mt-0.5">{entry.description}</p>
                  {/if}
                </div>

                {#if isInstalled}
                  <div class="flex items-center gap-1 text-xs text-primary shrink-0 mt-0.5">
                    <CircleCheck class="w-3.5 h-3.5" />
                    <span>{t("sources.installedBadge")}</span>
                  </div>
                {:else if canInstall}
                  <button
                    type="button"
                    disabled={isBusy}
                    onclick={() => handleInstall(entry.id)}
                    class="flex items-center gap-1 px-2.5 py-1 rounded-md bg-primary text-primary-foreground text-xs font-medium hover:bg-primary/90 disabled:opacity-60 transition-colors shrink-0"
                  >
                    {#if isBusy}
                      <LoaderCircle class="w-3 h-3 animate-spin" />
                    {:else}
                      <Download class="w-3 h-3" />
                    {/if}
                    {t("sources.install")}
                  </button>
                {/if}
              </div>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  {/if}
</section>

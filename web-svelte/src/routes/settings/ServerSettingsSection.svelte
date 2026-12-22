<script lang="ts">
  import { t } from "../../lib/i18n.svelte"
  import { LoaderCircle, Check } from '@lucide/svelte'
  import type { AppSettings } from '../../lib/types'
  import Button from '../../lib/components/ui/Button.svelte'
  import Input from '../../lib/components/ui/Input.svelte'
  import SettingRow from '../../lib/components/SettingRow.svelte'
  import NumberStepper from '../../lib/components/NumberStepper.svelte'
  import Toggle from '../../lib/components/Toggle.svelte'
  import SegmentedControl from '../../lib/components/SegmentedControl.svelte'

  let {
    settings, saving, onSave,
  }: {
    settings: AppSettings
    saving: boolean
    onSave: (patch: Partial<AppSettings>) => void
  } = $props()

  // svelte-ignore state_referenced_locally
  let workers = $state(settings.download_workers)
  // svelte-ignore state_referenced_locally
  let hours = $state(settings.index_interval_hours)
  // svelte-ignore state_referenced_locally
  let autoDownload = $state(settings.auto_download)
  // svelte-ignore state_referenced_locally
  let readerMode = $state<AppSettings['reader_mode']>(settings.reader_mode)
  // svelte-ignore state_referenced_locally
  let downloadDir = $state(settings.download_dir)
  // svelte-ignore state_referenced_locally
  let trendingPerSource = $state(settings.trending_per_source)
  // svelte-ignore state_referenced_locally
  let checkForUpdates = $state(settings.check_for_updates)
  let saved = $state(false)

  function handleSave() {
    onSave({
      download_workers: workers,
      index_interval_hours: hours,
      auto_download: autoDownload,
      reader_mode: readerMode,
      download_dir: downloadDir,
      trending_per_source: trendingPerSource,
      check_for_updates: checkForUpdates,
    })
    saved = true
    setTimeout(() => (saved = false), 2000)
  }
</script>

<section class="space-y-5">
  <h2 class="text-xs font-semibold uppercase tracking-widest text-muted-foreground">{t("nav.downloads")}</h2>
  <SettingRow label={t("settings.downloadWorkers")} hint={t("settings.downloadWorkersHint")}>
    <NumberStepper value={workers} min={1} max={10} onChange={(v) => (workers = v)} />
  </SettingRow>
  <SettingRow label={t("settings.syncHours")} hint={t("settings.syncHint")}>
    <NumberStepper value={hours} min={1} max={24} onChange={(v) => (hours = v)} />
  </SettingRow>
  <SettingRow label={t("settings.autoDownload")} hint={t("settings.autoHint")}>
    <Toggle value={autoDownload} onChange={(v) => (autoDownload = v)} />
  </SettingRow>

  <h2 class="text-xs font-semibold uppercase tracking-widest text-muted-foreground pt-2">{t("settings.storage")}</h2>
  <div class="space-y-1.5">
    <p class="text-sm font-medium">{t("settings.libraryPath")}</p>
    <p class="text-xs text-muted-foreground">{t("settings.libraryPathHint")}</p>
    <Input
      bind:value={downloadDir}
      placeholder="./downloads"
      class="max-w-xs font-mono text-xs"
    />
  </div>

  <h2 class="text-xs font-semibold uppercase tracking-widest text-muted-foreground pt-2">{t("nav.discover")}</h2>
  <SettingRow label={t("settings.trending")} hint={t("settings.trendingHint")}>
    <NumberStepper value={trendingPerSource} min={1} max={20} onChange={(v) => (trendingPerSource = v)} />
  </SettingRow>

  <h2 class="text-xs font-semibold uppercase tracking-widest text-muted-foreground pt-2">{t("common.reader")}</h2>
  <SettingRow label={t("settings.readerMode")} hint={t("settings.readerHint")}>
    <SegmentedControl
      value={readerMode}
      options={[{ value: 'paged', label: t("common.paged") }, { value: 'scroll', label: t("common.scroll") }]}
      onChange={(v) => (readerMode = v as AppSettings['reader_mode'])}
    />
  </SettingRow>

  <h2 class="text-xs font-semibold uppercase tracking-widest text-muted-foreground pt-2">{t("settings.updates")}</h2>
  <SettingRow label={t("settings.checkUpdates")} hint={t("settings.updatesHint")}>
    <Toggle value={checkForUpdates} onChange={(v) => (checkForUpdates = v)} />
  </SettingRow>

  <Button onclick={handleSave} disabled={saving} class="gap-1.5">
    {#if saving}
      <LoaderCircle class="w-3.5 h-3.5 animate-spin" />
    {:else if saved}
      <Check class="w-3.5 h-3.5" />
    {/if}
    {saved ? t("common.saved") : t("common.save")}
  </Button>
</section>

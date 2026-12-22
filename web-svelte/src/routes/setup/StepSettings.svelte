<script lang="ts">
  import { t } from "../../lib/i18n.svelte"
  import { LoaderCircle } from '@lucide/svelte'
  import { api } from '../../lib/api'
  import type { AppSettings } from '../../lib/types'
  import Button from '../../lib/components/ui/Button.svelte'
  import Input from '../../lib/components/ui/Input.svelte'
  import SettingRow from '../../lib/components/SettingRow.svelte'
  import NumberStepper from '../../lib/components/NumberStepper.svelte'
  import Toggle from '../../lib/components/Toggle.svelte'
  import SegmentedControl from '../../lib/components/SegmentedControl.svelte'

  let { onDone }: { onDone: () => void } = $props()

  const DEFAULTS: AppSettings = {
    download_workers: 2,
    index_interval_hours: 6,
    auto_download: false,
    reader_mode: 'scroll',
    download_dir: './downloads',
    trending_per_source: 5,
    check_for_updates: false,
    backup_dir: '',
    backup_interval_hours: 24,
  }

  let workers = $state(DEFAULTS.download_workers)
  let hours = $state(DEFAULTS.index_interval_hours)
  let autoDownload = $state(DEFAULTS.auto_download)
  let readerMode = $state<AppSettings['reader_mode']>(DEFAULTS.reader_mode)
  let downloadDir = $state(DEFAULTS.download_dir)
  let loading = $state(false)

  async function save() {
    loading = true
    try {
      await api.saveSettings({
        download_workers: workers,
        index_interval_hours: hours,
        auto_download: autoDownload,
        reader_mode: readerMode,
        download_dir: downloadDir,
      })
    } finally {
      loading = false
      onDone()
    }
  }
</script>

<div class="space-y-5">
  <div class="space-y-1.5">
    <p class="text-sm font-medium">{t("settings.libraryPath")}</p>
    <p class="text-xs text-muted-foreground">{t("setup.libraryHint")}</p>
    <Input bind:value={downloadDir} placeholder="./downloads" class="font-mono text-xs" />
  </div>
  <SettingRow label={t("settings.downloadWorkers")} hint={t("settings.downloadWorkersHint")}>
    <NumberStepper value={workers} min={1} max={10} onChange={(n) => (workers = n)} />
  </SettingRow>
  <SettingRow label={t("settings.syncInterval")} hint={t("setup.intervalHint")}>
    <NumberStepper value={hours} min={1} max={24} onChange={(n) => (hours = n)} />
  </SettingRow>
  <SettingRow label={t("settings.autoDownload")} hint={t("settings.autoHint")}>
    <Toggle value={autoDownload} onChange={(v) => (autoDownload = v)} label={t("settings.autoDownload")} />
  </SettingRow>
  <SettingRow label={t("settings.readerMode")} hint={t("settings.readerHint")}>
    <SegmentedControl
      value={readerMode}
      options={[{ value: 'paged', label: t("common.paged") }, { value: 'scroll', label: t("common.scroll") }]}
      onChange={(v) => (readerMode = v as AppSettings['reader_mode'])}
    />
  </SettingRow>
  <div class="pt-2 space-y-2">
    <Button class="w-full" onclick={save} disabled={loading}>
      {#if loading}<LoaderCircle class="w-4 h-4 animate-spin mr-2" />{/if}
      {t("setup.save")}
    </Button>
    <button
      type="button"
      class="w-full text-xs text-muted-foreground hover:text-foreground transition-colors py-1"
      onclick={onDone}
    >
      {t("setup.skip")}
    </button>
  </div>
</div>

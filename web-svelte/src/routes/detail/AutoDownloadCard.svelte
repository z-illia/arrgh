<script lang="ts">
  import { t } from "../../lib/i18n.svelte"
  import { api } from '../../lib/api'
  import SettingSegmentCard from './SettingSegmentCard.svelte'
  import SegmentControl from './SegmentControl.svelte'

  let { mangaId, value }: { mangaId: string; value: boolean | null } = $props()

  // svelte-ignore state_referenced_locally
  let current = $state(value)
  const options: { label: string; v: boolean | null }[] = $derived([
    { label: t('common.global'), v: null },
    { label: t('common.always'), v: true },
    { label: t('common.never'), v: false },
  ])

  async function handleSelect(i: number) {
    const v = options[i].v
    current = v
    await api.setTitleAutoDownload(mangaId, v).catch(() => {})
  }

  const description = $derived(
    current === null
      ? t("detail.autoDefault")
      : current
        ? t("detail.autoOn")
        : t("detail.autoOff"),
  )
</script>

<SettingSegmentCard label={t("detail.autoDownload")} {description}>
  <SegmentControl
    options={options.map((o) => o.label)}
    active={options.findIndex((o) => o.v === current)}
    onSelect={handleSelect}
  />
</SettingSegmentCard>

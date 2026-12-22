<script lang="ts">
  import { t } from "../../lib/i18n.svelte"
  import { api } from '../../lib/api'
  import SettingSegmentCard from './SettingSegmentCard.svelte'
  import SegmentControl from './SegmentControl.svelte'

  let { mangaId, value }: { mangaId: string; value: string | null } = $props()

  // svelte-ignore state_referenced_locally
  let current = $state(value)
  const options: { label: string; v: string | null }[] = $derived([
    { label: t('common.global'), v: null },
    { label: t("common.paged"), v: 'paged' },
    { label: t("common.scroll"), v: 'scroll' },
  ])

  async function handleSelect(i: number) {
    const v = options[i].v
    current = v
    await api.setTitleReaderMode(mangaId, v).catch(() => {})
  }

  const description = $derived(
    current == null
      ? t("detail.readerDefault")
      : current === 'paged'
        ? t("detail.readerPaged")
        : t("detail.readerScroll"),
  )
</script>

<SettingSegmentCard label={t("detail.readerMode")} {description}>
  <SegmentControl
    options={options.map((o) => o.label)}
    active={options.findIndex((o) => o.v === current)}
    onSelect={handleSelect}
  />
</SettingSegmentCard>

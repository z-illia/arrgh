<script lang="ts">
  import { number, t } from "../../lib/i18n.svelte"
  import { Loader2 } from '@lucide/svelte'
  import Skeleton from '../../lib/components/ui/Skeleton.svelte'
  import { cn } from '../../lib/utils'
  import type { SourceInfo, SourceIssue } from '../../lib/api'
  import type { SourceProgress } from '../../lib/discover.svelte'

  let {
    sources,
    state,
    skeleton = false,
    isFetching = false,
  }: {
    sources: SourceInfo[]
    state: Map<string, SourceProgress>
    skeleton?: boolean
    isFetching?: boolean
  } = $props()

  const TITLES: Record<string, string> = { empty: "discover.statusEmpty", error: "discover.statusError", timeout: "discover.statusTimeout" }

  const ISSUES: Record<SourceIssue, string> = $derived({
    challenge_redirect: t("discover.challengeRedirect"),
    access_challenge: t("discover.accessChallenge"),
    sign_in_required: t("discover.signInRequired"),
    access_denied: t("discover.accessDenied"),
    redirect_failed: t("discover.redirectFailed"),
    timed_out: t("discover.timedOut"),
    source_unavailable: t("discover.unavailable"),
  })
  const statusOf = (key: string) => state.get(key)?.status ?? 'searching'
  const anySearching = $derived(isFetching || sources.some((s) => statusOf(s.key) === 'searching'))
  const failedSources = $derived(sources.filter(({ key }) => ['error', 'timeout'].includes(statusOf(key))))
  function failureMessage(key: string) {
    const issue = state.get(key)?.issue
    return ISSUES[issue ?? (statusOf(key) === 'timeout' ? 'timed_out' : 'source_unavailable')]
  }
</script>

<div class="space-y-4">
  <div class="rounded-lg border border-border bg-card px-4 py-3">
    <p class="flex items-center gap-1.5 text-xs font-medium text-muted-foreground uppercase tracking-wider mb-3">
      {#if anySearching}
        <Loader2 data-testid="search-spinner" class="w-3.5 h-3.5 animate-spin" />
      {/if}
      {anySearching ? t("discover.searching") : t("discover.resultsFrom")}
    </p>
    <div class="flex flex-wrap gap-2">
      {#each sources as s (s.key)}
        {@const status = statusOf(s.key)}
        {@const failed = status === 'error' || status === 'timeout'}
        <span
          data-testid={`source-pill-${s.key}`}
          title={TITLES[status] ? t(TITLES[status]) : undefined}
          class={cn(
            'flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs font-medium transition-all duration-300',
            status === 'searching' && 'border-primary/40 bg-primary/10 text-primary',
            status === 'found' && 'border-green-500/40 bg-green-500/10 text-green-400',
            status === 'empty' && 'border-border bg-muted text-muted-foreground opacity-50',
            failed && 'border-amber-500/40 bg-amber-500/10 text-amber-400',
          )}
        >
          <span
            data-testid="source-dot"
            class={cn(
              'w-1.5 h-1.5 rounded-full',
              status === 'searching' && 'bg-primary animate-pulse',
              status === 'found' && 'bg-green-400',
              status === 'empty' && 'bg-muted-foreground/40',
              failed && 'bg-amber-400',
            )}
          ></span>
          {s.label}
          {#if status === 'found'}<span class="opacity-70">· {number(state.get(s.key)?.count ?? 0)}</span>{/if}
        </span>
      {/each}
    </div>
    {#if failedSources.length}
      <ul class="mt-3 space-y-1 text-xs text-amber-400" aria-label={t("discover.sourceIssues")}>
        {#each failedSources as source (source.key)}
          <li><strong>{source.label}</strong> — {failureMessage(source.key)}</li>
        {/each}
      </ul>
    {/if}
  </div>

  {#if skeleton}
    <div data-testid="skeleton-rows" class="space-y-3">
      {#each Array.from({ length: 4 }) as _, i (i)}
        <div class="flex gap-3 rounded-lg border border-border bg-card p-3">
          <Skeleton class="w-14 shrink-0 rounded aspect-[2/3]" />
          <div class="flex-1 space-y-2">
            <Skeleton class="h-4 w-3/4" />
            <Skeleton class="h-3 w-1/4" />
            <Skeleton class="h-3 w-full" />
            <Skeleton class="h-3 w-5/6" />
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

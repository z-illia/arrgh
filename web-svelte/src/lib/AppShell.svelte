<script lang="ts">
  import { t } from "./i18n.svelte"
  import type { Snippet } from 'svelte'
  import { Home, BookOpen, Compass, Download, Settings, User, LogOut } from '@lucide/svelte'
  import { api, clearToken, getUsername, getRole, type VersionInfo } from './api'
  import { cn } from './utils'
  import { router } from './router.svelte'
  import { ROUTES } from './routes'
  import { setupDpadNav } from './dpadNav'

  let { children }: { children: Snippet } = $props()

  $effect(() => setupDpadNav())

  let version = $state<VersionInfo | null>(null)
  api.getVersion().then((v) => (version = v)).catch(() => {})

  const NAV_ITEMS = $derived([
    { label: t("nav.home"), icon: Home, path: ROUTES.home },
    { label: t("nav.library"), icon: BookOpen, path: ROUTES.library },
    { label: t("nav.discover"), icon: Compass, path: ROUTES.discover },
    { label: t("nav.downloads"), icon: Download, path: ROUTES.queue },
    { label: t("nav.settings"), icon: Settings, path: ROUTES.settings },
  ])

  function isActive(path: string) {
    return path === '/' ? router.path === '/' : router.path.startsWith(path)
  }

  function logout() {
    clearToken()
    router.navigate(ROUTES.login)
  }
</script>

<div class="flex h-full flex-col bg-background sm:flex-row">
  <aside class="order-last shrink-0 border-t border-border bg-card/80 backdrop-blur-xl sm:order-first sm:flex sm:w-52 sm:flex-col sm:border-r sm:border-t-0">
    <div class="hidden px-5 pt-5 pb-4 sm:block">
      <h1 class="text-base font-bold leading-none">*ARRgh</h1>
      <p class="text-[11px] text-muted-foreground mt-1">{t("nav.tagline")}</p>
    </div>

    <nav class="flex justify-around px-1 sm:block sm:flex-1 sm:space-y-0.5 sm:px-3">
      {#each NAV_ITEMS as item (item.path)}
        <button
          data-nav
          onclick={() => router.navigate(item.path)}
          class={cn(
            'flex min-w-0 flex-1 flex-col items-center gap-1 rounded-lg px-1 py-2 text-center text-[10px] font-medium transition-colors sm:w-full sm:flex-row sm:gap-3 sm:px-3 sm:py-2.5 sm:text-left sm:text-sm',
            isActive(item.path)
              ? 'bg-accent text-foreground'
              : 'text-muted-foreground hover:bg-accent/60 hover:text-foreground',
          )}
        >
          <item.icon class="w-[15px] h-[15px] shrink-0" />
          <span class="max-w-full break-words sm:flex-1">{item.label}</span>
        </button>
      {/each}
    </nav>

    <div class="hidden sm:block">
      <div class="flex items-center gap-2.5 border-border border-t border-b p-4">
        <div class="w-8 h-8 rounded-full bg-muted flex items-center justify-center shrink-0">
          <User class="w-4 h-4 text-muted-foreground" />
        </div>
        <div class="min-w-0 flex-1">
          <p class="text-xs font-semibold truncate">{getUsername() ?? t("nav.selfHosted")}</p>
          <p class="text-[10px] text-muted-foreground uppercase tracking-wide">
            {#if getRole() === 'admin'}
              <span class="text-primary">{t("common.admin")}</span>
            {:else}
              {t("common.member")}
            {/if}
          </p>
        </div>
        <button
          onclick={logout}
          class="w-7 h-7 flex items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-accent/60 transition-colors shrink-0"
          title={t("nav.logout")}
        >
          <LogOut class="w-3.5 h-3.5" />
        </button>
      </div>
      <div class="p-4">
        {#if version}
          {#if version.latest && version.release_url}
            <a
              href={version.release_url}
              target="_blank"
              rel="noopener noreferrer"
              class="block text-[10px] font-medium text-primary hover:text-primary/80 transition-colors text-center"
              title={t("nav.updateAvailable", { version: version.latest })}
            >
              v{version.current} ↑
            </a>
          {:else}
            <p class="text-[10px] text-muted-foreground/50 text-center">v{version.current}</p>
          {/if}
        {/if}
      </div>
    </div>
  </aside>

  <div class="flex-1 flex flex-col min-h-0 min-w-0 overflow-hidden">
    {@render children()}
  </div>
</div>

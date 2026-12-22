<script lang="ts">
  import { errorStatus } from '../../lib/apiErrors'
  import { t } from "../../lib/i18n.svelte"
  import { LoaderCircle } from '@lucide/svelte'
  import { api, setToken } from '../../lib/api'
  import Button from '../../lib/components/ui/Button.svelte'
  import Input from '../../lib/components/ui/Input.svelte'

  let { onDone }: { onDone: () => void } = $props()

  let username = $state('')
  let password = $state('')
  let confirm = $state('')
  let error = $state('')
  let loading = $state(false)

  async function handleSubmit(e: SubmitEvent) {
    e.preventDefault()
    error = ''
    if (password.length < 6) {
      error = "common.shortPassword"
      return
    }
    if (password !== confirm) {
      error = "common.passwordMismatch"
      return
    }
    loading = true
    try {
      const res = await api.register(username.trim(), password)
      setToken(res.token, res.username, res.role, res.allow_explicit)
      onDone()
    } catch (err: unknown) {
      if (errorStatus(err) === 409) error = "common.usernameTaken"
      else if (errorStatus(err) === 403) error = "setup.alreadyDone"
      else error = "setup.failed"
    } finally {
      loading = false
    }
  }
</script>

<form onsubmit={handleSubmit} class="space-y-4">
  <div class="space-y-2">
    <label for="setup-username" class="text-sm font-medium">{t("common.username")}</label>
    <Input id="setup-username" type="text" autocomplete="username" bind:value={username} placeholder={t("common.username")} required autofocus />
  </div>
  <div class="space-y-2">
    <label for="setup-password" class="text-sm font-medium">{t("common.password")}</label>
    <Input id="setup-password" type="password" autocomplete="new-password" bind:value={password} placeholder={t("setup.minPassword")} required />
  </div>
  <div class="space-y-2">
    <label for="setup-confirm" class="text-sm font-medium">{t("common.confirmPasswordTitle")}</label>
    <Input id="setup-confirm" type="password" autocomplete="new-password" bind:value={confirm} placeholder={t("setup.repeatPassword")} required />
  </div>
  {#if error}
    <p class="text-sm text-destructive">{t(error)}</p>
  {/if}
  <Button type="submit" class="w-full" disabled={loading}>
    {#if loading}<LoaderCircle class="w-4 h-4 animate-spin mr-2" />{/if}
    {t("setup.create")}
  </Button>
</form>

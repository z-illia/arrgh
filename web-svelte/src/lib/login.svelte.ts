import { applyAccountLocale, t } from "./i18n.svelte"
import { router } from './router.svelte'
import { api, setToken } from './api'
import { ROUTES } from './routes'

export class LoginStore {
  username = $state('')
  password = $state('')
  #error = $state(false)
  get error() { return this.#error ? t('auth.invalidCredentials') : '' }
  loading = $state(false)

  async submit(e: SubmitEvent) {
    e.preventDefault()
    this.#error = false
    this.loading = true
    try {
      const res = await api.login(this.username.trim(), this.password)
      setToken(res.token, res.username, res.role, res.allow_explicit)
      applyAccountLocale(res.interface_language)
      router.navigate(ROUTES.home, { replace: true })
    } catch {
      this.#error = true
    } finally {
      this.loading = false
    }
  }
}

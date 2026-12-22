import { errorKey, errorStatus } from './apiErrors'
import { t } from "./i18n.svelte"
import { api, type BackupRow } from './api'

export class BackupsStore {
  backups = $state<BackupRow[]>([])
  loading = $state(true)
  backingUp = $state(false)
  restoring = $state(false)
  #error = $state('')
  #restoreError = $state('')

  get error() { return this.#error ? t(this.#error) : '' }
  get restoreError() { return this.#restoreError ? t(this.#restoreError) : '' }

  constructor() {
    this.load()
  }

  async load() {
    this.loading = true
    try {
      this.backups = await api.listBackups()
    } catch {
      this.#error = "backup.loadFailed"
    } finally {
      this.loading = false
    }
  }

  async backupNow() {
    this.backingUp = true
    this.#error = ''
    try {
      await api.createBackup()
      await this.load()
    } catch (err: unknown) {
      this.#error = errorStatus(err) === 422 ? 'backup.unset' : 'backup.failed'
    } finally {
      this.backingUp = false
    }
  }

  async deleteBackup(filename: string) {
    try {
      await api.deleteBackup(filename)
      await this.load()
    } catch {
      this.#error = "backup.deleteFailed"
    }
  }

  async restore(filename: string) {
    this.restoring = true
    this.#restoreError = ''
    try {
      await api.restoreBackup(filename)
    } catch (err: unknown) {
      const key = errorKey(err, 'backup.restoreFailed')
      this.#restoreError = key === 'api.invalidInput' ? 'backup.restoreFailed' : key
    } finally {
      this.restoring = false
    }
  }

  async restoreUpload(file: File) {
    this.restoring = true
    this.#restoreError = ''
    try {
      await api.restoreBackupUpload(file)
    } catch (err: unknown) {
      const key = errorKey(err, 'backup.restoreFailed')
      this.#restoreError = key === 'api.invalidInput' ? 'backup.restoreFailed' : key
    } finally {
      this.restoring = false
    }
  }
}

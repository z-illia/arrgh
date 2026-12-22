import { t } from './i18n.svelte'

export class ApiError extends Error {
  constructor(readonly status: number, readonly code?: string, reason?: string) {
    super(reason ? `${status} ${reason}` : String(status))
  }
}

const statusCodes: Record<number, string> = {
  400: 'bad_request', 401: 'unauthorized', 403: 'forbidden', 404: 'not_found',
  409: 'conflict', 422: 'invalid_input', 500: 'internal_error', 502: 'upstream_unavailable',
}

const messages: Record<string, string> = {
  bad_request: 'api.invalidInput',
  unauthorized: 'api.unauthorized',
  forbidden: 'api.forbidden',
  not_found: 'api.notFound',
  conflict: 'api.conflict',
  invalid_input: 'api.invalidInput',
  upstream_unavailable: 'api.upstream',
  internal_error: 'api.internal',
  invalid_interface_language: 'api.invalidLocale',
  invalid_metadata_language: 'api.invalidMetadataLocale',
  invalid_metadata_priority: 'api.invalidMetadataPriority',
  password_too_short: 'common.shortPassword',
  invalid_backup: 'backup.invalid',
  backup_too_new: 'backup.newer',
  backup_destination_required: 'backup.unset',
  plugin_download_missing: 'plugins.downloadMissing',
  plugin_checksum_missing: 'plugins.checksumMissing',
  plugin_protocol_unsupported: 'plugins.protocolUnsupported',
  plugin_host_unreachable: 'plugins.hostUnreachable',
  plugin_checksum_mismatch: 'plugins.checksumMismatch',
  download_failed: 'queue.downloadFailed',
}

export function errorStatus(error: unknown): number {
  if (error instanceof ApiError) return error.status
  // Older server responses and consumers may only provide an HTTP status in the error text.
  const match = error instanceof Error && /^(\d{3})\b/.exec(error.message)
  return match ? Number(match[1]) : 0
}

export function messageForCode(code: string | null | undefined, fallback: string): string {
  return t(code && Object.hasOwn(messages, code) ? messages[code] : fallback)
}

export function errorKey(error: unknown, fallback = 'api.network'): string {
  if (error instanceof ApiError && error.code && Object.hasOwn(messages, error.code)) return messages[error.code]
  return messages[statusCodes[errorStatus(error)]] ?? fallback
}

export function errorText(error: unknown, fallback?: string): string {
  return t(errorKey(error, fallback))
}

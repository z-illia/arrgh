import { render, screen, waitFor } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { api } from '../../lib/api'
import { setLocale } from '../../lib/i18n.svelte'
import InterfaceLanguage from './InterfaceLanguage.svelte'

vi.mock('../../lib/api', () => ({ api: { setInterfaceLanguage: vi.fn() } }))
afterEach(() => setLocale('en'))

it('switches the existing DOM and saves the account preference', async () => {
  setLocale('en')
  vi.mocked(api.setInterfaceLanguage).mockResolvedValue({
    id: 'u', username: 'alice', role: 'member', allow_explicit: false, interface_language: 'uk',
  })
  render(InterfaceLanguage, { account: true })
  const original = screen.getByRole('combobox', { name: 'Interface language' })
  await userEvent.selectOptions(original, 'uk')
  expect(screen.getByRole('combobox', { name: 'Мова інтерфейсу' })).toBe(original)
  expect(api.setInterfaceLanguage).toHaveBeenCalledWith('uk')
})

it('can translate the login before authentication and rolls back a failed account save', async () => {
  setLocale('en')
  const guest = render(InterfaceLanguage)
  await userEvent.selectOptions(screen.getByRole('combobox'), 'uk')
  expect(screen.getByRole('combobox', { name: 'Мова інтерфейсу' })).toBeInTheDocument()
  guest.unmount()

  vi.mocked(api.setInterfaceLanguage).mockRejectedValueOnce(new Error())
  render(InterfaceLanguage, { account: true })
  await userEvent.selectOptions(screen.getByRole('combobox'), 'en')
  await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Не вдалося зберегти'))
  expect(screen.getByRole('combobox')).toHaveValue('uk')
})

import { render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { api } from '../../lib/api'
import MetadataPreferencesSection from './MetadataPreferencesSection.svelte'

vi.mock('../../lib/api', () => ({
  api: {
    getMetadataPreferences: vi.fn(),
    saveMetadataPreferences: vi.fn(),
  },
}))

it('loads the default priority and saves the preferred language and reordered fallback', async () => {
  vi.mocked(api.getMetadataPreferences).mockResolvedValue({
    preferred_metadata_language: null,
    metadata_language_priority: ['uk', 'ru', 'en', 'ja'],
  })
  vi.mocked(api.saveMetadataPreferences).mockImplementation(async (preferences) => preferences)
  const user = userEvent.setup()

  render(MetadataPreferencesSection)
  const preferred = await screen.findByRole('textbox', { name: 'Preferred metadata language' })
  const priority = screen.getByRole('textbox', { name: /Language priority/ })
  expect(priority).toHaveValue('uk, ru, en, ja')

  await user.type(preferred, 'ja')
  await user.clear(priority)
  await user.type(priority, 'uk, en, ru')
  await user.click(screen.getByRole('button', { name: 'Save metadata preferences' }))

  expect(api.saveMetadataPreferences).toHaveBeenCalledWith({
    preferred_metadata_language: 'ja',
    metadata_language_priority: ['uk', 'en', 'ru'],
  })
  expect(await screen.findByRole('status')).toHaveTextContent('Saved')
})

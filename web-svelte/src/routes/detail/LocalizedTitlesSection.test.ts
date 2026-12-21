import { render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import type { Title } from '../../lib/types'
import LocalizedTitlesSection from './LocalizedTitlesSection.svelte'

it('chooses an alias as display title and edits its language', async () => {
  const user = userEvent.setup()
  const onSelect = vi.fn()
  const onEdit = vi.fn()
  const onRemove = vi.fn()
  const manga = {
    title: 'Library title',
    localized_titles: [{
      id: 'alias-1',
      alias: 'Українська назва',
      language: null,
      source: 'mangaupdates',
      is_original: false,
      user_managed: false,
    }],
  } as Title
  render(LocalizedTitlesSection, { manga, pending: false, error: '', onSelect, onEdit, onRemove })

  await user.selectOptions(screen.getByRole('combobox', { name: 'Display title' }), 'alias-1')
  expect(onSelect).toHaveBeenCalledWith({ mode: 'alias', alias_id: 'alias-1' })

  const language = screen.getByRole('textbox', { name: 'Language' })
  await user.type(language, 'uk')
  await user.click(screen.getByRole('button', { name: 'Save' }))
  expect(onEdit).toHaveBeenCalledWith('alias-1', 'uk')

  await user.click(screen.getByRole('button', { name: 'Remove alias Українська назва' }))
  expect(onRemove).toHaveBeenCalledWith('Українська назва')
})

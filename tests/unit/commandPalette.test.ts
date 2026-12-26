import { Archive } from 'lucide-react'
import { describe, expect, it } from 'vitest'

import { matchCommands, type PaletteCommand } from '@/features/palette/commands'

const command = (group: PaletteCommand['group'], label: string): PaletteCommand => ({
  id: `${group}:${label}`,
  label,
  group,
  icon: Archive,
  run: () => undefined,
})

const COMMANDS = [
  command('Actions', 'New message'),
  command('Actions', 'Reply'),
  command('Actions', 'Archive'),
  command('Actions', 'Search'),
  command('Mailboxes', 'Inbox'),
  command('Mailboxes', 'Archive'),
  command('Mailboxes', 'Receipts'),
]

const ids = (query: string) => matchCommands(COMMANDS, query).map((each) => each.id)

describe('what the palette offers', () => {
  it('offers everything, in its own order, before anything is typed', () => {
    expect(ids('')).toEqual(COMMANDS.map((each) => each.id))
  })

  it('puts the action before the mailbox of the same name', () => {
    expect(ids('archive')).toEqual(['Actions:Archive', 'Mailboxes:Archive'])
  })

  it('never splits a group in two', () => {
    // "arch" is in Archive twice, and inside Search. Ranked flat, the Archive mailbox would come
    // between the two actions and the Actions heading would be drawn twice.
    expect(ids('arch')).toEqual(['Actions:Archive', 'Actions:Search', 'Mailboxes:Archive'])
  })

  it('puts the mailboxes first when one of them is the better match', () => {
    // "in" starts Inbox; no action's name has a word that starts with it.
    expect(ids('in')[0]).toBe('Mailboxes:Inbox')
  })

  it('offers nothing for a word nothing contains', () => {
    expect(ids('zzz')).toEqual([])
  })
})

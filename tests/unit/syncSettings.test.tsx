import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { SyncSettings } from '@/features/settings/SyncSettings'
import { inWords } from '@/features/settings/syncDifferences'
import * as carry from '@/lib/carry'
import type { SyncStatus } from '@/lib/generated/SyncStatus'
import { ToastProvider } from '@/ui'

/**
 * The Sync page: which question it asks when, and what it sends to the core.
 *
 * The exchange itself is tested in Rust. What can go wrong here is quieter: turning Sync on over
 * somebody's settings instead of asking for their code, or joining without having asked which
 * side counts.
 */

vi.mock('@/lib/carry')
vi.mock('@/app/queries', () => ({
  useAccounts: () => ({
    data: [
      { id: 1, email: 'me@example.org', displayName: 'Home' },
      { id: 2, email: 'work@example.org', displayName: 'Work' },
    ],
  }),
}))
vi.mock('@/features/accounts/AccountAssistant', () => ({
  AccountAssistant: ({ open, email }: { open: boolean; email?: string }) =>
    open ? <p>Signing in to {email}</p> : null,
}))

const CODE = '0123-4567-89AB-CDEF-GHJK-MNPQ'
const OFF: SyncStatus = {
  accountId: null,
  lastSynced: null,
  trouble: null,
  computers: [],
  accountsElsewhere: [],
  foundIn: [],
}
const ON: SyncStatus = {
  ...OFF,
  accountId: 1,
  lastSynced: 1_798_502_400_000,
  computers: [
    { id: 'b', name: 'ROG', platform: 'windows', isThisOne: true },
    { id: 'a', name: 'Studio', platform: 'mac', isThisOne: false },
  ],
}

const core = vi.mocked(carry)

async function show(status: SyncStatus) {
  core.carryStatus.mockResolvedValue(status)
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ToastProvider>
        <SyncSettings />
      </ToastProvider>
    </QueryClientProvider>,
  )
  await screen.findByText(/Sync keeps your account names/)
  return userEvent.setup()
}

beforeEach(() => {
  core.onSyncStatus.mockResolvedValue(() => undefined)
  for (const command of [
    core.carryEnter,
    core.carryForgetComputer,
    core.carryNotHere,
    core.carryNow,
    core.carryTurnOff,
  ]) {
    command.mockResolvedValue()
  }
})

afterEach(() => {
  vi.resetAllMocks()
})

describe('turning Sync on', () => {
  it('shows the new code once, to be written down', async () => {
    core.carryTurnOn.mockResolvedValue(CODE)
    const user = await show(OFF)

    await user.selectOptions(screen.getByLabelText('Keep them in'), 'work@example.org')
    await user.click(screen.getByRole('button', { name: 'Turn On…' }))

    expect(core.carryTurnOn).toHaveBeenCalledExactlyOnceWith(2, false)
    const sheet = await screen.findByRole('dialog', { name: 'Your recovery code' })
    expect(within(sheet).getByText(CODE)).toBeVisible()
  })

  it('asks for the code where another computer was first, and replaces nothing', async () => {
    core.carryTurnOn.mockRejectedValue({ code: 'alreadyThere', message: 'Already there.' })
    const user = await show(OFF)

    await user.click(screen.getByRole('button', { name: 'Turn On…' }))

    expect(await screen.findByRole('dialog', { name: 'Type the recovery code' })).toBeVisible()
    expect(core.carryTurnOn).toHaveBeenCalledExactlyOnceWith(1, false)
  })

  it('replaces them only when it was asked to twice', async () => {
    core.carryTurnOn.mockResolvedValue(CODE)
    const user = await show({ ...OFF, foundIn: [2] })

    await user.click(screen.getByRole('button', { name: 'Use These Settings…' }))
    await user.click(await screen.findByRole('button', { name: 'I No Longer Have the Code…' }))
    expect(core.carryTurnOn).not.toHaveBeenCalled()

    await user.click(await screen.findByRole('button', { name: 'Replace' }))
    expect(core.carryTurnOn).toHaveBeenCalledExactlyOnceWith(2, true)
    expect(await screen.findByText(CODE)).toBeVisible()
  })

  it('says why it did not work', async () => {
    core.carryTurnOn.mockRejectedValue({
      code: 'place',
      message: 'Could not reach the mail server.',
    })
    const user = await show(OFF)

    await user.click(screen.getByRole('button', { name: 'Turn On…' }))
    expect(await screen.findByText('Could not reach the mail server.')).toBeVisible()
  })
})

describe('joining the other computers', () => {
  const typeTheCode = async (user: Awaited<ReturnType<typeof show>>) => {
    await user.click(screen.getByRole('button', { name: 'Use These Settings…' }))
    await user.type(await screen.findByLabelText('Recovery code'), CODE)
    await user.click(screen.getByRole('button', { name: 'Continue' }))
  }

  it('asks nothing when nothing is different', async () => {
    core.carryPeek.mockResolvedValue([])
    const user = await show({ ...OFF, foundIn: [2] })
    await typeTheCode(user)

    await waitFor(() => {
      expect(core.carryEnter).toHaveBeenCalledExactlyOnceWith(2, CODE, 'theirs')
    })
  })

  it.each([
    ['theirs', null],
    ['ours', 'Use the settings from this PC'],
  ] as const)('shows what is different first, and does as it is told: %s', async (side, choice) => {
    core.carryPeek.mockResolvedValue([{ key: 'pref/theme', theirs: 'dark', ours: 'light' }])
    const user = await show({ ...OFF, foundIn: [2] })
    await typeTheCode(user)

    const row = await screen.findByRole('row', { name: /Theme/ })
    expect(
      within(row)
        .getAllByRole('cell')
        .map((cell) => cell.textContent),
    ).toEqual(['Dark', 'Light'])
    expect(core.carryEnter).not.toHaveBeenCalled()

    if (choice !== null) await user.click(screen.getByLabelText(choice))
    await user.click(screen.getByRole('button', { name: 'Continue' }))
    expect(core.carryEnter).toHaveBeenCalledExactlyOnceWith(2, CODE, side)
  })

  it('stays open with the reason when the code is wrong', async () => {
    core.carryPeek.mockRejectedValue({
      code: 'wrongCode',
      message: 'That code does not open the settings in this account.',
    })
    const user = await show({ ...OFF, foundIn: [2] })
    await typeTheCode(user)

    expect(await screen.findByText(/That code does not open/)).toBeVisible()
    expect(screen.getByLabelText('Recovery code')).toHaveValue(CODE)
    expect(core.carryEnter).not.toHaveBeenCalled()
  })
})

describe('while Sync is on', () => {
  it('lists the computers, and offers to remove only the others', async () => {
    const user = await show(ON)

    expect(screen.getByText('This PC')).toBeVisible()
    expect(screen.queryByRole('button', { name: /Remove ROG/ })).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Remove Studio from the list' }))
    expect(core.carryForgetComputer).toHaveBeenCalledExactlyOnceWith('a')
  })

  it('offers the accounts of the other computers', async () => {
    const elsewhere = { address: 'far@example.org', name: 'Far', provider: 'google' }
    const user = await show({ ...ON, accountsElsewhere: [elsewhere] })

    await user.click(screen.getByRole('button', { name: 'Sign in to far@example.org' }))
    expect(screen.getByText('Signing in to far@example.org')).toBeVisible()
    await user.click(screen.getByRole('button', { name: 'Do not use far@example.org on this PC' }))
    expect(core.carryNotHere).toHaveBeenCalledExactlyOnceWith('far@example.org')
  })

  it('asks for the new code when another computer has made one', async () => {
    const trouble = { code: 'otherCode', message: 'Another computer has made a new code.' }
    const user = await show({ ...ON, trouble })

    expect(screen.getByText(trouble.message)).toBeVisible()
    await user.click(screen.getByRole('button', { name: 'Type the Code…' }))
    expect(await screen.findByRole('dialog', { name: 'Type the recovery code' })).toBeVisible()
  })

  it.each([
    [false, 'Your other computers go on using it.'],
    [true, /will have nothing to sync with/],
  ])('turns off, and removes the copy only when told to: %s', async (remove, hint) => {
    const user = await show(ON)

    await user.click(screen.getByRole('button', { name: 'Turn Off…' }))
    const sheet = await screen.findByRole('dialog', { name: 'Turn Sync off?' })
    if (remove) await user.click(within(sheet).getByRole('checkbox'))
    expect(within(sheet).getByText(hint)).toBeVisible()

    await user.click(within(sheet).getByRole('button', { name: 'Turn Off' }))
    expect(core.carryTurnOff).toHaveBeenCalledExactlyOnceWith(remove)
  })
})

describe('the backup', () => {
  it('is not saved under a password that is short or was mistyped', async () => {
    core.carryBackupSave.mockResolvedValue(true)
    const user = await show(OFF)

    await user.click(screen.getByRole('button', { name: 'Save…' }))
    const sheet = await screen.findByRole('dialog', { name: 'Save a backup' })
    const save = within(sheet).getByRole('button', { name: 'Save…' })
    await user.type(within(sheet).getByLabelText('Password'), 'correct horse')
    await user.type(within(sheet).getByLabelText('Password again'), 'correct hors')
    expect(save).toBeDisabled()

    await user.type(within(sheet).getByLabelText('Password again'), 'e')
    await user.click(save)
    expect(core.carryBackupSave).toHaveBeenCalledExactlyOnceWith('correct horse')
  })

  it('stays open when the password does not open it', async () => {
    core.carryBackupPick.mockResolvedValue('C:\\backup.halcyonsettings')
    core.carryBackupRestore.mockRejectedValue({
      code: 'wrongPassword',
      message: 'The password does not open this file.',
    })
    const user = await show(OFF)

    await user.click(screen.getByRole('button', { name: 'Choose File…' }))
    await user.type(await screen.findByLabelText('Password'), 'x')
    await user.click(screen.getByRole('button', { name: 'Use Backup' }))
    expect(core.carryBackupRestore).toHaveBeenCalledExactlyOnceWith(
      'C:\\backup.halcyonsettings',
      'x',
    )
    expect(await screen.findByText('The password does not open this file.')).toBeVisible()
  })
})

describe('a difference in words', () => {
  it.each([
    [
      'account/me@example.org',
      { name: 'Home' },
      { name: 'Private' },
      'Name of me@example.org',
      'Home',
      'Private',
    ],
    [
      'signature/me@example.org',
      { html: '<p>Best wishes,<br>Ada <b>L.</b></p><p>Example</p>' },
      { html: '<img src="x">' },
      'Signature of me@example.org',
      'Best wishes, Ada L. Example',
      'A picture',
    ],
    [
      'notify/me@example.org',
      { enabled: false },
      { enabled: true, vipOnly: true, sound: true },
      'Notifications of me@example.org',
      'Off',
      'Only from VIPs, with sound',
    ],
    [
      'role/a%2Fb@example.org/trash',
      { path: 'Old' },
      { path: 'Gone' },
      'Used as Bin in a/b@example.org',
      'Old',
      'Gone',
    ],
    ['flag/red', 'Today', 'Now', 'Name of the red flag', 'Today', 'Now'],
    ['vip/ada@example.org', 'vip', 'blocked', 'ada@example.org', 'VIP', 'Blocked'],
    [
      'rule/1',
      { name: 'Shops', enabled: true },
      { name: 'Shops', enabled: false },
      'Rule “Shops”',
      'On',
      'Off',
    ],
    ['pref/undoSeconds', 0, 30, 'Undo Send', 'Off', '30 seconds'],
    ['pref/photos', true, false, 'Contact photos', 'On', 'Off'],
  ])('%s', (key, theirs, ours, what, theirWords, ourWords) => {
    expect(inWords({ key, theirs, ours })).toEqual({
      key,
      what,
      theirs: theirWords,
      ours: ourWords,
    })
  })
})

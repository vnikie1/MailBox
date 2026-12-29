import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { AutoDeleteSheet } from '@/features/organise/AutoDeleteSheet'
import { AutoDeleteSettings } from '@/features/settings/AutoDeleteSettings'
import {
  fromField,
  helpersInWords,
  lastInWords,
  nextInWords,
  othersInWords,
  timeOfDay,
  when,
} from '@/features/settings/autoDeleteWords'
import * as core from '@/lib/autodelete'
import type { AutoDeleteStatus } from '@/lib/generated/AutoDeleteStatus'
import { ToastProvider } from '@/ui'

/**
 * The Auto-Delete page and the question in the message menu: what they say, and what they send.
 *
 * What goes and what stays is tested in Rust. What can go wrong here deletes mail as well: listing
 * everybody at a provider without having asked, or switching a long list on without a word.
 */

vi.mock('@/lib/autodelete')
vi.mock('@/lib/carry', () => ({ onSyncStatus: () => Promise.resolve(() => undefined) }))
vi.mock('@/app/queries', () => ({
  useAccounts: () => ({
    data: [
      { id: 1, email: 'me@example.org', displayName: 'Home', provider: 'google', color: null },
      { id: 2, email: 'old@localhost', displayName: 'Archive', provider: 'local', color: null },
      { id: 3, email: 'work@example.org', displayName: 'Work', provider: 'yahoo', color: null },
    ],
  }),
}))

const OFF: AutoDeleteStatus = {
  accountId: 1,
  enabled: false,
  hours: 24,
  times: [420, 1260],
  every: null,
  senders: [{ pattern: 'example.com', reach: 'domain', ignoresKept: false }],
  keep: ['your order'],
  nextRun: null,
  lastRun: null,
  lastRunBy: null,
  lastMoved: 0,
  trouble: null,
  isRetrying: false,
  isRunning: false,
  helpers: [],
  waitsForSync: false,
}

const mocked = vi.mocked(core)

function show(what: React.ReactNode) {
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <ToastProvider>{what}</ToastProvider>
    </QueryClientProvider>,
  )
  return userEvent.setup()
}

async function open(status: AutoDeleteStatus = OFF) {
  mocked.autoDeleteStatus.mockImplementation((accountId) =>
    Promise.resolve({ ...status, accountId }),
  )
  const user = show(<AutoDeleteSettings />)
  await screen.findByRole('heading', { name: 'Senders' })
  return user
}

beforeEach(() => {
  mocked.onAutoDeleteChanged.mockResolvedValue(() => undefined)
  mocked.autoDeleteActivity.mockResolvedValue([])
  for (const command of [
    mocked.autoDeleteSetEnabled,
    mocked.autoDeleteSetTimes,
    mocked.autoDeleteIgnoreKept,
    mocked.autoDeleteRemove,
    mocked.autoDeleteKeepAdd,
    mocked.autoDeleteKeepRemove,
    mocked.autoDeleteFromSenders,
  ]) {
    command.mockResolvedValue()
  }
})

afterEach(() => {
  vi.clearAllMocks()
})

describe('the page', () => {
  it('switches the account that is shown, and offers no archive', async () => {
    const user = await open()
    const account = screen.getByRole('combobox', { name: 'Account' })
    expect(within(account).getAllByRole('option')).toHaveLength(2)

    await user.selectOptions(account, 'work@example.org')
    await user.click(
      await screen.findByRole('checkbox', {
        name: 'Delete mail from chosen senders automatically',
      }),
    )
    expect(mocked.autoDeleteSetEnabled).toHaveBeenCalledWith(3, true)
  })

  it('asks before it lists everybody at a provider', async () => {
    mocked.autoDeleteAdd.mockImplementation((_, text, sure) =>
      Promise.resolve({ outcome: sure ? 'added' : 'shared', pattern: text }),
    )
    const user = await open()

    await user.type(screen.getByRole('textbox', { name: 'New sender' }), 'gmail.com{Enter}')
    const sheet = await screen.findByRole('dialog', {
      name: 'Delete mail from everybody at gmail.com?',
    })
    expect(mocked.autoDeleteAdd).toHaveBeenCalledExactlyOnceWith(1, 'gmail.com', false)

    await user.click(within(sheet).getByRole('button', { name: 'Add gmail.com' }))
    await waitFor(() => {
      expect(mocked.autoDeleteAdd).toHaveBeenLastCalledWith(1, 'gmail.com', true)
    })
  })

  it('says why a sender was not taken, and leaves it to be corrected', async () => {
    mocked.autoDeleteAdd.mockRejectedValue({
      code: 'invalid',
      message: '“hello” is not an email address or a domain.',
    })
    const user = await open()
    const field = screen.getByRole('textbox', { name: 'New sender' })
    await user.type(field, 'hello{Enter}')

    expect(await screen.findByText('“hello” is not an email address or a domain.')).toBeVisible()
    expect(field).toHaveValue('hello')
  })

  it('changes one of the times and leaves the others as they are', async () => {
    const user = await open({ ...OFF, every: 60 })

    await user.selectOptions(
      screen.getByRole('combobox', { name: 'Delete mail that arrived' }),
      'At any time',
    )
    expect(mocked.autoDeleteSetTimes).toHaveBeenLastCalledWith(1, {
      hours: null,
      times: [420, 1260],
      every: 60,
    })

    await waitFor(() => {
      expect(screen.getByRole('combobox', { name: 'And every' })).toBeEnabled()
    })
    await user.selectOptions(screen.getByRole('combobox', { name: 'And every' }), 'No interval')
    expect(mocked.autoDeleteSetTimes).toHaveBeenLastCalledWith(1, {
      hours: 24,
      times: [420, 1260],
      every: null,
    })
  })

  it('shows what another computer has set, though the list does not have it', async () => {
    await open({ ...OFF, hours: 48, every: 90 })
    expect(screen.getByRole('combobox', { name: 'Delete mail that arrived' })).toHaveDisplayValue(
      'In the last 48 hours',
    )
    expect(screen.getByRole('combobox', { name: 'And every' })).toHaveDisplayValue('90 minutes')
  })

  it('shows what would go before anything does', async () => {
    mocked.autoDeletePreview.mockResolvedValue([
      { id: 1, from: 'News', subject: 'Offers', receivedAt: 1, stays: null },
      { id: 2, from: 'News', subject: 'Your order', receivedAt: 1, stays: 'keepWord' },
    ])
    mocked.autoDeleteRun.mockResolvedValue(1)
    const user = await open()

    await user.click(screen.getByRole('button', { name: 'See What Would Go…' }))
    const sheet = await screen.findByRole('dialog', { name: 'What would go' })
    expect(await within(sheet).findByText('Stays: a word in the subject')).toBeVisible()
    expect(within(sheet).getByText(/^1 of 2 would go to the Bin now/)).toBeVisible()
    expect(mocked.autoDeleteRun).not.toHaveBeenCalled()

    await user.click(within(sheet).getByRole('button', { name: 'Move to Bin' }))
    expect(await screen.findByText('One message moved to the Bin.')).toBeVisible()
    expect(mocked.autoDeleteRun).toHaveBeenCalledExactlyOnceWith(1)
  })

  it('says what a pasted list left out', async () => {
    mocked.autoDeleteAddList.mockResolvedValue({
      added: 2,
      leftOut: ['“*.com” would match almost every sender.'],
    })
    const user = await open()
    await user.click(screen.getByRole('button', { name: 'Add Several…' }))
    await user.type(screen.getByRole('textbox', { name: 'Senders, one in each line' }), 'a.org')
    await user.click(
      within(screen.getByRole('dialog', { name: 'Add several senders' })).getByRole('button', {
        name: 'Add',
      }),
    )

    expect(await screen.findByRole('dialog', { name: '2 added' })).toBeVisible()
    expect(screen.getByText('“*.com” would match almost every sender.')).toBeVisible()
  })
})

describe('what the page says', () => {
  const now = new Date(2026, 11, 29, 21, 30)
  const at = (hour: number, minute = 0) => new Date(2026, 11, 29, hour, minute).getTime()
  const on: AutoDeleteStatus = { ...OFF, enabled: true, nextRun: at(22) }

  it('has one sentence for what happens next', () => {
    for (const [status, sentence] of [
      [{ ...on, senders: [] }, 'Add a sender below to begin.'],
      [OFF, 'Off. Nothing is deleted by itself.'],
      [{ ...on, times: [] }, 'Choose at least one time, or an interval.'],
      [on, `Next run today at 10:00 PM.`],
      [{ ...on, nextRun: at(21, 29) }, 'The next run is about to start.'],
      [{ ...on, nextRun: at(21, 40), isRetrying: true }, `Trying again today at 9:40 PM.`],
      [{ ...on, isRunning: true }, 'Looking for mail to delete…'],
      [
        { ...on, helpers: [{ name: 'Studio', hasTheJob: true }] },
        '“Studio” is doing this now. This PC takes over when it stops.',
      ],
      [
        { ...on, helpers: [{ name: 'Studio', hasTheJob: true }], waitsForSync: true },
        'Waiting for Sync, because another computer may be doing this. Run Now works meanwhile.',
      ],
    ] satisfies [AutoDeleteStatus, string][]) {
      expect(nextInWords(status, now)).toBe(sentence)
    }
  })

  it('says how the last run went, and where', () => {
    expect(lastInWords(on, now)).toBeNull()
    const ran = { ...on, lastRun: at(21) }
    expect(lastInWords(ran, now)).toBe(`Last run today at 9:00 PM: nothing to move.`)
    expect(lastInWords({ ...ran, lastMoved: 3 }, now)).toBe(
      `Last run today at 9:00 PM: 3 messages moved to the Bin.`,
    )
    expect(lastInWords({ ...ran, lastRunBy: 'Studio' }, now)).toBe(
      `Last run today at 9:00 PM, on “Studio”.`,
    )
  })

  it('says that only one computer does it, where this one has the job', () => {
    const helped = { ...on, helpers: [{ name: 'Studio', hasTheJob: false }] }
    expect(helpersInWords(helped)).toBe(
      'Only one computer does this at a time. “Studio” takes over when Halcyon is closed here.',
    )
    expect(helpersInWords(on)).toBeNull()
    expect(helpersInWords({ ...helped, enabled: false })).toBeNull()
  })

  it('names the day a run was on', () => {
    expect(when(new Date(2026, 11, 28, 7).getTime(), now)).toBe('yesterday at 7:00 AM')
    expect(when(new Date(2026, 11, 30, 7).getTime(), now)).toBe('tomorrow at 7:00 AM')
    expect(when(new Date(2026, 11, 24, 0, 5).getTime(), now)).toBe('on 24 Dec at 12:05 AM')
    expect(timeOfDay(1260)).toBe('9:00 PM')
  })

  it('reads a time field as it was written', () => {
    expect(fromField('07:05')).toBe(425)
    expect(fromField('')).toBeNull()
  })
})

describe('the question in the message menu', () => {
  const offer = {
    accountId: 1,
    address: 'news@example.net',
    domain: 'example.net',
    isListed: false,
  }

  it('lists one address or everybody there, and says whom else that switches on', async () => {
    mocked.autoDeleteOffer.mockResolvedValue([offer])
    mocked.autoDeleteStatus.mockResolvedValue(OFF)
    const close = vi.fn()
    const user = show(<AutoDeleteSheet messageIds={[7]} onClose={close} />)

    const sheet = await screen.findByRole('dialog', {
      name: 'Delete mail from news@example.net automatically?',
    })
    expect(within(sheet).getByText(othersInWords(1, 'me@example.org'))).toBeVisible()
    expect(within(sheet).getByRole('radio', { name: 'This address only' })).toBeChecked()
    await user.click(within(sheet).getByRole('radio', { name: 'Everybody at example.net' }))
    await user.click(within(sheet).getByRole('button', { name: 'Add Sender' }))
    await waitFor(() => {
      expect(close).toHaveBeenCalled()
    })
    expect(mocked.autoDeleteFromSenders).toHaveBeenCalledExactlyOnceWith(1, ['example.net'])
  })

  it('does not offer everybody where anybody can have an address', async () => {
    mocked.autoDeleteOffer.mockResolvedValue([{ ...offer, domain: null }])
    mocked.autoDeleteStatus.mockResolvedValue({ ...OFF, enabled: true })
    const user = show(<AutoDeleteSheet messageIds={[7]} onClose={vi.fn()} />)

    const sheet = await screen.findByRole('dialog')
    expect(within(sheet).queryByRole('radio')).toBeNull()
    expect(within(sheet).queryByText(/switches it on/)).toBeNull()

    await user.click(within(sheet).getByRole('button', { name: 'Add Sender' }))
    await waitFor(() => {
      expect(mocked.autoDeleteFromSenders).toHaveBeenCalledExactlyOnceWith(1, ['news@example.net'])
    })
  })

  it('takes several senders by their addresses, each in its own account', async () => {
    mocked.autoDeleteOffer.mockResolvedValue([
      offer,
      { ...offer, accountId: 3, address: 'ads@example.com' },
      { ...offer, address: 'known@example.com', isListed: true },
    ])
    mocked.autoDeleteStatus.mockResolvedValue({ ...OFF, enabled: true })
    const user = show(<AutoDeleteSheet messageIds={[7, 8, 9]} onClose={vi.fn()} />)

    await screen.findByRole('dialog', {
      name: 'Delete mail from these 2 senders automatically?',
    })
    await user.click(screen.getByRole('button', { name: 'Add These Senders' }))
    await waitFor(() => {
      expect(mocked.autoDeleteFromSenders).toHaveBeenCalledTimes(2)
    })
    expect(mocked.autoDeleteFromSenders).toHaveBeenCalledWith(1, ['news@example.net'])
    expect(mocked.autoDeleteFromSenders).toHaveBeenCalledWith(3, ['ads@example.com'])
  })
})

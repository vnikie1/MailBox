import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'

import type * as Ipc from '@/lib/ipc'
import type { AddedAccount } from '@/lib/generated/AddedAccount'
import type { ProviderInfo } from '@/lib/generated/ProviderInfo'
import type { ProviderPage } from '@/lib/generated/ProviderPage'
import { ToastProvider } from '@/ui'

/**
 * Google's browser sign-in, for the build that ships.
 *
 * Google has not verified Halcyon's sign-in application and will not without an assessment
 * bought every year, which was declined on 2026-11-26. So two things are true of every browser
 * sign-in for good. Google shows "Google hasn't verified this app" first, with the way past it
 * behind a link marked "unsafe". And only a hundred people will ever get through: the next one
 * is shown an error page of Google's, and Halcyon is told nothing.
 *
 * These are the two answers. The warning is shown before the browser opens, a screen at a time,
 * each with a picture of Google's page and the thing to press marked on it. And a sign-in that
 * does not finish, for whatever reason, lands on the app password.
 */

const AFTER_FAILED = 'Google limits how many people can sign in to an app it has not verified.'

const google: ProviderInfo = {
  id: 'google',
  displayName: 'Google',
  authKind: 'oAuth2',
  needsManualSetup: false,
  setupNote: 'Sign in happens in your browser.',
  setupUrl: null,
  needsOauthClient: false,
  requiresClientSecret: true,
  appPassword: {
    note: 'An app password is not your Google password.',
    steps: [
      {
        text: 'Create an app password.',
        picture: 'googleAppPasswordCreate',
        link: null,
        aside: null,
      },
      { text: 'Paste the 16 letters here.', picture: null, link: null, aside: null },
    ],
    afterFailedSignIn: AFTER_FAILED,
    offeredFirst: false,
    imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.gmail.com', port: 587, security: 'startTls' },
  },
  signInWarning: {
    heading: "Google hasn't verified this app",
    explanation: 'That is expected.',
    steps: [
      { text: 'Choose your account.', picture: 'googleAccount', link: null, aside: null },
      { text: 'Click Advanced.', picture: 'googleWarning', link: null, aside: null },
      {
        text: 'Click "Go to Halcyon (unsafe)".',
        picture: 'googleAdvanced',
        link: null,
        aside: null,
      },
    ],
  },
  helpUrl: 'https://halcyon.unikie1.com/gmail.html',
}

// The sign-in waits, as the core's does, until something ends it.
let endWait: ((code: string) => void) | null = null
const addOauth = vi.fn(
  () =>
    new Promise<AddedAccount>((_, reject) => {
      endWait = (code) => {
        reject(Object.assign(new Error(`The sign-in ended: ${code}.`), { code }))
      }
    }),
)
const cancel = vi.fn(() => {
  endWait?.('cancelled')
  return Promise.resolve()
})
const openSetup = vi.fn<(provider: string, page?: ProviderPage) => Promise<void>>(() =>
  Promise.resolve(),
)

vi.mock('@/lib/ipc', async (importOriginal) => ({
  ...(await importOriginal<typeof Ipc>()),
  accountAddOauth: () => addOauth(),
  oauthCancel: () => cancel(),
  accountDiscover: () => Promise.resolve(null),
  providerOpenSetup: (provider: string, page?: ProviderPage) => openSetup(provider, page),
}))

vi.mock('@/features/accounts/queries', () => ({
  useProviders: () => ({ data: [google] }),
}))

afterEach(() => {
  addOauth.mockClear()
  cancel.mockClear()
  openSetup.mockClear()
  endWait = null
})

/** Google chosen and an address typed: the first screen that explains the warning. */
async function reachNotice() {
  const { AccountAssistant } = await import('@/features/accounts/AccountAssistant')
  render(
    <ToastProvider>
      {/* First run, where the assistant has no Cancel of its own and nowhere else to go. */}
      <AccountAssistant open firstRun onOpenChange={() => undefined} />
    </ToastProvider>,
  )

  await userEvent.click(screen.getByRole('radio', { name: /Google/ }))
  await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
  await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
  await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
}

/** Every screen of the warning read, with the browser open and Halcyon waiting for it. */
async function reachBrowser() {
  await reachNotice()
  await userEvent.click(screen.getByRole('button', { name: 'Next' }))
  await userEvent.click(screen.getByRole('button', { name: 'Next' }))
  await userEvent.click(screen.getByRole('button', { name: 'Continue to Google' }))
  await waitFor(() => {
    expect(addOauth).toHaveBeenCalledTimes(1)
  })
}

/** Which of the provider's screens is drawn on this one, by its name. */
function pictured(): string | null {
  return document.querySelector('[data-picture]')?.getAttribute('data-picture') ?? null
}

describe('before the browser opens on Google’s sign-in', () => {
  it('names the warning in Google’s words, and shows each screen with what to press', async () => {
    await reachNotice()

    expect(
      screen.getByRole('heading', { name: 'Before You Sign In to Google' }),
    ).toBeInTheDocument()
    // Named in words before it is drawn, with the reason.
    expect(
      screen.getByText(/shows a warning: “Google hasn't verified this app”\. That is expected\./),
    ).toBeInTheDocument()

    const screens = [
      ['Step 1 of 3', 'Choose your account.', 'googleAccount'],
      ['Step 2 of 3', 'Click Advanced.', 'googleWarning'],
      ['Step 3 of 3', 'Click "Go to Halcyon (unsafe)".', 'googleAdvanced'],
    ] as const

    for (const [count, text, picture] of screens) {
      expect(screen.getByText(count)).toBeInTheDocument()
      expect(screen.getByText(text)).toBeInTheDocument()
      expect(pictured()).toBe(picture)

      if (count !== 'Step 3 of 3') {
        await userEvent.click(screen.getByRole('button', { name: 'Next' }))
      }
    }

    // Reading all of it has opened nothing.
    expect(addOauth).not.toHaveBeenCalled()
  })

  it('opens the browser only after the last screen, on the button that says so', async () => {
    await reachNotice()

    // Not on the first screen, under any name.
    expect(screen.queryByRole('button', { name: 'Continue to Google' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Continue' })).not.toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Next' }))
    await userEvent.click(screen.getByRole('button', { name: 'Next' }))
    expect(addOauth).not.toHaveBeenCalled()

    // Named for where it goes: the one Continue that leaves the app.
    expect(screen.queryByRole('button', { name: 'Next' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Continue to Google' }))

    await waitFor(() => {
      expect(addOauth).toHaveBeenCalledTimes(1)
    })
    expect(screen.getByText(/Finish signing in with your browser/)).toBeInTheDocument()
    // And says, while it waits, that an error page is not the end of the road.
    expect(
      screen.getByText(/shows an error instead of its sign-in, press Cancel/),
    ).toBeInTheDocument()
  })

  it('offers the way in that has no warning, and the full instructions, on every screen', async () => {
    await reachNotice()

    await userEvent.click(screen.getByRole('button', { name: 'Full Instructions' }))
    expect(openSetup).toHaveBeenCalledWith('google', 'help')

    await userEvent.click(screen.getByRole('button', { name: 'Next' }))
    await userEvent.click(screen.getByRole('button', { name: 'Use an App Password Instead' }))

    // The other guide, from its own beginning.
    expect(
      screen.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeInTheDocument()
    expect(screen.getByText('Step 1 of 2')).toBeInTheDocument()
    // Chosen, so nothing is said about a sign-in that failed.
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    expect(addOauth).not.toHaveBeenCalled()

    // And the way back comes here again, not to the browser.
    await userEvent.click(screen.getByRole('button', { name: 'Sign In with Google Instead' }))
    expect(
      screen.getByRole('heading', { name: 'Before You Sign In to Google' }),
    ).toBeInTheDocument()
    expect(addOauth).not.toHaveBeenCalled()
  })

  it('goes back a screen at a time, and then to the address', async () => {
    await reachNotice()
    await userEvent.click(screen.getByRole('button', { name: 'Next' }))

    await userEvent.click(screen.getByRole('button', { name: 'Back' }))
    expect(screen.getByText('Step 1 of 3')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Back' }))
    expect(screen.getByLabelText('Email Address')).toHaveValue('ada@gmail.com')
  })
})

describe('a Google sign-in that does not finish', () => {
  it('lands on the app password when it is cancelled, and says why that may be', async () => {
    await reachBrowser()

    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(cancel).toHaveBeenCalledTimes(1)
    const reason = await screen.findByRole('status')
    expect(reason).toHaveTextContent('The Google sign-in was cancelled.')
    expect(reason).toHaveTextContent(AFTER_FAILED)

    // At the beginning of how to make one: this is somebody who has never seen it.
    expect(
      screen.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeInTheDocument()
    expect(screen.getByText('Step 1 of 2')).toBeInTheDocument()
    expect(pictured()).toBe('googleAppPasswordCreate')
    // What happened is said once, by the step. Not a second time in red.
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()

    // The reason stays while the pages are turned, to the box.
    await userEvent.click(screen.getByRole('button', { name: 'Next' }))
    expect(screen.getByRole('status')).toHaveTextContent('The Google sign-in was cancelled.')
    expect(screen.getByLabelText('App Password')).toBeInTheDocument()
  })

  it.each([
    ['timedOut', 'The Google sign-in was not finished.'],
    ['refused', 'Google turned the sign-in down.'],
    ['browser', 'Halcyon could not open your browser.'],
  ])('lands there too when it ends as %s', async (code, lead) => {
    await reachBrowser()

    endWait?.(code)

    const reason = await screen.findByRole('status')
    expect(reason).toHaveTextContent(lead)
    expect(reason).toHaveTextContent(AFTER_FAILED)
    expect(
      screen.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeInTheDocument()
  })

  it('can be tried again from there, one press from the browser this time', async () => {
    await reachBrowser()
    endWait?.('timedOut')
    await screen.findByRole('status')

    await userEvent.click(screen.getByRole('button', { name: 'Sign In with Google Instead' }))

    // The pictures have been seen. The warning opens on its last screen, not its first.
    expect(screen.getByText('Step 3 of 3')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Continue to Google' }))

    await waitFor(() => {
      expect(addOauth).toHaveBeenCalledTimes(2)
    })
  })

  it('stays a plain failure when there is no connection, which no password gets round', async () => {
    await reachBrowser()

    endWait?.('network')

    expect(await screen.findByRole('alert')).toHaveTextContent('The sign-in ended: network.')
    // On the address, where it can be tried again. Not on the app password.
    expect(screen.getByLabelText('Email Address')).toHaveValue('ada@gmail.com')
    expect(screen.queryByText(/Step \d of \d/)).not.toBeInTheDocument()
  })
})

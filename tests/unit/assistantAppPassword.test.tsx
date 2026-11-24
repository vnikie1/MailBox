import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'

import type * as Ipc from '@/lib/ipc'
import type { DiagnosticReport } from '@/lib/generated/DiagnosticReport'
import type { ProviderInfo } from '@/lib/generated/ProviderInfo'
import { ToastProvider } from '@/ui'

/**
 * A Google account added with an app password. docs/05 §2's third mitigation.
 *
 * Google's browser sign-in is capped at a hundred users for an application it has not verified,
 * and the assistant sent every Gmail address to it. These drive the way round through the sheet
 * itself, because the part that can go wrong is what is sent to the core: the account has to be
 * an Other account on Google's servers, or nothing downstream treats it as Gmail.
 */

const NOTE = 'Google takes an app password here, not your Google password.'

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
    note: NOTE,
    imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.gmail.com', port: 587, security: 'startTls' },
  },
}

const other: ProviderInfo = {
  id: 'other',
  displayName: 'Other Mail Account',
  authKind: 'password',
  needsManualSetup: true,
  setupNote: null,
  setupUrl: null,
  needsOauthClient: false,
  requiresClientSecret: false,
  appPassword: null,
}

const REFUSED: DiagnosticReport = {
  ok: false,
  imap: [],
  smtp: [],
  summary: 'Google did not accept that password.',
}

let providers: ProviderInfo[] = [google, other]

const test = vi.fn<(request: Ipc.TestRequest) => Promise<DiagnosticReport>>(() =>
  Promise.resolve(REFUSED),
)
const openSetup = vi.fn<(provider: string, appPassword?: boolean) => Promise<void>>(() =>
  Promise.resolve(),
)
const discover = vi.fn<(email: string) => Promise<null>>(() => Promise.resolve(null))

vi.mock('@/lib/ipc', async (importOriginal) => ({
  ...(await importOriginal<typeof Ipc>()),
  accountTest: (request: Ipc.TestRequest) => test(request),
  accountDiscover: (email: string) => discover(email),
  providerOpenSetup: (provider: string, appPassword?: boolean) => openSetup(provider, appPassword),
}))

vi.mock('@/features/accounts/queries', () => ({
  useProviders: () => ({ data: providers }),
}))

afterEach(() => {
  test.mockClear()
  openSetup.mockClear()
  discover.mockClear()
  providers = [google, other]
})

async function open() {
  const { AccountAssistant } = await import('@/features/accounts/AccountAssistant')
  render(
    <ToastProvider>
      <AccountAssistant open onOpenChange={() => undefined} />
    </ToastProvider>,
  )
}

/** Google, its address step, and then its app password. */
async function chooseAppPassword() {
  await open()
  await userEvent.click(screen.getByRole('radio', { name: /Google/ }))
  await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
  await userEvent.click(screen.getByRole('button', { name: 'Use an App Password Instead' }))
}

describe('a Google account with an app password', () => {
  it('is offered on the address step, and says what an app password is', async () => {
    await chooseAppPassword()

    expect(screen.getByRole('heading', { name: 'Add Your Google Account' })).toBeInTheDocument()
    expect(screen.getByLabelText('App Password')).toBeInTheDocument()
    expect(screen.getByText(NOTE)).toBeInTheDocument()
  })

  it('is tested as an Other account on Google’s servers, with no server form', async () => {
    await chooseAppPassword()

    await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
    await userEvent.type(screen.getByLabelText('App Password'), 'abcd efgh ijkl mnop')
    await userEvent.click(screen.getByRole('button', { name: 'Continue' }))

    await waitFor(() => {
      expect(test).toHaveBeenCalledTimes(1)
    })
    expect(test).toHaveBeenCalledWith({
      email: 'ada@gmail.com',
      provider: 'other',
      password: 'abcd efgh ijkl mnop',
      imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
      smtp: { host: 'smtp.gmail.com', port: 587, security: 'starttls' },
    })
    // Straight to the report: the servers were never a question.
    expect(screen.queryByText('Incoming (IMAP)')).not.toBeInTheDocument()
    expect(await screen.findByRole('heading', { name: 'Could Not Connect' })).toBeInTheDocument()
  })

  it('does not look the address up, which would send it back to the browser', async () => {
    await chooseAppPassword()

    await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
    // Past the half-second debounce the lookup waits behind.
    await new Promise((resolve) => setTimeout(resolve, 700))

    expect(discover).not.toHaveBeenCalled()
    expect(screen.getByLabelText('App Password')).toBeInTheDocument()
  })

  it('opens the page that makes one, by name and never by address', async () => {
    await chooseAppPassword()

    await userEvent.click(screen.getByRole('button', { name: 'Open in browser' }))

    // The provider and the kind. Which address that is belongs to the core.
    expect(openSetup).toHaveBeenCalledWith('google', true)
  })

  it('can be swapped back for the browser sign-in', async () => {
    await chooseAppPassword()

    await userEvent.click(screen.getByRole('button', { name: 'Sign In with Google Instead' }))

    expect(screen.queryByLabelText('App Password')).not.toBeInTheDocument()
    expect(screen.getByText('Sign in happens in your browser.')).toBeInTheDocument()
  })

  it('is the way out on the provider step when the build has no sign-in application', async () => {
    providers = [{ ...google, needsOauthClient: true }, other]
    await open()

    await userEvent.click(screen.getByRole('radio', { name: /Google/ }))
    expect(screen.getByRole('button', { name: 'Continue' })).toBeDisabled()

    await userEvent.click(screen.getByRole('button', { name: 'Use an App Password Instead' }))

    expect(screen.getByLabelText('App Password')).toBeInTheDocument()
    // No way back to a browser sign-in that cannot work in this build.
    expect(
      screen.queryByRole('button', { name: 'Sign In with Google Instead' }),
    ).not.toBeInTheDocument()
  })

  it('is not offered by a provider with no such route', async () => {
    providers = [{ ...google, appPassword: null }, other]
    await open()

    await userEvent.click(screen.getByRole('radio', { name: /Google/ }))
    await userEvent.click(screen.getByRole('button', { name: 'Continue' }))

    expect(
      screen.queryByRole('button', { name: 'Use an App Password Instead' }),
    ).not.toBeInTheDocument()
  })
})

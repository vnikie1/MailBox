import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'

import type * as Ipc from '@/lib/ipc'
import type { AppPasswordRoute } from '@/lib/generated/AppPasswordRoute'
import type { DiagnosticReport } from '@/lib/generated/DiagnosticReport'
import type { ProviderInfo } from '@/lib/generated/ProviderInfo'
import type { ProviderPage } from '@/lib/generated/ProviderPage'
import { ToastProvider } from '@/ui'

/**
 * A Google account added with an app password. docs/05 §2's third mitigation.
 *
 * Google's browser sign-in is capped at a hundred users for an application it has not verified,
 * and the assistant sent every Gmail address to it. These drive the way round through the sheet
 * itself, because the part that can go wrong is what is sent to the core: the account has to be
 * an Other account on Google's servers, or nothing downstream treats it as Gmail.
 *
 * Since 2026-11-26 the password has a step of its own, which says how to make one in order.
 * Before that it was a box on the address step with one paragraph under it.
 */

const NOTE = 'An app password is not your Google password.'
const UNAVAILABLE = 'If Google still has no app passwords page for your account.'

const ROUTE: AppPasswordRoute = {
  note: NOTE,
  steps: [
    {
      text: 'Turn on 2-Step Verification.',
      link: { page: 'twoStepVerification', label: 'Open 2-Step Verification' },
    },
    {
      text: 'Create an app password and name it Halcyon.',
      link: { page: 'appPassword', label: 'Open App Passwords' },
    },
    { text: 'Paste the 16 letters below.', link: null },
  ],
  unavailable: UNAVAILABLE,
  afterFailedSignIn: 'Google limits how many people can sign in.',
  offeredFirst: false,
  imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
  smtp: { host: 'smtp.gmail.com', port: 587, security: 'startTls' },
}

/** Google with somebody's own sign-in application: no warning step, so the choice is made on the
 *  address step. The warning step has its own file. */
const google: ProviderInfo = {
  id: 'google',
  displayName: 'Google',
  authKind: 'oAuth2',
  needsManualSetup: false,
  setupNote: 'Sign in happens in your browser.',
  setupUrl: null,
  needsOauthClient: false,
  requiresClientSecret: true,
  appPassword: ROUTE,
  signInWarning: null,
  helpUrl: 'https://halcyon.unikie1.com/gmail.html',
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
  signInWarning: null,
  helpUrl: null,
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
const openSetup = vi.fn<(provider: string, page?: ProviderPage) => Promise<void>>(() =>
  Promise.resolve(),
)
const discover = vi.fn<(email: string) => Promise<null>>(() => Promise.resolve(null))

vi.mock('@/lib/ipc', async (importOriginal) => ({
  ...(await importOriginal<typeof Ipc>()),
  accountTest: (request: Ipc.TestRequest) => test(request),
  accountDiscover: (email: string) => discover(email),
  providerOpenSetup: (provider: string, page?: ProviderPage) => openSetup(provider, page),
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

/** Google, its address step, and the app password chosen there. */
async function chooseAppPassword() {
  await open()
  await userEvent.click(screen.getByRole('radio', { name: /Google/ }))
  await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
  await userEvent.click(screen.getByRole('button', { name: 'Use an App Password Instead' }))
}

/** The same, with an address typed and the step that asks for the password reached. */
async function reachAppPassword() {
  await chooseAppPassword()
  await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
  await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
}

describe('a Google account with an app password', () => {
  it('is chosen on the address step, which says the password comes next', async () => {
    await chooseAppPassword()

    expect(screen.getByRole('heading', { name: 'Add Your Google Account' })).toBeInTheDocument()
    // No box yet: a password asked for here had one paragraph to explain it.
    expect(screen.queryByLabelText('App Password')).not.toBeInTheDocument()
    expect(screen.getByText(/shows how to make an app password/)).toBeInTheDocument()
  })

  it('has a step that says how to make one, in order, above the box', async () => {
    await reachAppPassword()

    expect(
      screen.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeInTheDocument()
    expect(screen.getByText(NOTE)).toBeInTheDocument()

    const steps = within(
      screen.getByRole('list', { name: 'How to make an app password' }),
    ).getAllByRole('listitem')
    expect(steps.map((step) => step.textContent)).toEqual([
      'Turn on 2-Step Verification.Open 2-Step Verification',
      'Create an app password and name it Halcyon.Open App Passwords',
      'Paste the 16 letters below.',
    ])

    expect(screen.getByLabelText('App Password')).toBeInTheDocument()
    // And what it means when Google has no such page.
    expect(screen.getByText(UNAVAILABLE)).toBeInTheDocument()
    // Nothing brought the user here but their own choice, so there is nothing to explain.
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
  })

  it('is tested as an Other account on Google’s servers, with no server form', async () => {
    await reachAppPassword()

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

  it('comes back to the box after a refused password, with the password still in it', async () => {
    await reachAppPassword()

    await userEvent.type(screen.getByLabelText('App Password'), 'not the one')
    await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
    await userEvent.click(await screen.findByRole('button', { name: 'Try Again' }))

    expect(screen.getByLabelText('App Password')).toHaveValue('not the one')
  })

  it('does not look the address up, which would send it back to the browser', async () => {
    await chooseAppPassword()

    await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
    // Past the half-second debounce the lookup waits behind.
    await new Promise((resolve) => setTimeout(resolve, 700))

    expect(discover).not.toHaveBeenCalled()
    expect(screen.getByText(/shows how to make an app password/)).toBeInTheDocument()
  })

  it('opens each page by name and never by address', async () => {
    await reachAppPassword()

    await userEvent.click(screen.getByRole('button', { name: 'Open 2-Step Verification' }))
    await userEvent.click(screen.getByRole('button', { name: 'Open App Passwords' }))
    await userEvent.click(screen.getByRole('button', { name: 'Full Instructions' }))

    // The provider and the page. Which address that is belongs to the core.
    expect(openSetup.mock.calls).toEqual([
      ['google', 'twoStepVerification'],
      ['google', 'appPassword'],
      ['google', 'help'],
    ])
  })

  it('can be swapped back for the browser sign-in, from either step', async () => {
    await chooseAppPassword()
    await userEvent.click(screen.getByRole('button', { name: 'Sign In with Google Instead' }))
    expect(screen.getByText('Sign in happens in your browser.')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Use an App Password Instead' }))
    await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
    await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
    await userEvent.click(screen.getByRole('button', { name: 'Sign In with Google Instead' }))

    // Back on the address step, on the browser's side of it. Not in the browser.
    expect(screen.queryByLabelText('App Password')).not.toBeInTheDocument()
    expect(screen.getByText('Sign in happens in your browser.')).toBeInTheDocument()
    expect(screen.getByLabelText('Email Address')).toHaveValue('ada@gmail.com')
  })

  it('is the way out on the provider step when the build has no sign-in application', async () => {
    providers = [{ ...google, needsOauthClient: true }, other]
    await open()

    await userEvent.click(screen.getByRole('radio', { name: /Google/ }))
    expect(screen.getByRole('button', { name: 'Continue' })).toBeDisabled()

    await userEvent.click(screen.getByRole('button', { name: 'Use an App Password Instead' }))
    await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
    // No way back to a browser sign-in that cannot work in this build, on this step...
    expect(
      screen.queryByRole('button', { name: 'Sign In with Google Instead' }),
    ).not.toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Continue' }))

    expect(screen.getByLabelText('App Password')).toBeInTheDocument()
    // ...or on this one.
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

describe('with the switch thrown, so that the app password is offered first', () => {
  // `GOOGLE_OFFERS_FIRST` in the core. The position that ships when Google's count of people
  // signed in through the browser nears its cap of a hundred.

  it('takes a Google account to the app password without being asked', async () => {
    providers = [{ ...google, appPassword: { ...ROUTE, offeredFirst: true } }, other]
    await open()

    await userEvent.click(screen.getByRole('radio', { name: /Google/ }))
    await userEvent.click(screen.getByRole('button', { name: 'Continue' }))
    await userEvent.type(screen.getByLabelText('Email Address'), 'ada@gmail.com')
    await userEvent.click(screen.getByRole('button', { name: 'Continue' }))

    expect(
      screen.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeInTheDocument()
    // The browser sign-in is second, not gone.
    expect(screen.getByRole('button', { name: 'Sign In with Google Instead' })).toBeInTheDocument()
  })
})

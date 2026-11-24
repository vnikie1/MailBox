import { describe, expect, it } from 'vitest'

import {
  INITIAL,
  canContinue,
  looksLikeEmail,
  reduce,
  titleFor,
  type AssistantState,
} from '@/features/accounts/model'
import type { DiagnosticReport } from '@/lib/generated/DiagnosticReport'
import type { ProviderInfo } from '@/lib/generated/ProviderInfo'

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
    note: 'Google takes an app password here, not your Google password.',
    imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.gmail.com', port: 587, security: 'startTls' },
  },
}

const icloud: ProviderInfo = {
  id: 'icloud',
  displayName: 'iCloud',
  authKind: 'password',
  needsManualSetup: false,
  setupNote: 'iCloud needs an app-specific password.',
  setupUrl: 'https://appleid.apple.com/account/manage',
  needsOauthClient: false,
  requiresClientSecret: false,
  appPassword: null,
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

function report(ok: boolean): DiagnosticReport {
  return {
    ok,
    imap: [
      {
        name: 'Sign in',
        status: ok ? 'passed' : 'failed',
        detail: ok ? 'Signed in.' : 'Rejected.',
        remedy: ok ? null : 'Check the password.',
        serverSaid: null,
        elapsedMs: 4,
      },
    ],
    smtp: [],
    summary: ok ? 'Connected.' : 'Check the password.',
  }
}

/** Walks the flow up to a filled-in identity step for the given provider. */
function atIdentity(provider: ProviderInfo, password = 'app-specific-pw'): AssistantState {
  let state = reduce(INITIAL, { type: 'pickProvider', provider })
  state = reduce(state, { type: 'continue' })
  state = reduce(state, { type: 'edit', field: 'email', value: 'ada@example.test' })
  if (provider.authKind === 'password') {
    state = reduce(state, { type: 'edit', field: 'password', value: password })
  }
  return state
}

describe('email shape', () => {
  it('accepts the addresses people actually have', () => {
    expect(looksLikeEmail('ada@example.test')).toBe(true)
    expect(looksLikeEmail('ada.lovelace+mail@sub.example.co.uk')).toBe(true)
    // A quoted local part may contain an @; splitting on the first would break it.
    expect(looksLikeEmail('"a@b"@example.test')).toBe(true)
  })

  it('rejects what cannot be a mail domain', () => {
    expect(looksLikeEmail('ada')).toBe(false)
    expect(looksLikeEmail('ada@')).toBe(false)
    expect(looksLikeEmail('@example.test')).toBe(false)
    // No dot means no domain to look up, and probing "localhost" would reach a machine the
    // user never named.
    expect(looksLikeEmail('ada@localhost')).toBe(false)
  })
})

describe('the assistant flow', () => {
  it('starts on the provider step and cannot continue without a choice', () => {
    expect(INITIAL.step).toBe('provider')
    expect(canContinue(INITIAL)).toBe(false)
  })

  it('refuses to continue with a provider whose sign-in application is not set up', () => {
    // Otherwise the browser opens onto a Google error page, which reads as the app being
    // broken rather than unconfigured.
    const unconfigured = { ...google, needsOauthClient: true }
    const state = reduce(INITIAL, { type: 'pickProvider', provider: unconfigured })

    expect(canContinue(state)).toBe(false)
  })

  it('asks an OAuth account for no password at all', () => {
    // There is nothing for the user to type, and a password box would invite them to type
    // their Google password into an app that must never see it.
    const state = atIdentity(google)

    expect(state.password).toBe('')
    expect(canContinue(state)).toBe(true)
  })

  it('will not continue past identity without a password for a password account', () => {
    let state = reduce(INITIAL, { type: 'pickProvider', provider: icloud })
    state = reduce(state, { type: 'continue' })
    state = reduce(state, { type: 'edit', field: 'email', value: 'ada@icloud.test' })

    expect(canContinue(state)).toBe(false)

    state = reduce(state, { type: 'edit', field: 'password', value: 'abcd-efgh-ijkl-mnop' })
    expect(canContinue(state)).toBe(true)
  })

  it('skips the server form when the servers are already known', () => {
    // Asking a Gmail user for an IMAP hostname the app already has is the thing the
    // provider picker exists to avoid.
    const state = reduce(atIdentity(icloud), { type: 'continue' })

    expect(state.step).toBe('testing')
  })

  it('shows the server form for a provider whose servers are unknown', () => {
    const state = reduce(atIdentity(other), { type: 'continue' })

    expect(state.step).toBe('servers')
    // Prefilled with the conventional ports rather than left blank.
    expect(state.imap?.port).toBe(993)
    expect(state.smtp?.port).toBe(587)
    expect(canContinue(state)).toBe(false)
  })

  it('shows the server form when the servers were only guessed', () => {
    // A probed result is a guess with a TCP handshake behind it. The user should see it
    // before the app tries to sign in with it.
    let state = atIdentity(other)
    state = reduce(state, {
      type: 'discovered',
      discovery: {
        imap: { host: 'imap.example.test', port: 993, security: 'tls' },
        smtp: { host: 'smtp.example.test', port: 587, security: 'startTls' },
        source: 'probe',
        explanation: 'Guessed from the domain name.',
        needsConfirmation: true,
        suggestedProvider: null,
      },
    })

    expect(reduce(state, { type: 'continue' }).step).toBe('servers')
    // And prefilled from what was found, in the form the core takes back.
    expect(state.imap?.host).toBe('imap.example.test')
    expect(state.smtp?.security).toBe('starttls')
  })

  it('switches provider when the domain turns out to be hosted by one', () => {
    // A custom domain on Google rejects passwords. Leaving the user on a password form
    // produces a failure with no explanation.
    let state = atIdentity(other)
    state = reduce(state, {
      type: 'discovered',
      provider: google,
      discovery: {
        imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
        smtp: { host: 'smtp.gmail.com', port: 587, security: 'startTls' },
        source: 'autoconfig',
        explanation: 'Published by the mail domain itself.',
        needsConfirmation: false,
        suggestedProvider: 'google',
      },
    })

    expect(state.provider?.id).toBe('google')
    expect(reduce(state, { type: 'continue' }).step).toBe('testing')
    // Google's own servers, not Other's defaults or the lookup's.
    expect(state.imap).toBeNull()
    expect(state.smtp).toBeNull()
  })

  it("keeps iCloud's own servers for a custom domain, whatever a lookup finds", () => {
    // M26 in the 2026-11-14 audit. ada@example.test is on iCloud Custom Email Domain; the
    // domain's DNS points somewhere else, and the password went there.
    let state = atIdentity(icloud)
    state = reduce(state, {
      type: 'discovered',
      discovery: {
        imap: { host: 'mail.example.test', port: 993, security: 'tls' },
        smtp: { host: 'mail.example.test', port: 587, security: 'startTls' },
        source: 'srvRecord',
        explanation: "Found in the domain's DNS records.",
        needsConfirmation: true,
        suggestedProvider: null,
      },
    })

    expect(state.provider?.id).toBe('icloud')
    expect(state.imap).toBeNull()
    expect(state.smtp).toBeNull()
    expect(reduce(state, { type: 'continue' }).step).toBe('testing')
  })

  it('clears server fields when the provider changes', () => {
    // Carrying imap.gmail.com into a Yahoo account is a confusing failure that looks like
    // the app being wrong about the user's own provider.
    let state = reduce(atIdentity(other), {
      type: 'editServer',
      which: 'imap',
      patch: { host: 'imap.old.test' },
    })
    state = reduce(state, { type: 'pickProvider', provider: icloud })

    expect(state.imap).toBeNull()
    expect(state.discovery).toBeNull()
  })
})

describe('an app password in place of the browser sign-in', () => {
  // docs/05 §2's third mitigation. Google caps an unverified application at a hundred users for
  // life, and until this existed the assistant sent every Gmail address to that sign-in.

  /** Google chosen, on the address step, then the app password asked for. */
  function withAppPassword(): AssistantState {
    return reduce(atIdentity(google), { type: 'useAppPassword', other })
  }

  it('becomes a password account on the provider’s own servers', () => {
    const state = withAppPassword()

    // Saved as Other, which is what everything that looks for Gmail by its host expects.
    expect(state.provider?.id).toBe('other')
    expect(state.appPasswordFor?.id).toBe('google')
    // The servers come from the provider's route, in the form the core takes back.
    expect(state.imap).toEqual({ host: 'imap.gmail.com', port: 993, security: 'tls' })
    expect(state.smtp).toEqual({ host: 'smtp.gmail.com', port: 587, security: 'starttls' })
    // The address already typed is kept.
    expect(state.email).toBe('ada@example.test')
  })

  it('asks for the password, and for no servers', () => {
    let state = withAppPassword()
    expect(canContinue(state)).toBe(false)

    state = reduce(state, { type: 'edit', field: 'password', value: 'abcd efgh ijkl mnop' })
    expect(canContinue(state)).toBe(true)
    // Other normally stops at the server form. These servers are not a question.
    expect(reduce(state, { type: 'continue' }).step).toBe('testing')
  })

  it('is not undone by a lookup that says the address is Google’s', () => {
    // The lookup's answer for a Gmail address is "switch to Google", which is the choice the
    // user has just made the other way. One in flight when the button is pressed lands here.
    const state = reduce(withAppPassword(), {
      type: 'discovered',
      provider: google,
      discovery: {
        imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
        smtp: { host: 'smtp.gmail.com', port: 587, security: 'startTls' },
        source: 'known',
        explanation: "Halcyon knows this provider's servers.",
        needsConfirmation: false,
        suggestedProvider: 'google',
      },
    })

    expect(state.provider?.id).toBe('other')
    expect(state.appPasswordFor?.id).toBe('google')
    expect(state.imap?.host).toBe('imap.gmail.com')
  })

  it('still says whose account it is', () => {
    expect(titleFor(withAppPassword())).toBe('Add Your Google Account')
  })

  it('can be swapped back for the browser sign-in', () => {
    const state = reduce(withAppPassword(), { type: 'useBrowserSignIn' })

    expect(state.provider?.id).toBe('google')
    expect(state.appPasswordFor).toBeNull()
    // Google's own servers again, which the core supplies.
    expect(state.imap).toBeNull()
    expect(state.smtp).toBeNull()
    expect(state.step).toBe('identity')
  })

  it('goes back to the tile that was chosen, not to Other', () => {
    const state = reduce(withAppPassword(), { type: 'back' })

    expect(state.step).toBe('provider')
    expect(state.provider?.id).toBe('google')
    expect(state.appPasswordFor).toBeNull()
  })

  it('is forgotten when another provider is picked', () => {
    const state = reduce(withAppPassword(), { type: 'pickProvider', provider: icloud })

    expect(state.appPasswordFor).toBeNull()
    expect(state.imap).toBeNull()
  })

  it('is reachable from the provider step, where a build with no application is stuck', () => {
    // Continue is disabled for a provider with no sign-in application, so the address step —
    // and the button on it — cannot be reached. An app password needs no application.
    const stuck = reduce(INITIAL, {
      type: 'pickProvider',
      provider: { ...google, needsOauthClient: true },
    })
    expect(canContinue(stuck)).toBe(false)

    const state = reduce(stuck, { type: 'useAppPassword', other })
    expect(state.step).toBe('identity')
    expect(state.provider?.id).toBe('other')
  })

  it('is not offered by a provider that has no such route', () => {
    // iCloud's password *is* an app password; Microsoft takes none.
    const state = atIdentity(icloud)

    expect(reduce(state, { type: 'useAppPassword', other })).toBe(state)
  })

  it('keeps the route through a failed test, so the password can be corrected', () => {
    let state = reduce(withAppPassword(), { type: 'edit', field: 'password', value: 'wrong' })
    state = reduce(state, { type: 'tested', report: report(false) })
    state = reduce(state, { type: 'continue' })

    expect(state.step).toBe('identity')
    expect(state.appPasswordFor?.id).toBe('google')
    expect(state.imap?.host).toBe('imap.gmail.com')
    expect(state.password).toBe('wrong')
  })
})

describe('the report step', () => {
  it('goes back to the fields on a failure, keeping the password', () => {
    // Retyping a 16-character app-specific password after a server-name typo is the kind
    // of small cruelty that makes people give up on an app.
    const tested = reduce(atIdentity(icloud), { type: 'tested', report: report(false) })
    expect(tested.step).toBe('report')

    const retry = reduce(tested, { type: 'continue' })
    expect(retry.step).toBe('identity')
    expect(retry.password).toBe('app-specific-pw')
    expect(retry.report).toBeNull()
  })

  it('moves on only when the test passed', () => {
    const tested = reduce(atIdentity(icloud), { type: 'tested', report: report(true) })

    expect(reduce(tested, { type: 'continue' }).step).toBe('done')
  })

  it('names the outcome in the title rather than saying "Report"', () => {
    const failed = reduce(atIdentity(icloud), { type: 'tested', report: report(false) })
    const passed = reduce(atIdentity(icloud), { type: 'tested', report: report(true) })

    expect(titleFor(failed)).toBe('Could Not Connect')
    expect(titleFor(passed)).toBe('Account Ready')
    expect(titleFor(INITIAL)).toContain('Provider')
  })

  it('puts a failure back on a step the user can act on, never on the spinner', () => {
    // Being stranded on "Checking the Connection" with an error underneath is the worst of
    // both: nothing is happening and there is no way forward.
    const testing = reduce(atIdentity(icloud), { type: 'continue' })
    expect(testing.step).toBe('testing')

    const failed = reduce(testing, { type: 'failed', message: 'The network is unreachable.' })

    expect(failed.step).toBe('identity')
    expect(failed.error).toBe('The network is unreachable.')
    expect(failed.busy).toBe(false)
  })
})

describe('resetting', () => {
  it('drops the password and the report', () => {
    // The sheet resets on close, so reopening it never flashes the last attempt's
    // credential or its diagnostic report.
    const used = reduce(atIdentity(icloud), { type: 'tested', report: report(false) })
    const reset = reduce(used, { type: 'reset' })

    expect(reset).toEqual(INITIAL)
    expect(reset.password).toBe('')
    expect(reset.report).toBeNull()
  })
})

describe('busy', () => {
  it('blocks every step while work is in flight', () => {
    // Double-submitting a sign-in opens two browser windows and two loopback listeners.
    const busy = { ...atIdentity(icloud), busy: true }

    expect(canContinue(busy)).toBe(false)
  })
})

describe('titles', () => {
  it('does not say "Other Mail Account Account"', () => {
    // The obvious template — `Add Your ${displayName} Account` — produces exactly that for
    // the one provider whose name already ends in the word. Seen in the running app, not
    // in any test, which is the Phase 2 and 3 lesson again.
    const state = reduce(INITIAL, { type: 'pickProvider', provider: other })

    expect(titleFor(reduce(state, { type: 'continue' }))).toBe('Add a Mail Account')
  })

  it('still names the provider for everyone else', () => {
    const state = reduce(INITIAL, { type: 'pickProvider', provider: icloud })

    expect(titleFor(reduce(state, { type: 'continue' }))).toBe('Add Your iCloud Account')
  })
})

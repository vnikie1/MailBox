import { describe, expect, it } from 'vitest'

import {
  INITIAL,
  accountShape,
  appPasswordRoute,
  canContinue,
  currentWalk,
  looksLikeEmail,
  reduce,
  signsInWithBrowser,
  titleFor,
  type AssistantState,
} from '@/features/accounts/model'
import type { AppPasswordRoute } from '@/lib/generated/AppPasswordRoute'
import type { DiagnosticReport } from '@/lib/generated/DiagnosticReport'
import type { ProviderInfo } from '@/lib/generated/ProviderInfo'

/** The app password guide: two screens at Google, then the one with the box. */
const ROUTE: AppPasswordRoute = {
  note: 'An app password is not your Google password.',
  steps: [
    {
      text: 'Turn on 2-Step Verification.',
      picture: 'googleTwoStep',
      link: { page: 'twoStepVerification', label: 'Open 2-Step Verification' },
      aside: null,
    },
    {
      text: 'Create an app password and name it Halcyon.',
      picture: 'googleAppPasswordCreate',
      link: { page: 'appPassword', label: 'Open App Passwords' },
      aside: 'If Google still has no app passwords page for your account.',
    },
    { text: 'Paste the 16 letters here.', picture: null, link: null, aside: null },
  ],
  afterFailedSignIn: 'Google limits how many people can sign in to an app it has not verified.',
  offeredFirst: false,
  imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
  smtp: { host: 'smtp.gmail.com', port: 587, security: 'startTls' },
}

/** How many times Continue is pressed on the app password guide before the box is showing. */
const TO_THE_BOX = ROUTE.steps.length - 1

/** Google signed in to with somebody's own sign-in application: no warning to explain. */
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

/**
 * Google as the build that ships has it: its own application, which Google has not verified.
 * The guide to the warning is two screens here, which is enough to have a first and a last.
 */
const shipped: ProviderInfo = {
  ...google,
  signInWarning: {
    heading: "Google hasn't verified this app",
    explanation: 'That is expected.',
    steps: [
      { text: 'Click Advanced.', picture: 'googleWarning', link: null, aside: null },
      {
        text: 'Click "Go to Halcyon (unsafe)".',
        picture: 'googleAdvanced',
        link: null,
        aside: null,
      },
    ],
  },
}
/** The same build with the switch thrown: the app password offered first. */
const switched: ProviderInfo = { ...shipped, appPassword: { ...ROUTE, offeredFirst: true } }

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
  signInWarning: null,
  helpUrl: null,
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

/** Presses Continue a number of times. */
function continued(state: AssistantState, times: number): AssistantState {
  let next = state
  for (let press = 0; press < times; press += 1) next = reduce(next, { type: 'continue' })
  return next
}

describe('an app password in place of the browser sign-in', () => {
  // docs/05 §2's third mitigation. Google caps an unverified application at a hundred users for
  // life, and until this existed the assistant sent every Gmail address to that sign-in.

  /** Google chosen, on the address step, then the app password asked for. */
  function withAppPassword(): AssistantState {
    return reduce(atIdentity(google), { type: 'useAppPassword' })
  }

  /** The same, on the first screen of the guide to making one. */
  function atAppPassword(): AssistantState {
    return reduce(withAppPassword(), { type: 'continue' })
  }

  /** The same, on the guide's last screen, where the box is. */
  function atBox(): AssistantState {
    return continued(atAppPassword(), TO_THE_BOX)
  }

  it('is still that provider’s account, saved as a password account on its own servers', () => {
    const state = withAppPassword()

    // Whose account it is does not change with how it signs in.
    expect(state.provider?.id).toBe('google')
    expect(appPasswordRoute(state)).toBe(ROUTE)
    expect(signsInWithBrowser(state)).toBe(false)
    // Saved as Other, which is what everything that looks for Gmail by its host expects, with
    // the servers from the provider's route in the form the core takes back.
    expect(accountShape(state)).toEqual({
      provider: 'other',
      password: true,
      imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
      smtp: { host: 'smtp.gmail.com', port: 587, security: 'starttls' },
    })
    // The address already typed is kept, and so is the step.
    expect(state.email).toBe('ada@example.test')
    expect(state.step).toBe('identity')
  })

  it('asks for the password on the last screen of a step of its own, and for no servers', () => {
    // The address step has no password box now: the password comes with how to make one.
    expect(canContinue(withAppPassword())).toBe(true)

    let state = atBox()
    expect(state.step).toBe('appPassword')
    expect(canContinue(state)).toBe(false)

    state = reduce(state, { type: 'edit', field: 'password', value: 'abcd efgh ijkl mnop' })
    expect(canContinue(state)).toBe(true)
    // Straight to the test. These servers are not a question.
    expect(reduce(state, { type: 'continue' }).step).toBe('testing')
  })

  it('is not undone by a lookup that says the address is Google’s', () => {
    // One in flight when the button is pressed lands here.
    const state = withAppPassword()

    expect(
      reduce(state, {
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
      }),
    ).toBe(state)
  })

  it('still says whose account it is, and then what is being asked for', () => {
    expect(titleFor(withAppPassword())).toBe('Add Your Google Account')
    expect(titleFor(atAppPassword())).toBe('Sign In with an App Password')
  })

  it('can be swapped back for the browser sign-in', () => {
    const state = reduce(withAppPassword(), { type: 'useBrowserSignIn' })

    expect(appPasswordRoute(state)).toBeNull()
    expect(signsInWithBrowser(state)).toBe(true)
    // Google's own servers again, which the core supplies.
    expect(accountShape(state)).toEqual({
      provider: 'google',
      password: false,
      imap: null,
      smtp: null,
    })
    expect(state.step).toBe('identity')

    // From the password step too. With no warning to explain first, that is the address step,
    // and never the browser itself: this chooses a route, it does not start one.
    expect(reduce(atAppPassword(), { type: 'useBrowserSignIn' }).step).toBe('identity')
  })

  it('goes back to the tile on the route that tile offers first', () => {
    const state = reduce(withAppPassword(), { type: 'back' })

    expect(state.step).toBe('provider')
    expect(state.provider?.id).toBe('google')
    expect(state.viaAppPassword).toBe(false)
  })

  it('is forgotten when another provider is picked', () => {
    const state = reduce(withAppPassword(), { type: 'pickProvider', provider: icloud })

    expect(appPasswordRoute(state)).toBeNull()
    expect(accountShape(state)?.provider).toBe('icloud')
  })

  it('is reachable from the provider step, where a build with no application is stuck', () => {
    // Continue is disabled for a provider with no sign-in application, so the address step
    // cannot be reached. An app password needs no application.
    const stuck = reduce(INITIAL, {
      type: 'pickProvider',
      provider: { ...google, needsOauthClient: true },
    })
    expect(canContinue(stuck)).toBe(false)

    const state = reduce(stuck, { type: 'useAppPassword' })
    expect(state.step).toBe('identity')
    expect(accountShape(state)?.provider).toBe('other')

    // And no way from there to a browser sign-in that cannot work in this build.
    expect(reduce(state, { type: 'useBrowserSignIn' })).toBe(state)
  })

  it('is not offered by a provider that has no such route', () => {
    // iCloud's password *is* an app password; Microsoft takes none.
    const state = atIdentity(icloud)

    expect(reduce(state, { type: 'useAppPassword' })).toBe(state)
  })

  it('comes back to the box after a refused password, with the route kept', () => {
    let state = reduce(atBox(), { type: 'edit', field: 'password', value: 'wrong' })
    state = reduce(state, { type: 'continue' })
    state = reduce(state, { type: 'tested', report: report(false) })

    // Try Again and Back both lead to the box the password was typed in: the guide's last
    // screen, not its first, which would be three presses from where the mistake is.
    for (const action of [{ type: 'continue' }, { type: 'back' }] as const) {
      const retry = reduce(state, action)

      expect(retry.step).toBe('appPassword')
      expect(currentWalk(retry)?.slide).toBe(TO_THE_BOX)
      expect(appPasswordRoute(retry)).toBe(ROUTE)
      expect(retry.password).toBe('wrong')
      expect(retry.report).toBeNull()
    }
  })
})

describe('a guide, one screen at a time', () => {
  // The two steps that explain something at Google were lists, read before the browser opened
  // and remembered, or not, once it had. Now each of Google's screens is a screen here, with a
  // picture, and Continue turns the page.

  /** On the first screen of the app password guide. */
  function atGuide(): AssistantState {
    let state = reduce(atIdentity(google), { type: 'useAppPassword' })
    state = reduce(state, { type: 'continue' })
    return state
  }

  it('opens at its first screen and says how many there are', () => {
    const walk = currentWalk(atGuide())

    expect(walk?.slide).toBe(0)
    expect(walk?.last).toBe(TO_THE_BOX)
    expect(walk?.steps).toBe(ROUTE.steps)
    // And is nothing at all on a step that is not a guide.
    expect(currentWalk(atIdentity(google))).toBeNull()
  })

  it('turns a page for each Continue, and leaves the step only after the last', () => {
    let state = atGuide()

    for (let slide = 1; slide <= TO_THE_BOX; slide += 1) {
      // A screen to read asks for nothing before the next one.
      expect(canContinue(state)).toBe(true)
      state = reduce(state, { type: 'continue' })
      expect(state.step).toBe('appPassword')
      expect(currentWalk(state)?.slide).toBe(slide)
    }

    // The last screen is the box, and Continue there is the test, which wants a password.
    expect(canContinue(state)).toBe(false)
    expect(reduce(state, { type: 'continue' })).toBe(state)
  })

  it('turns back a page for each Back, and leaves by the first', () => {
    let state = continued(atGuide(), TO_THE_BOX)

    for (let slide = TO_THE_BOX - 1; slide >= 0; slide -= 1) {
      state = reduce(state, { type: 'back' })
      expect(state.step).toBe('appPassword')
      expect(currentWalk(state)?.slide).toBe(slide)
    }

    expect(reduce(state, { type: 'back' }).step).toBe('identity')
  })

  it('can be skipped to its last screen by someone who has done this before', () => {
    const state = reduce(atGuide(), { type: 'skipWalk' })

    expect(currentWalk(state)?.slide).toBe(TO_THE_BOX)
    expect(state.step).toBe('appPassword')
    // Not a thing any other step has.
    const identity = atIdentity(google)
    expect(reduce(identity, { type: 'skipWalk' })).toBe(identity)
  })

  it('opens at the end the second time, having been read to the end the first', () => {
    // Read to the box, back to the address, and forward again.
    let state = continued(atGuide(), TO_THE_BOX)
    for (let press = 0; press <= TO_THE_BOX; press += 1) state = reduce(state, { type: 'back' })
    expect(state.step).toBe('identity')

    state = reduce(state, { type: 'continue' })
    expect(currentWalk(state)?.slide).toBe(TO_THE_BOX)
  })

  it('opens at the beginning again if it was left half read', () => {
    let state = reduce(atGuide(), { type: 'continue' })
    expect(currentWalk(state)?.slide).toBe(1)

    state = reduce(state, { type: 'back' })
    state = reduce(state, { type: 'back' })
    expect(state.step).toBe('identity')

    expect(currentWalk(reduce(state, { type: 'continue' }))?.slide).toBe(0)
  })

  it('is unread again for another provider', () => {
    let state = continued(atGuide(), TO_THE_BOX)
    expect(state.walked.appPassword).toBe(true)

    state = reduce(state, { type: 'pickProvider', provider: shipped })
    expect(state.walked).toEqual({ signInNotice: false, appPassword: false })
    expect(state.slide).toBe(0)
  })

  it('leaves no page number behind on the steps that have none', () => {
    let state = continued(atGuide(), TO_THE_BOX)
    state = reduce(state, { type: 'edit', field: 'password', value: 'abcd efgh ijkl mnop' })
    state = reduce(state, { type: 'continue' })

    expect(state.step).toBe('testing')
    expect(state.slide).toBe(0)
  })
})

describe('a warning the browser is about to show', () => {
  // Google puts "Google hasn't verified this app" in front of every sign-in to the build's own
  // application, and the way past it is a link marked "unsafe". Met cold, that is a reason to
  // close the browser. So it is said first.

  const SCREENS = shipped.signInWarning?.steps.length ?? 0

  /** The build that ships, with an address typed, on the first screen that explains the warning. */
  function atNotice(): AssistantState {
    return reduce(atIdentity(shipped), { type: 'continue' })
  }

  it('is explained before the browser opens, a screen at a time', () => {
    let state = atNotice()

    expect(state.step).toBe('signInNotice')
    expect(titleFor(state)).toBe('Before You Sign In to Google')
    expect(currentWalk(state)).toMatchObject({ slide: 0, last: SCREENS - 1 })

    // Something to read, with nothing to fill in, on every screen of it.
    for (let screen = 1; screen < SCREENS; screen += 1) {
      expect(canContinue(state)).toBe(true)
      state = reduce(state, { type: 'continue' })
      expect(state.step).toBe('signInNotice')
    }

    // Only after the last of them, the browser.
    expect(reduce(state, { type: 'continue' }).step).toBe('testing')
  })

  it('is not a step for a sign-in that shows none', () => {
    expect(reduce(atIdentity(google), { type: 'continue' }).step).toBe('testing')
  })

  it('offers the app password in its place, from any of its screens', () => {
    for (const read of [0, SCREENS - 1]) {
      const state = reduce(continued(atNotice(), read), { type: 'useAppPassword' })

      expect(state.step).toBe('appPassword')
      expect(appPasswordRoute(state)).toBe(ROUTE)
      // The other guide starts at its own beginning, wherever this one had got to.
      expect(currentWalk(state)?.slide).toBe(0)
      // Chosen, not fallen back to: there is nothing to explain.
      expect(state.fellBack).toBeNull()
    }
  })

  it('is where the way back from the app password leads, never straight to the browser', () => {
    const chosen = reduce(atNotice(), { type: 'useAppPassword' })
    const state = reduce(chosen, { type: 'useBrowserSignIn' })

    expect(state.step).toBe('signInNotice')
    expect(signsInWithBrowser(state)).toBe(true)
  })

  it('goes back to the address from the first screen of either', () => {
    expect(reduce(atNotice(), { type: 'back' }).step).toBe('identity')
    expect(reduce(reduce(atNotice(), { type: 'useAppPassword' }), { type: 'back' }).step).toBe(
      'identity',
    )
  })
})

describe('a browser sign-in that did not finish', () => {
  // Google shows an error page of its own when it will not let an application sign anyone in,
  // which is what happens to the hundred-and-first person, and tells the application nothing.
  // All Halcyon sees is a sign-in that was cancelled, or ran out of time, or was turned down.

  /** Waiting for the browser, having read whatever there was to read first. */
  function waiting(provider: ProviderInfo = shipped): AssistantState {
    let state = reduce(atIdentity(provider), { type: 'continue' })
    while (state.step === 'signInNotice') state = reduce(state, { type: 'continue' })
    return reduce(state, { type: 'busy', busy: true })
  }

  it('lands on the app password, however it ended', () => {
    const endings = [
      { reason: 'cancelled', action: { type: 'cancelled' } },
      {
        reason: 'timedOut',
        action: { type: 'failed', message: 'Not completed.', code: 'timedOut' },
      },
      { reason: 'refused', action: { type: 'failed', message: 'Refused.', code: 'refused' } },
      { reason: 'browser', action: { type: 'failed', message: 'No browser.', code: 'browser' } },
    ] as const

    for (const { reason, action } of endings) {
      const state = reduce(waiting(), action)

      expect(state.step, reason).toBe('appPassword')
      expect(appPasswordRoute(state), reason).toBe(ROUTE)
      expect(state.fellBack, reason).toBe(reason)
      // At the beginning of the guide: this is somebody who has never seen it.
      expect(currentWalk(state)?.slide, reason).toBe(0)
      // The step says what happened. A red line under it as well would be saying it twice.
      expect(state.error, reason).toBeNull()
      expect(state.busy, reason).toBe(false)
      // And nothing typed is lost.
      expect(state.email, reason).toBe('ada@example.test')
    }
  })

  it('stays a failure where an app password would not get round it either', () => {
    // No connection, or an address the core will not take: neither is Google's doing.
    for (const code of ['network', 'badRequest', null, undefined]) {
      const state = reduce(waiting(), { type: 'failed', message: 'Check your connection.', code })

      expect(state.step).toBe('identity')
      expect(state.error).toBe('Check your connection.')
      expect(state.fellBack).toBeNull()
      expect(signsInWithBrowser(state)).toBe(true)
    }
  })

  it('goes back to the address for a provider with one way in', () => {
    const microsoft = { ...google, id: 'microsoft', displayName: 'Microsoft', appPassword: null }
    const state = reduce(waiting(microsoft), { type: 'cancelled' })

    expect(state.step).toBe('identity')
    // Cancelled, not failed: nothing to apologise for.
    expect(state.error).toBeNull()
    expect(state.fellBack).toBeNull()
  })

  it('keeps the reason through the guide, and forgets it once the password has been tried', () => {
    let state = reduce(waiting(), { type: 'cancelled' })

    // Turning the pages does not hide why the step is showing, and nor does typing.
    state = continued(state, TO_THE_BOX)
    state = reduce(state, { type: 'edit', field: 'password', value: 'wrong' })
    expect(state.fellBack).toBe('cancelled')

    state = reduce(state, { type: 'continue' })
    expect(state.step).toBe('testing')
    expect(state.fellBack).toBeNull()

    // Back from a refused password, the browser is old news.
    state = reduce(state, { type: 'tested', report: report(false) })
    expect(reduce(state, { type: 'continue' }).fellBack).toBeNull()
  })

  it('drops the reason on the way back to the browser, and on the way back to the address', () => {
    const fallen = reduce(waiting(), { type: 'cancelled' })

    const again = reduce(fallen, { type: 'useBrowserSignIn' })
    expect(again.step).toBe('signInNotice')
    expect(again.fellBack).toBeNull()
    // The pictures of the warning have been seen: the second try opens on the last of them,
    // one press from the browser.
    expect(currentWalk(again)).toMatchObject({ slide: 1, last: 1 })

    expect(reduce(fallen, { type: 'back' }).fellBack).toBeNull()
  })

  it('is not what a failed app password does', () => {
    // The test of a password account is not a browser sign-in, whatever its error is called.
    let state = reduce(atIdentity(shipped), { type: 'continue' })
    state = reduce(state, { type: 'useAppPassword' })
    state = continued(state, TO_THE_BOX)
    state = reduce(state, { type: 'edit', field: 'password', value: 'abcd efgh ijkl mnop' })
    state = reduce(state, { type: 'continue' })
    expect(state.step).toBe('testing')

    const failed = reduce(state, { type: 'failed', message: 'Already added.', code: 'timedOut' })

    expect(failed.step).toBe('identity')
    expect(failed.error).toBe('Already added.')
    expect(failed.fellBack).toBeNull()
  })
})

describe('the switch: the app password offered first', () => {
  // `GOOGLE_OFFERS_FIRST` in the core. One value in any one build, and the other position ships
  // when Google's count nears its cap. It must not be met for the first time by users.

  /** The switched build, with an address typed, on the first screen of the app password guide. */
  function atGuide(): AssistantState {
    let state = reduce(INITIAL, { type: 'pickProvider', provider: switched })
    state = reduce(state, { type: 'continue' })
    state = reduce(state, { type: 'edit', field: 'email', value: 'ada@example.test' })
    return reduce(state, { type: 'continue' })
  }

  it('starts a Google account on the app password', () => {
    expect(
      appPasswordRoute(reduce(INITIAL, { type: 'pickProvider', provider: switched })),
    ).not.toBeNull()

    const state = atGuide()
    expect(state.step).toBe('appPassword')
    expect(currentWalk(state)?.slide).toBe(0)
    // Offered, not fallen back to.
    expect(state.fellBack).toBeNull()
  })

  it('keeps the browser sign-in as the second choice, behind its warning', () => {
    let state = reduce(atGuide(), { type: 'useBrowserSignIn' })

    expect(state.step).toBe('signInNotice')
    expect(signsInWithBrowser(state)).toBe(true)

    while (state.step === 'signInNotice') state = reduce(state, { type: 'continue' })
    expect(state.step).toBe('testing')
  })

  it('goes back to the tile on the app password again', () => {
    let state = reduce(atGuide(), { type: 'useBrowserSignIn' })
    state = reduce(state, { type: 'back' })
    state = reduce(state, { type: 'back' })

    expect(state.step).toBe('provider')
    expect(state.viaAppPassword).toBe(true)
  })

  it('starts an address that turns out to be Google’s on the app password too', () => {
    const state = reduce(atIdentity(other), {
      type: 'discovered',
      provider: switched,
      discovery: null,
    })

    expect(state.provider?.id).toBe('google')
    expect(reduce(state, { type: 'continue' }).step).toBe('appPassword')
  })

  it('does not hold a build with no sign-in application at the provider step', () => {
    // The app password needs no application, so there is nothing to wait for.
    const state = reduce(INITIAL, {
      type: 'pickProvider',
      provider: { ...switched, needsOauthClient: true },
    })

    expect(canContinue(state)).toBe(true)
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

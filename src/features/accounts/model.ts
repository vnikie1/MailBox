import type { DiagnosticReport } from '@/lib/generated/DiagnosticReport'
import type { DiscoveryResult } from '@/lib/generated/DiscoveryResult'
import type { ProviderInfo } from '@/lib/generated/ProviderInfo'
import type { ServerInput } from '@/lib/generated/ServerInput'
import type { ServerSettings } from '@/lib/generated/ServerSettings'

/**
 * The account assistant's flow, as data. docs/04 Phase 4.
 *
 * Kept out of the component because the interesting part is which step follows which, and
 * that depends on the provider, on what autodiscovery found, and on whether the connection
 * test passed. Testing that as a reducer is worth more than testing it through six renders
 * of a modal.
 *
 * The one rule the whole flow exists to enforce: **the connection is tested before the
 * account is saved.** An account row that cannot connect is worse than no row — it appears
 * in the sidebar, fails quietly, and the user has to work out why on their own.
 */

export type StepName = 'provider' | 'identity' | 'servers' | 'testing' | 'report' | 'done'

export interface AssistantState {
  step: StepName
  provider: ProviderInfo | null
  /**
   * The provider whose app password is being used in place of its browser sign-in, or null.
   *
   * Google, in practice. While this is set `provider` is Other and the servers are the ones this
   * provider's route names, because that is what the account is: a password account on Google's
   * servers. Everything downstream — the password box, the test, the save — then follows from
   * `provider` as it does for any other password account, and only the wording asks this.
   */
  appPasswordFor: ProviderInfo | null
  displayName: string
  email: string
  password: string
  /** Present once autodiscovery has answered, or once the user has edited the servers. */
  imap: ServerInput | null
  smtp: ServerInput | null
  discovery: DiscoveryResult | null
  report: DiagnosticReport | null
  /** A message from the core, shown above the footer. Never a secret. */
  error: string | null
  busy: boolean
}

export const INITIAL: AssistantState = {
  step: 'provider',
  provider: null,
  appPasswordFor: null,
  displayName: '',
  email: '',
  password: '',
  imap: null,
  smtp: null,
  discovery: null,
  report: null,
  error: null,
  busy: false,
}

export type Action =
  | { type: 'pickProvider'; provider: ProviderInfo }
  /** Swap the chosen provider's browser sign-in for its app password. `other` is the Other provider. */
  | { type: 'useAppPassword'; other: ProviderInfo }
  | { type: 'useBrowserSignIn' }
  | { type: 'edit'; field: 'displayName' | 'email' | 'password'; value: string }
  | { type: 'editServer'; which: 'imap' | 'smtp'; patch: Partial<ServerInput> }
  | { type: 'discovered'; discovery: DiscoveryResult | null; provider?: ProviderInfo | undefined }
  | { type: 'continue' }
  | { type: 'back' }
  | { type: 'busy'; busy: boolean }
  | { type: 'tested'; report: DiagnosticReport }
  | { type: 'failed'; message: string }
  | { type: 'cancelled' }
  | { type: 'added' }
  | { type: 'reset' }

const DEFAULT_IMAP: ServerInput = { host: '', port: 993, security: 'tls' }
const DEFAULT_SMTP: ServerInput = { host: '', port: 587, security: 'starttls' }

/** A server as the core describes it, in the form the core takes back. */
function toInput(server: ServerSettings): ServerInput {
  return { ...server, security: server.security === 'startTls' ? 'starttls' : 'tls' }
}

/** Back from a provider's app password to its browser sign-in, with its own servers again. */
function leaveAppPassword(state: AssistantState): AssistantState {
  if (state.appPasswordFor === null) return state

  return {
    ...state,
    provider: state.appPasswordFor,
    appPasswordFor: null,
    imap: null,
    smtp: null,
    discovery: null,
    error: null,
  }
}

/** A cheap shape check, not a validator. Anything stricter rejects addresses that work. */
export function looksLikeEmail(value: string): boolean {
  const trimmed = value.trim()
  const at = trimmed.lastIndexOf('@')
  if (at <= 0 || at === trimmed.length - 1) return false

  const domain = trimmed.slice(at + 1)
  return domain.includes('.') && !domain.startsWith('.') && !domain.endsWith('.')
}

/** Whether the current step's fields are filled in enough to move on. */
export function canContinue(state: AssistantState): boolean {
  if (state.busy) return false

  switch (state.step) {
    case 'provider':
      // A provider whose OAuth client is not configured cannot sign anyone in, so the
      // assistant sends the user to set one up rather than letting them walk into a
      // browser error page.
      return state.provider !== null && !state.provider.needsOauthClient

    case 'identity': {
      if (!looksLikeEmail(state.email)) return false
      // OAuth accounts have no password field at all — the browser handles it.
      if (state.provider?.authKind === 'oAuth2') return true
      return state.password.length > 0
    }

    case 'servers':
      return (state.imap?.host.trim() ?? '') !== '' && (state.smtp?.host.trim() ?? '') !== ''

    case 'report':
      return true

    default:
      return false
  }
}

/**
 * Which step follows `identity`.
 *
 * Only an account whose servers are unknown stops at the server form. Showing it to a Gmail
 * user would be asking a question the app already knows the answer to.
 */
function afterIdentity(state: AssistantState): StepName {
  // An app password goes to its provider's own servers, which came with the route.
  if (state.appPasswordFor !== null) return 'testing'
  if (state.provider?.needsManualSetup === true) return 'servers'
  if (state.discovery?.needsConfirmation === true) return 'servers'
  return 'testing'
}

export function reduce(state: AssistantState, action: Action): AssistantState {
  switch (action.type) {
    case 'pickProvider':
      return {
        ...state,
        provider: action.provider,
        appPasswordFor: null,
        // Server fields are cleared rather than kept: carrying imap.gmail.com over into a
        // Yahoo account is a confusing failure that looks like the app being wrong.
        imap: action.provider.needsManualSetup ? DEFAULT_IMAP : null,
        smtp: action.provider.needsManualSetup ? DEFAULT_SMTP : null,
        discovery: null,
        report: null,
        error: null,
      }

    // docs/05 §2's third mitigation. Google's browser sign-in depends on what Google thinks of
    // the application asking: an unverified one is capped at a hundred users, for life. An app
    // password asks Google nothing about Halcyon.
    //
    // From the provider step as well as the address step, because a build with no sign-in
    // application cannot get past the provider step for Google at all, and that is the build
    // with the most use for this.
    case 'useAppPassword': {
      const route = state.provider?.appPassword ?? null
      if (state.provider === null || route === null) return state
      if (state.step !== 'provider' && state.step !== 'identity') return state

      return {
        ...state,
        step: 'identity',
        appPasswordFor: state.provider,
        provider: action.other,
        imap: toInput(route.imap),
        smtp: toInput(route.smtp),
        discovery: null,
        report: null,
        error: null,
      }
    }

    case 'useBrowserSignIn':
      return leaveAppPassword(state)

    case 'edit':
      return { ...state, [action.field]: action.value, error: null }

    case 'editServer': {
      const base =
        action.which === 'imap' ? (state.imap ?? DEFAULT_IMAP) : (state.smtp ?? DEFAULT_SMTP)
      return { ...state, [action.which]: { ...base, ...action.patch }, error: null }
    }

    case 'discovered': {
      // An app password's servers are its provider's, whatever a lookup of the address says —
      // and the lookup's usual answer for such an address is "this is Google, sign in with
      // Google", which is the choice the user has just made the other way.
      if (state.appPasswordFor !== null) return state

      const provider = action.provider ?? state.provider

      // Only an Other account takes its servers from a lookup. iCloud and Yahoo serve a custom
      // domain from their own servers, and a lookup of that domain finds whatever its DNS or web
      // host says — so the password went to a host the provider never named (M26, 2026-11-14
      // audit). A domain that turns out to front Google or Microsoft switches to that provider,
      // which has its own servers too; Other's defaults are cleared rather than carried over.
      if (provider?.needsManualSetup !== true) {
        return { ...state, provider, discovery: null, imap: null, smtp: null }
      }

      return {
        ...state,
        provider,
        discovery: action.discovery,
        // Prefilled from the lookup, and still editable — a probed result is a guess, and
        // `needsConfirmation` is what puts the user in front of it.
        imap: action.discovery ? toInput(action.discovery.imap) : state.imap,
        smtp: action.discovery ? toInput(action.discovery.smtp) : state.smtp,
      }
    }

    case 'continue': {
      if (!canContinue(state)) return state

      switch (state.step) {
        case 'provider':
          return { ...state, step: 'identity', error: null }
        case 'identity':
          return { ...state, step: afterIdentity(state), error: null }
        case 'servers':
          return { ...state, step: 'testing', error: null }
        case 'report':
          // A failed report goes back to the fields rather than forward. The password is
          // kept: retyping it after a server-name typo is the kind of small cruelty that
          // makes people give up.
          return state.report?.ok === true
            ? { ...state, step: 'done' }
            : { ...state, step: 'identity', report: null }
        default:
          return state
      }
    }

    case 'back':
      switch (state.step) {
        case 'identity':
          // Back to the tile that was chosen. Left on Other, the provider step would show a
          // choice the user never made.
          return { ...leaveAppPassword(state), step: 'provider', error: null }
        case 'servers':
          return { ...state, step: 'identity', error: null }
        case 'report':
          return { ...state, step: 'identity', report: null, error: null }
        default:
          return state
      }

    case 'busy':
      return { ...state, busy: action.busy }

    case 'tested':
      return { ...state, step: 'report', report: action.report, busy: false }

    case 'failed':
      // Back to the fields, not stranded on a spinner. The step that failed is the one the
      // user can act on.
      return {
        ...state,
        step: state.step === 'testing' ? 'identity' : state.step,
        error: action.message,
        busy: false,
      }

    // The user gave up on the browser sign-in. Back to the fields, with nothing to apologise for.
    case 'cancelled':
      return {
        ...state,
        step: state.step === 'testing' ? 'identity' : state.step,
        error: null,
        busy: false,
      }

    case 'added':
      return { ...state, step: 'done', busy: false }

    case 'reset':
      return INITIAL

    default:
      return state
  }
}

/** The heading for each step, so the sheet title and the tests agree on one source. */
export function titleFor(state: AssistantState): string {
  switch (state.step) {
    case 'provider':
      return 'Choose a Mail Account Provider'
    case 'identity': {
      // Named for the provider the user chose. An account added with Google's app password is
      // still their Google account, whatever it is saved as.
      const named = state.appPasswordFor ?? state.provider
      if (named === null) return 'Add an Account'
      // "Other Mail Account" already ends in the word, and "Add Your Other Mail Account
      // Account" is what the obvious template produces. Seen in the running app.
      return named.id === 'other' ? 'Add a Mail Account' : `Add Your ${named.displayName} Account`
    }
    case 'servers':
      return 'Incoming and Outgoing Servers'
    case 'testing':
      return 'Checking the Connection'
    case 'report':
      return state.report?.ok === true ? 'Account Ready' : 'Could Not Connect'
    case 'done':
      return 'Account Added'
    default:
      return 'Add an Account'
  }
}

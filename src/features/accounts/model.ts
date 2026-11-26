import type { AppPasswordRoute } from '@/lib/generated/AppPasswordRoute'
import type { DiagnosticReport } from '@/lib/generated/DiagnosticReport'
import type { DiscoveryResult } from '@/lib/generated/DiscoveryResult'
import type { GuideStep } from '@/lib/generated/GuideStep'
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

export type StepName =
  | 'provider'
  | 'identity'
  /** What the provider's sign-in page will show first, said before the browser opens. */
  | 'signInNotice'
  /** How to make an app password, and the box it goes in. */
  | 'appPassword'
  | 'servers'
  | 'testing'
  | 'report'
  | 'done'

/**
 * How a browser sign-in ended without an account, where the app password is the way on.
 *
 * These four are the endings that say nothing about why. Google shows an error page of its own
 * when it will not let an application sign anyone in, and tells the application nothing: the
 * user closes the tab, or presses Cancel here, or the wait runs out. So none of them can be
 * told apart from Google's limit on unverified applications, and all of them land on the same
 * step, which says so.
 */
export type FallbackReason = 'cancelled' | 'timedOut' | 'refused' | 'browser'

const FALLBACK_REASONS: readonly FallbackReason[] = ['cancelled', 'timedOut', 'refused', 'browser']

/** The core's error code as one of those endings, or null where it is some other failure. */
function fallbackReason(code: string | null | undefined): FallbackReason | null {
  return FALLBACK_REASONS.find((known) => known === code) ?? null
}

export interface AssistantState {
  step: StepName
  provider: ProviderInfo | null
  /**
   * Whether the chosen provider is being signed in to with its app password, in place of its
   * browser sign-in.
   *
   * Google, in practice. `provider` stays Google throughout, because that is whose account it
   * is; what the account is *saved as* is a different question, answered once in
   * `accountShape`: a password account on Google's own servers.
   */
  viaAppPassword: boolean
  /** Set when a browser sign-in that did not finish is what brought the user to `appPassword`. */
  fellBack: FallbackReason | null
  /**
   * Which screen of the current step's guide is showing, from 0.
   *
   * The two steps that explain something at Google do it one screen at a time, a picture and a
   * sentence each, and Continue is what turns the page. It is always 0 on every other step.
   */
  slide: number
  /**
   * Which guides have been read to their last screen in this sitting.
   *
   * Coming back to one that has, the assistant opens it at the end and not at the beginning:
   * somebody correcting a refused password wants the box, and somebody trying the browser a
   * second time has seen the pictures.
   */
  walked: Record<WalkStep, boolean>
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
  viaAppPassword: false,
  fellBack: null,
  slide: 0,
  walked: { signInNotice: false, appPassword: false },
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
  /** Swap the chosen provider's browser sign-in for its app password. */
  | { type: 'useAppPassword' }
  | { type: 'useBrowserSignIn' }
  /** Straight to the last screen of the guide showing: for someone who has done this before. */
  | { type: 'skipWalk' }
  | { type: 'edit'; field: 'displayName' | 'email' | 'password'; value: string }
  | { type: 'editServer'; which: 'imap' | 'smtp'; patch: Partial<ServerInput> }
  | { type: 'discovered'; discovery: DiscoveryResult | null; provider?: ProviderInfo | undefined }
  | { type: 'continue' }
  | { type: 'back' }
  | { type: 'busy'; busy: boolean }
  | { type: 'tested'; report: DiagnosticReport }
  /** `code` is the core's error code, when the error was one of the core's. */
  | { type: 'failed'; message: string; code?: string | null | undefined }
  | { type: 'cancelled' }
  | { type: 'added' }
  | { type: 'reset' }

const DEFAULT_IMAP: ServerInput = { host: '', port: 993, security: 'tls' }
const DEFAULT_SMTP: ServerInput = { host: '', port: 587, security: 'starttls' }

/**
 * What an account added with an app password is saved as.
 *
 * Other, which is what everything that looks for Gmail by its host expects: the sync engine,
 * the attachment limit and the window all find such an account by `imap.gmail.com`.
 */
const PASSWORD_ACCOUNT = 'other'

/** A server as the core describes it, in the form the core takes back. */
function toInput(server: ServerSettings): ServerInput {
  return { ...server, security: server.security === 'startTls' ? 'starttls' : 'tls' }
}

/** The steps that are a guide: a run of screens, turned one at a time. */
export type WalkStep = 'signInNotice' | 'appPassword'

const NOT_WALKED: Record<WalkStep, boolean> = { signInNotice: false, appPassword: false }

function isWalkStep(step: StepName): step is WalkStep {
  return step === 'signInNotice' || step === 'appPassword'
}

/** The screens of a step's guide. Empty for a provider that has no such guide. */
function walkSteps(provider: ProviderInfo | null, step: WalkStep): readonly GuideStep[] {
  return step === 'signInNotice'
    ? (provider?.signInWarning?.steps ?? [])
    : (provider?.appPassword?.steps ?? [])
}

/** The guide the current step is showing and how far through it is, or null on any other step. */
export function currentWalk(
  state: Pick<AssistantState, 'step' | 'provider' | 'slide'>,
): { steps: readonly GuideStep[]; slide: number; last: number } | null {
  if (!isWalkStep(state.step)) return null

  const steps = walkSteps(state.provider, state.step)
  const last = Math.max(steps.length - 1, 0)
  // Clamped, so that a provider swapped under a step can never leave it past its own end.
  return { steps, slide: Math.min(state.slide, last), last }
}

/**
 * Moves to a step, opening a guide at its beginning the first time and at its end after that.
 */
function goTo(state: AssistantState, step: StepName): AssistantState {
  if (!isWalkStep(step)) return { ...state, step, slide: 0 }

  const last = Math.max(walkSteps(state.provider, step).length - 1, 0)
  const slide = state.walked[step] ? last : 0

  return {
    ...state,
    step,
    slide,
    // A guide of one screen has been read to its end by being opened.
    walked: slide === last ? { ...state.walked, [step]: true } : state.walked,
  }
}

/** The two fields that say how an account signs in. */
type Route = Pick<AssistantState, 'provider' | 'viaAppPassword'>

/** The app-password route in use, or null when the account signs in some other way. */
export function appPasswordRoute(state: Route): AppPasswordRoute | null {
  return state.viaAppPassword ? (state.provider?.appPassword ?? null) : null
}

/** Whether the next thing to happen to this account is the provider's page in a browser. */
export function signsInWithBrowser(state: Route): boolean {
  return state.provider?.authKind === 'oAuth2' && appPasswordRoute(state) === null
}

/** The account as the core is asked to test it and to save it. */
export interface AccountShape {
  provider: string
  /** False for a browser sign-in, which sends no password at all. */
  password: boolean
  imap: ServerInput | null
  smtp: ServerInput | null
}

export function accountShape(
  state: Route & Pick<AssistantState, 'imap' | 'smtp'>,
): AccountShape | null {
  if (state.provider === null) return null

  const route = appPasswordRoute(state)
  if (route !== null) {
    return {
      provider: PASSWORD_ACCOUNT,
      password: true,
      // The provider's own, which came with the route. Never the fields, and never a lookup.
      imap: toInput(route.imap),
      smtp: toInput(route.smtp),
    }
  }

  return {
    provider: state.provider.id,
    password: state.provider.authKind === 'password',
    imap: state.imap,
    smtp: state.smtp,
  }
}

/** Whether a provider's app password is what the assistant offers first. */
function offersAppPasswordFirst(provider: ProviderInfo | null): boolean {
  return provider?.appPassword?.offeredFirst === true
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
      // browser error page. An app password needs no client, so it is not held up by one.
      return (
        state.provider !== null &&
        (!state.provider.needsOauthClient || appPasswordRoute(state) !== null)
      )

    case 'identity': {
      if (!looksLikeEmail(state.email)) return false
      // An app password is asked for on its own step, with the instructions for making one.
      if (appPasswordRoute(state) !== null) return true
      // OAuth accounts have no password field at all — the browser handles it.
      if (state.provider?.authKind === 'oAuth2') return true
      return state.password.length > 0
    }

    // Nothing to fill in: the step is something to read.
    case 'signInNotice':
      return true

    // The box is on the guide's last screen. Every screen before it is something to read.
    case 'appPassword': {
      const walk = currentWalk(state)
      if (walk !== null && walk.slide < walk.last) return true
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
  if (appPasswordRoute(state) !== null) return 'appPassword'
  // A warning the browser is about to show is explained before the browser opens.
  if (signsInWithBrowser(state) && state.provider?.signInWarning != null) return 'signInNotice'
  if (state.provider?.needsManualSetup === true) return 'servers'
  if (state.discovery?.needsConfirmation === true) return 'servers'
  return 'testing'
}

/** The step the password is typed on: where a refused one is corrected. */
function passwordStep(state: AssistantState): StepName {
  return appPasswordRoute(state) !== null ? 'appPassword' : 'identity'
}

/**
 * A browser sign-in that ended without an account, where there is another way in.
 *
 * The app password, with the reason kept so that the step can say what happened. Null where
 * there is no such way: a provider with no app password, or an account already using one.
 */
function fallBack(state: AssistantState, reason: FallbackReason): AssistantState | null {
  if (state.step !== 'testing') return null
  if (!signsInWithBrowser(state)) return null
  if (state.provider?.appPassword == null) return null

  return goTo(
    { ...state, viaAppPassword: true, fellBack: reason, error: null, busy: false },
    'appPassword',
  )
}

export function reduce(state: AssistantState, action: Action): AssistantState {
  switch (action.type) {
    case 'pickProvider':
      return {
        ...state,
        provider: action.provider,
        viaAppPassword: offersAppPasswordFirst(action.provider),
        fellBack: null,
        // Another provider's guides are other guides, and none of them has been read.
        slide: 0,
        walked: NOT_WALKED,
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
    // From three places. The provider step, because a build with no sign-in application
    // cannot get past it for Google at all. The address step, for a sign-in with no warning
    // step after it. And the warning step, which is where the choice is put to everyone else.
    case 'useAppPassword': {
      if (state.provider?.appPassword == null) return state

      const next = { ...state, viaAppPassword: true, fellBack: null, report: null, error: null }

      switch (state.step) {
        case 'provider':
          return { ...next, step: 'identity' }
        case 'identity':
          return next
        case 'signInNotice':
          return goTo(next, 'appPassword')
        default:
          return state
      }
    }

    case 'useBrowserSignIn': {
      if (appPasswordRoute(state) === null) return state
      // Not where the browser sign-in cannot work: it would be a way to a step that only fails.
      if (state.provider?.needsOauthClient !== false) return state

      const next = { ...state, viaAppPassword: false, fellBack: null, error: null }

      switch (state.step) {
        case 'identity':
          return next
        case 'appPassword':
          // To the warning where there is one, and never straight to the browser: this is a
          // choice of route, and opening Google's page is the step after it.
          return goTo(next, state.provider.signInWarning !== null ? 'signInNotice' : 'identity')
        default:
          return state
      }
    }

    case 'skipWalk': {
      const walk = currentWalk(state)
      if (walk === null || !isWalkStep(state.step)) return state

      return {
        ...state,
        slide: walk.last,
        walked: { ...state.walked, [state.step]: true },
        error: null,
      }
    }

    case 'edit':
      return { ...state, [action.field]: action.value, error: null }

    case 'editServer': {
      const base =
        action.which === 'imap' ? (state.imap ?? DEFAULT_IMAP) : (state.smtp ?? DEFAULT_SMTP)
      return { ...state, [action.which]: { ...base, ...action.patch }, error: null }
    }

    case 'discovered': {
      // An app password's servers are its provider's, whatever a lookup of the address says,
      // and the provider was chosen on purpose. A lookup in flight when the choice is made
      // lands here.
      if (appPasswordRoute(state) !== null) return state

      const provider = action.provider ?? state.provider
      // A provider the lookup switched to starts on the route that provider offers first.
      const viaAppPassword =
        action.provider === undefined ? state.viaAppPassword : offersAppPasswordFirst(provider)
      // And with none of that provider's guides read.
      const walked = action.provider === undefined ? state.walked : NOT_WALKED

      // Only an Other account takes its servers from a lookup. iCloud and Yahoo serve a custom
      // domain from their own servers, and a lookup of that domain finds whatever its DNS or web
      // host says — so the password went to a host the provider never named (M26, 2026-11-14
      // audit). A domain that turns out to front Google or Microsoft switches to that provider,
      // which has its own servers too; Other's defaults are cleared rather than carried over.
      if (provider?.needsManualSetup !== true) {
        return {
          ...state,
          provider,
          viaAppPassword,
          walked,
          discovery: null,
          imap: null,
          smtp: null,
        }
      }

      return {
        ...state,
        provider,
        viaAppPassword,
        walked,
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
          return goTo({ ...state, error: null }, afterIdentity(state))
        case 'signInNotice':
        case 'appPassword': {
          // Continue turns the page until the last one, and only then leaves the step.
          const walk = currentWalk(state)
          if (walk !== null && walk.slide < walk.last) {
            const slide = walk.slide + 1
            return {
              ...state,
              slide,
              walked: slide === walk.last ? { ...state.walked, [state.step]: true } : state.walked,
              error: null,
            }
          }
          // The reason for being on the app password has been read by now, and would be stale
          // on the way back from a refused one.
          return { ...state, step: 'testing', slide: 0, fellBack: null, error: null }
        }
        case 'servers':
          return { ...state, step: 'testing', error: null }
        case 'report':
          // A failed report goes back to the fields rather than forward. The password is
          // kept: retyping it after a server-name typo is the kind of small cruelty that
          // makes people give up.
          return state.report?.ok === true
            ? { ...state, step: 'done' }
            : goTo({ ...state, report: null }, passwordStep(state))
        default:
          return state
      }
    }

    case 'back':
      switch (state.step) {
        case 'identity':
          // Back to the tile, and to the route that tile offers first: a route chosen further
          // on is not a thing the provider step can show.
          return {
            ...state,
            step: 'provider',
            viaAppPassword: offersAppPasswordFirst(state.provider),
            fellBack: null,
            error: null,
          }
        case 'signInNotice':
        case 'appPassword': {
          // Back turns the page the other way until the first one, and only then leaves.
          const walk = currentWalk(state)
          if (walk !== null && walk.slide > 0) {
            return { ...state, slide: walk.slide - 1, error: null }
          }
          return { ...state, step: 'identity', slide: 0, fellBack: null, error: null }
        }
        case 'servers':
          return { ...state, step: 'identity', error: null }
        case 'report':
          return goTo({ ...state, report: null, error: null }, passwordStep(state))
        default:
          return state
      }

    case 'busy':
      return { ...state, busy: action.busy }

    case 'tested':
      return { ...state, step: 'report', report: action.report, busy: false }

    case 'failed': {
      const reason = fallbackReason(action.code)
      const fallen = reason === null ? null : fallBack(state, reason)
      if (fallen !== null) return fallen

      // Back to the fields, not stranded on a spinner. The step that failed is the one the
      // user can act on. The address step, because what the core refuses outright is the
      // address: not one, or one already added.
      return {
        ...state,
        step: state.step === 'testing' ? 'identity' : state.step,
        error: action.message,
        busy: false,
      }
    }

    // The user gave up on the browser sign-in. Where there is an app password, that is what
    // they are shown, since the commonest reason to give up is a page of Google's that would
    // not let them through. Otherwise back to the fields, with nothing to apologise for.
    case 'cancelled':
      return (
        fallBack(state, 'cancelled') ?? {
          ...state,
          step: state.step === 'testing' ? 'identity' : state.step,
          error: null,
          busy: false,
        }
      )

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
      if (state.provider === null) return 'Add an Account'
      // "Other Mail Account" already ends in the word, and "Add Your Other Mail Account
      // Account" is what the obvious template produces. Seen in the running app.
      return state.provider.id === 'other'
        ? 'Add a Mail Account'
        : `Add Your ${state.provider.displayName} Account`
    }
    case 'signInNotice':
      return state.provider === null
        ? 'Before You Sign In'
        : `Before You Sign In to ${state.provider.displayName}`
    case 'appPassword':
      return 'Sign In with an App Password'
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

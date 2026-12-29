import { useCallback, useEffect, useMemo, useReducer, useRef, type ReactNode } from 'react'
import {
  AtSign,
  Cloud,
  ExternalLink,
  Mail,
  Server,
  Settings as SettingsIcon,
  Loader2,
} from 'lucide-react'
import type { LucideIcon } from 'lucide-react'

import type { AccountInput } from '@/lib/generated/AccountInput'
import type { AppPasswordRoute } from '@/lib/generated/AppPasswordRoute'
import type { GuideStep } from '@/lib/generated/GuideStep'
import type { ProviderInfo } from '@/lib/generated/ProviderInfo'
import type { ServerInput } from '@/lib/generated/ServerInput'
import type { SignInWarning } from '@/lib/generated/SignInWarning'
import {
  accountAddOauth,
  accountAddPassword,
  accountDiscover,
  accountTest,
  oauthCancel,
  providerOpenSetup,
  settingsOpen,
} from '@/lib/ipc'
import { cx } from '@/lib/cx'
import { Button, Select, Sheet, TextField, useToast, type SelectOption } from '@/ui'

import { DiagnosticList } from './DiagnosticList'
import { GuidePictureView } from './GuidePictures'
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
  type FallbackReason,
  type StepName,
} from './model'
import { useProviders } from './queries'
import styles from './AccountAssistant.module.css'

/** The steps with something before them to go back to. Not the test, which has only Cancel. */
const BACKABLE: readonly StepName[] = [
  'identity',
  'signInNotice',
  'appPassword',
  'servers',
  'report',
]

const PROVIDER_ICONS: Record<string, LucideIcon> = {
  google: Mail,
  microsoft: Mail,
  icloud: Cloud,
  yahoo: AtSign,
  other: Server,
}

/**
 * The account assistant. docs/04 Phase 4, modelled on Mail's.
 *
 * The order is Mail's, and it is the order for a reason: provider first, because the answer
 * changes every question after it; then the address; then servers *only* if they are not
 * already known; then the test; then the report. A single form with every field on it would
 * ask a Gmail user for an IMAP hostname the app already has.
 *
 * **Nothing is saved until the connection test passes.** An account row that cannot connect
 * appears in the sidebar and fails quietly, and working out why is then the user's problem.
 */
export interface AccountAssistantProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Shown when the app has no accounts at all — the first-run path has no cancel button. */
  firstRun?: boolean
  /** The address to start with: an account another of the user's computers has. */
  email?: string | undefined
}

export function AccountAssistant({
  open,
  onOpenChange,
  firstRun = false,
  email,
}: AccountAssistantProps) {
  const [state, dispatch] = useReducer(reduce, INITIAL)
  const providers = useProviders()
  const toast = useToast()

  /**
   * The address whose lookup has answered. Recorded when the answer arrives, not when the lookup
   * starts: it was recorded at the start, so moving on before the answer — Continue within half a
   * second of typing the address — cancelled the lookup and still marked it done, and going back
   * to the address, or closing the assistant and starting again, never looked it up (L23,
   * 2026-11-14 audit).
   */
  const lookedUp = useRef('')

  // Each step starts at its top. The steps share one scrolling box, and on a short window the
  // button that leads to the next step is at the bottom of this one: without this the next step
  // arrived already scrolled to its end, with its first lines out of sight. Seen in the browser.
  const body = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (body.current !== null) body.current.scrollTop = 0
  }, [state.step, state.slide])

  // Cleared on close rather than on open, so a reopened sheet never flashes the last
  // attempt's password or diagnostic report before resetting.
  useEffect(() => {
    if (!open) {
      dispatch({ type: 'reset' })
      lookedUp.current = ''
    }
  }, [open])

  useEffect(() => {
    if (open && email !== undefined) dispatch({ type: 'edit', field: 'email', value: email })
  }, [open, email])

  /* --------------------------------------------------------------- autodiscovery */

  // Whether the account is being added with its provider's app password. A boolean, because
  // that is all the effects below turn on.
  const usesAppPassword = appPasswordRoute(state) !== null

  useEffect(() => {
    if (state.step !== 'identity') return
    // Nothing to find out. An app password goes to its provider's own servers, and the
    // provider was chosen on purpose.
    if (usesAppPassword) return
    if (!looksLikeEmail(state.email)) return

    const email = state.email.trim().toLowerCase()
    if (lookedUp.current === email) return

    let cancelled = false

    // Debounced, because this runs while the user is still typing the domain and the
    // lookup can reach the network. 500ms is long enough that "example.co" is not looked
    // up on the way to "example.com".
    const timer = window.setTimeout(() => {
      void accountDiscover(email).then((discovery) => {
        if (cancelled) return
        lookedUp.current = email
        if (discovery === null) return

        // A domain fronting Google or Microsoft is switched to that provider: offering a
        // password box for an account whose provider rejects passwords fails with no
        // explanation at all.
        const suggested =
          discovery.suggestedProvider !== null
            ? providers.data?.find((info) => info.id === discovery.suggestedProvider)
            : undefined

        dispatch({
          type: 'discovered',
          discovery,
          provider: suggested && suggested.id !== state.provider?.id ? suggested : undefined,
        })
      })
    }, 500)

    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [state.step, state.email, state.provider?.id, usesAppPassword, providers.data])

  /* ------------------------------------------------------------------- the test */

  // What the core is asked to test and to save. An account added with Google's app password is
  // an Other account on Google's servers by the time it gets here; see `accountShape`.
  const { provider: chosen, viaAppPassword, imap, smtp } = state
  const shape = useMemo(
    () => accountShape({ provider: chosen, viaAppPassword, imap, smtp }),
    [chosen, viaAppPassword, imap, smtp],
  )

  const runTest = useCallback(async () => {
    if (shape === null) return

    dispatch({ type: 'busy', busy: true })

    try {
      const report = await accountTest({
        email: state.email.trim(),
        provider: shape.provider,
        password: shape.password ? state.password : undefined,
        // Both or neither: a known provider's servers are the core's to supply.
        ...(shape.imap !== null && shape.smtp !== null
          ? { imap: shape.imap, smtp: shape.smtp }
          : {}),
      })
      dispatch({ type: 'tested', report })
    } catch (error) {
      dispatch({ type: 'failed', message: messageOf(error), code: codeOf(error) })
    }
  }, [shape, state.email, state.password])

  const save = useCallback(async () => {
    if (shape === null) return

    const input: AccountInput = {
      displayName: state.displayName.trim(),
      email: state.email.trim(),
      provider: shape.provider,
      imap: shape.imap,
      smtp: shape.smtp,
      color: null,
    }

    dispatch({ type: 'busy', busy: true })

    try {
      const added = shape.password
        ? await accountAddPassword(input, state.password)
        : await accountAddOauth(input)

      if (!added.report.ok) {
        // The sign-in worked and the mailbox did not. That is a different failure from a
        // wrong password, and the report says which.
        dispatch({ type: 'tested', report: added.report })
        return
      }

      dispatch({ type: 'added' })
      toast.show({ title: `${added.email} added` })
      onOpenChange(false)
    } catch (error) {
      if (codeOf(error) === 'cancelled') {
        dispatch({ type: 'cancelled' })
        return
      }
      // With its code, which is what tells a browser sign-in that did not finish from a
      // failure that an app password would not get round either.
      dispatch({ type: 'failed', message: messageOf(error), code: codeOf(error) })
    }
  }, [shape, state.displayName, state.email, state.password, toast, onOpenChange])

  // Whether adding this account means the provider's page in a browser.
  const viaBrowser = signsInWithBrowser(state)

  // The test step has no controls of its own; entering it is what starts the work.
  useEffect(() => {
    if (state.step !== 'testing' || state.busy) return

    // An OAuth account is signed in and tested in one go, because the browser round trip
    // *is* the test — asking the user to authorise twice would be absurd.
    void (viaBrowser ? save() : runTest())
  }, [state.step, state.busy, viaBrowser, runTest, save])

  /* ------------------------------------------------------------------- rendering */

  const provider = state.provider
  const route = appPasswordRoute(state)

  // The guide the step is showing, if it is one of the two that are guides.
  const walk = currentWalk(state)
  const turnsPage = walk !== null && walk.slide < walk.last

  const startAppPassword = () => {
    dispatch({ type: 'useAppPassword' })
  }

  const footer = (
    <div className={styles.footer}>
      {state.error !== null && (
        <p className={styles.error} role="alert">
          {state.error}
        </p>
      )}

      <div className={styles.actions}>
        {state.step === 'testing' && viaBrowser && (
          // Even on first run. The wait for the browser was five minutes with nothing to end it,
          // and a sign-in abandoned there left only the spinner (L30).
          <Button
            variant="bordered"
            onClick={() => {
              void oauthCancel()
            }}
          >
            Cancel
          </Button>
        )}

        {!firstRun && state.step !== 'testing' && (
          <Button
            variant="bordered"
            onClick={() => {
              onOpenChange(false)
            }}
          >
            Cancel
          </Button>
        )}

        {BACKABLE.includes(state.step) && (
          <Button
            variant="bordered"
            onClick={() => {
              dispatch({ type: 'back' })
            }}
          >
            Back
          </Button>
        )}

        {state.step === 'report' && state.report?.ok === true && (
          <Button
            variant="filled"
            disabled={state.busy}
            onClick={() => {
              void save()
            }}
          >
            Add Account
          </Button>
        )}

        {state.step !== 'testing' && !(state.step === 'report' && state.report?.ok === true) && (
          <Button
            variant="filled"
            disabled={!canContinue(state)}
            onClick={() => {
              dispatch({ type: 'continue' })
            }}
          >
            {/* Next while there is another screen of a guide to show. After the last, named
                for where it goes on the one step whose Continue leaves the app. */}
            {state.step === 'report'
              ? 'Try Again'
              : turnsPage
                ? 'Next'
                : state.step === 'signInNotice' && provider !== null
                  ? `Continue to ${provider.displayName}`
                  : 'Continue'}
          </Button>
        )}
      </div>
    </div>
  )

  return (
    <Sheet
      open={open}
      onOpenChange={onOpenChange}
      title={titleFor(state)}
      className={styles.sheet}
      footer={footer}
    >
      <div ref={body} className={styles.body}>
        {state.step === 'provider' && (
          <ProviderStep
            providers={providers.data ?? []}
            selected={provider}
            onPick={(picked) => {
              dispatch({ type: 'pickProvider', provider: picked })
            }}
            onUseAppPassword={startAppPassword}
          />
        )}

        {state.step === 'identity' && provider !== null && (
          <IdentityStep
            provider={provider}
            usesAppPassword={route !== null}
            displayName={state.displayName}
            email={state.email}
            password={state.password}
            onEdit={(field, value) => {
              dispatch({ type: 'edit', field, value })
            }}
            onUseAppPassword={startAppPassword}
            onUseBrowserSignIn={() => {
              dispatch({ type: 'useBrowserSignIn' })
            }}
          />
        )}

        {state.step === 'signInNotice' && provider?.signInWarning != null && (
          <SignInNoticeStep
            provider={provider}
            warning={provider.signInWarning}
            slide={walk?.slide ?? 0}
            onUseAppPassword={startAppPassword}
          />
        )}

        {state.step === 'appPassword' && provider !== null && route !== null && (
          <AppPasswordStep
            provider={provider}
            route={route}
            slide={walk?.slide ?? 0}
            fellBack={state.fellBack}
            password={state.password}
            onEdit={(value) => {
              dispatch({ type: 'edit', field: 'password', value })
            }}
            onSkip={() => {
              dispatch({ type: 'skipWalk' })
            }}
            onUseBrowserSignIn={() => {
              dispatch({ type: 'useBrowserSignIn' })
            }}
          />
        )}

        {state.step === 'servers' && (
          <ServersStep
            imap={state.imap}
            smtp={state.smtp}
            explanation={state.discovery?.explanation ?? null}
            onEdit={(which, patch) => {
              dispatch({ type: 'editServer', which, patch })
            }}
          />
        )}

        {state.step === 'testing' && (
          <div className={styles.testing}>
            <Loader2 className={styles.spinner} aria-hidden />
            <p className={styles.testingText}>
              {viaBrowser
                ? 'Finish signing in with your browser. Halcyon is waiting for it.'
                : 'Connecting to the incoming and outgoing servers.'}
            </p>

            {/* The provider's own error page tells Halcyon nothing, so the wait would go on
                with no sign that there is anywhere else to go. Cancel is the way to it. */}
            {viaBrowser && provider?.appPassword != null && (
              <p className={styles.testingText}>
                If {provider.displayName} shows an error instead of its sign-in, press Cancel. There
                is another way in.
              </p>
            )}
          </div>
        )}

        {state.step === 'report' && state.report !== null && (
          <DiagnosticList report={state.report} />
        )}
      </div>
    </Sheet>
  )
}

/* ------------------------------------------------------------------------ steps */

function ProviderStep({
  providers,
  selected,
  onPick,
  onUseAppPassword,
}: {
  providers: ProviderInfo[]
  selected: ProviderInfo | null
  onPick: (provider: ProviderInfo) => void
  onUseAppPassword: () => void
}) {
  return (
    <div className={styles.step}>
      <ul className={styles.providers} role="radiogroup" aria-label="Mail account provider">
        {providers.map((provider) => {
          const Icon = PROVIDER_ICONS[provider.id] ?? Server
          const active = selected?.id === provider.id

          return (
            <li key={provider.id}>
              <button
                type="button"
                role="radio"
                aria-checked={active}
                className={cx(styles.tile, active && styles.tileActive)}
                onClick={() => {
                  onPick(provider)
                }}
              >
                <Icon className={styles.tileIcon} aria-hidden />
                <span className={styles.tileText}>
                  <span className={styles.tileName}>{provider.displayName}</span>
                  {provider.needsOauthClient && (
                    <span className={styles.tileWarning}>Needs setting up in Settings first</span>
                  )}
                </span>
              </button>
            </li>
          )
        })}
      </ul>

      {/* Always rendered, so the tiles above it never move. Standing rule 6. */}
      <div className={styles.noteSlot}>
        {/* The way out of the first-run trap, and it has to be *here*.
         *
         * Picking Google or Microsoft before registering a client disables Continue, and on a
         * first run there is no Cancel (`firstRun` suppresses it), `onOpenChange` is a
         * deliberate no-op so Escape and outside-press do nothing, the sheet is a modal
         * overlay covering the sidebar's Settings button, and `useShortcuts` suppresses
         * Ctrl+, while any dialog is mounted. The only escape was to pick a different
         * provider tile, and nothing on screen said so. "Needs setting up in Settings first"
         * named a place the user could not reach from where they were standing.
         *
         * A button rather than lifting one of those four guards: each is there for a reason —
         * dismissing the first-run sheet would leave somebody in an empty app with nothing to
         * click — and the actual complaint is that the instruction had no door next to it.
         *
         * Settings is a separate window, so it opens over this sheet and the assistant stays
         * exactly where it was. `oauth_client_set` emits `accounts:changed`, which
         * `useAccountEvents` turns into an invalidation of the provider list, so the warning
         * clears and Continue enables the moment the client is saved — without coming back
         * here to press anything.
         *
         * It only appears in a build that carries no client for this provider. The developer's
         * own builds carry one (`src-tauri/oauth/`), so nobody using those ever sees it; the
         * wording says "this copy" rather than "Halcyon" because it is a fact about the build,
         * not about the product — the sentence it replaced said Halcyon "ships without one",
         * which stopped being true of every build the moment builds could carry one. */}
        {selected?.needsOauthClient === true && (
          <div className={styles.note}>
            <p className={styles.noteText}>
              {selected.displayName} only lets a registered application sign you in, and this copy
              of Halcyon was built without one. You can register your own — it takes a few minutes,
              and you only do it once.
            </p>
            {/* One row, so the second way out adds no height to a slot sized for the note. */}
            <div className={styles.noteActions}>
              <Button
                variant="plain"
                icon={SettingsIcon}
                onClick={() => {
                  void settingsOpen('accounts')
                }}
              >
                Open Settings
              </Button>

              {/* The other way round a missing application, where the provider has one. It needs
                  no application at all, so this is the build with the most use for it. */}
              {selected.appPassword !== null && (
                <Button variant="plain" onClick={onUseAppPassword}>
                  Use an App Password Instead
                </Button>
              )}
            </div>
          </div>
        )}

        {selected?.setupNote !== null && selected?.setupNote !== undefined && (
          <div className={styles.note}>
            <p className={styles.noteText}>{selected.setupNote}</p>
            {selected.setupUrl !== null && (
              <Button
                variant="plain"
                icon={ExternalLink}
                onClick={() => {
                  void providerOpenSetup(selected.id)
                }}
              >
                Open in browser
              </Button>
            )}
          </div>
        )}
      </div>
    </div>
  )
}

function IdentityStep({
  provider,
  usesAppPassword,
  displayName,
  email,
  password,
  onEdit,
  onUseAppPassword,
  onUseBrowserSignIn,
}: {
  provider: ProviderInfo
  /** Whether this provider's app password is being used in place of its browser sign-in. */
  usesAppPassword: boolean
  displayName: string
  email: string
  password: string
  onEdit: (field: 'displayName' | 'email' | 'password', value: string) => void
  onUseAppPassword: () => void
  onUseBrowserSignIn: () => void
}) {
  const touched = email.length > 0

  // The choice between the two ways in is put on the step that explains the browser's warning,
  // where there is one. Only a sign-in with no such step has to offer it here.
  const choosesHere = provider.signInWarning === null

  return (
    <div className={styles.step}>
      <TextField
        label="Name"
        autoComplete="name"
        placeholder="How your name appears on messages you send"
        value={displayName}
        onChange={(event) => {
          onEdit('displayName', event.currentTarget.value)
        }}
      />

      <TextField
        label="Email Address"
        type="email"
        autoComplete="username"
        value={email}
        invalid={touched && !looksLikeEmail(email)}
        description={
          touched && !looksLikeEmail(email)
            ? 'That does not look like an email address.'
            : undefined
        }
        onChange={(event) => {
          onEdit('email', event.currentTarget.value)
        }}
      />

      {usesAppPassword ? (
        // The password itself is asked for on the next step, beside how to make one. Here it
        // would be a box with a paragraph under it, which is what it was.
        <div className={styles.note}>
          <p className={styles.noteText}>
            Next, Halcyon shows how to make an app password for this account. It takes about two
            minutes.
          </p>

          {/* Not where the browser sign-in cannot work: it would be a way to a step that only
              fails. */}
          {choosesHere && !provider.needsOauthClient && (
            <Button variant="plain" onClick={onUseBrowserSignIn}>
              Sign In with {provider.displayName} Instead
            </Button>
          )}
        </div>
      ) : provider.authKind === 'password' ? (
        <TextField
          label={provider.id === 'other' ? 'Password' : 'App Password'}
          type="password"
          autoComplete="current-password"
          value={password}
          description={provider.setupNote ?? undefined}
          onChange={(event) => {
            onEdit('password', event.currentTarget.value)
          }}
        />
      ) : (
        // No password field at all for an OAuth provider. There is nothing for the user to
        // type, and a box here would invite them to type their Google password into an app
        // that must never see it.
        <div className={styles.note}>
          <p className={styles.noteText}>{provider.setupNote}</p>

          {/* docs/05 §2's third mitigation. */}
          {choosesHere && provider.appPassword !== null && (
            <Button variant="plain" onClick={onUseAppPassword}>
              Use an App Password Instead
            </Button>
          )}
        </div>
      )}
    </div>
  )
}

/**
 * One screen of a guide: what to do, and a picture of the page it is done on with the thing to
 * press marked.
 *
 * The guides were lists: four lines of "click this, then that", read before the browser opened
 * and remembered, or not, once it had. One screen at a time, with Continue to turn the page,
 * is slower by three clicks and is the difference between having been told and having seen.
 *
 * The sentence comes first and the picture under it, because it is an instruction: what to do,
 * then where. `children` stands in for the picture on a step done here in the assistant, whose
 * picture is the control itself.
 */
function GuideWalk({
  providerId,
  steps,
  slide,
  children,
}: {
  providerId: string
  steps: readonly GuideStep[]
  slide: number
  children?: ReactNode
}) {
  const step = steps[slide]
  if (step === undefined) return null

  return (
    <div className={styles.walk}>
      <p className={styles.walkCount}>
        Step {slide + 1} of {steps.length}
      </p>

      {/* Announced as it changes: for a screen reader this sentence is the whole of the step. */}
      <p className={styles.walkText} aria-live="polite">
        {step.text}
      </p>

      {step.picture !== null ? <GuidePictureView picture={step.picture} /> : children}

      {step.link !== null && (
        <Button
          variant="plain"
          icon={ExternalLink}
          className={styles.walkLink}
          onClick={() => {
            // The page by name. Which address that is belongs to the core.
            void providerOpenSetup(providerId, step.link?.page)
          }}
        >
          {step.link.label}
        </Button>
      )}

      {step.aside !== null && <p className={styles.walkAside}>{step.aside}</p>}
    </div>
  )
}

/**
 * What the provider's sign-in page is about to show, said before the browser opens.
 *
 * Google puts "Google hasn't verified this app" in front of every sign-in to Halcyon, and the
 * way past it is a link marked "unsafe". Nobody who meets that unprepared should carry on, and
 * mostly they do not. So the warning is named here first, with the reason, and then each of
 * Google's screens is shown in turn with the thing to press marked.
 */
function SignInNoticeStep({
  provider,
  warning,
  slide,
  onUseAppPassword,
}: {
  provider: ProviderInfo
  warning: SignInWarning
  slide: number
  onUseAppPassword: () => void
}) {
  return (
    <div className={cx(styles.step, styles.walkStep)}>
      {/* The provider's own words for it, so that it is recognised when it arrives. */}
      <p className={styles.prose}>
        Before it lets Halcyon in, {provider.displayName} shows a warning: &ldquo;{warning.heading}
        &rdquo;. {warning.explanation}
      </p>

      <GuideWalk providerId={provider.id} steps={warning.steps} slide={slide} />

      <div className={styles.walkDoors}>
        {/* The way in with no warning at all. */}
        {provider.appPassword !== null && (
          <Button variant="plain" onClick={onUseAppPassword}>
            Use an App Password Instead
          </Button>
        )}

        <HelpButton provider={provider} />
      </div>
    </div>
  )
}

/** What happened to the browser sign-in, for someone who has just been brought here by it. */
const FALLBACK_LEAD: Record<FallbackReason, (provider: string) => string> = {
  cancelled: (provider) => `The ${provider} sign-in was cancelled.`,
  timedOut: (provider) => `The ${provider} sign-in was not finished.`,
  refused: (provider) => `${provider} turned the sign-in down.`,
  browser: () => 'Halcyon could not open your browser.',
}

/**
 * How to make an app password, and the box it goes in.
 *
 * A step of its own, one screen at a time, with a picture of each of Google's pages and a
 * button that opens it. It was one paragraph under the password box, which named a page and a
 * setting and left the order to the reader, and the order is the instruction: Google's app
 * passwords page does not exist for an account without 2-Step Verification, and nothing there
 * says why.
 *
 * The box is the last screen. Somebody who already has an app password can go straight to it.
 */
function AppPasswordStep({
  provider,
  route,
  slide,
  fellBack,
  password,
  onEdit,
  onSkip,
  onUseBrowserSignIn,
}: {
  provider: ProviderInfo
  route: AppPasswordRoute
  slide: number
  /** Set when a browser sign-in that did not finish is what brought the user here. */
  fellBack: FallbackReason | null
  password: string
  onEdit: (value: string) => void
  onSkip: () => void
  onUseBrowserSignIn: () => void
}) {
  // Not where the browser sign-in cannot work: it would be a way to a step that only fails.
  const canUseBrowser = !provider.needsOauthClient
  const atBox = slide >= route.steps.length - 1

  return (
    <div className={cx(styles.step, styles.walkStep)}>
      {fellBack !== null && (
        <p className={styles.callout} role="status">
          {FALLBACK_LEAD[fellBack](provider.displayName)} {route.afterFailedSignIn}
        </p>
      )}

      <p className={styles.prose}>{route.note}</p>

      <GuideWalk providerId={provider.id} steps={route.steps} slide={slide}>
        {/* Focused as it appears: the letters are on the clipboard, and the next thing anyone
            does on this screen is paste them. */}
        <TextField
          label="App Password"
          type="password"
          autoComplete="current-password"
          autoFocus
          value={password}
          onChange={(event) => {
            onEdit(event.currentTarget.value)
          }}
        />
      </GuideWalk>

      <div className={styles.walkDoors}>
        {/* Three screens of how to make one are three too many for someone holding one. */}
        {!atBox && (
          <Button variant="plain" onClick={onSkip}>
            I Already Have One
          </Button>
        )}

        {canUseBrowser && (
          <Button variant="plain" onClick={onUseBrowserSignIn}>
            Sign In with {provider.displayName} Instead
          </Button>
        )}

        <HelpButton provider={provider} />
      </div>
    </div>
  )
}

/** Opens Halcyon's own instructions for a provider, where it has a page of them. */
function HelpButton({ provider }: { provider: ProviderInfo }) {
  if (provider.helpUrl === null) return null

  return (
    <Button
      variant="plain"
      icon={ExternalLink}
      onClick={() => {
        void providerOpenSetup(provider.id, 'help')
      }}
    >
      Full Instructions
    </Button>
  )
}

function ServersStep({
  imap,
  smtp,
  explanation,
  onEdit,
}: {
  imap: ServerInput | null
  smtp: ServerInput | null
  explanation: string | null
  onEdit: (which: 'imap' | 'smtp', patch: Partial<ServerInput>) => void
}) {
  return (
    <div className={styles.step}>
      {explanation !== null && <p className={styles.note}>{explanation}</p>}

      <ServerFields legend="Incoming (IMAP)" which="imap" value={imap} onEdit={onEdit} />
      <ServerFields legend="Outgoing (SMTP)" which="smtp" value={smtp} onEdit={onEdit} />
    </div>
  )
}

function ServerFields({
  legend,
  which,
  value,
  onEdit,
}: {
  legend: string
  which: 'imap' | 'smtp'
  value: ServerInput | null
  onEdit: (which: 'imap' | 'smtp', patch: Partial<ServerInput>) => void
}) {
  return (
    <fieldset className={styles.fieldset}>
      <legend className={styles.legend}>{legend}</legend>

      <div className={styles.serverRow}>
        <TextField
          label="Server"
          className={styles.host}
          value={value?.host ?? ''}
          onChange={(event) => {
            onEdit(which, { host: event.currentTarget.value })
          }}
        />

        <TextField
          label="Port"
          type="number"
          inputMode="numeric"
          className={styles.port}
          value={String(value?.port ?? '')}
          onChange={(event) => {
            const port = Number.parseInt(event.currentTarget.value, 10)
            onEdit(which, { port: Number.isNaN(port) ? 0 : port })
          }}
        />
      </div>

      {/* `ServerInput.security` is a plain string on the wire, and these two spellings are the
          ones the core parses (`ServerInput::into_settings`, case-insensitively). Narrowed here
          so the popup always shows one of its own options rather than a blank for anything else. */}
      <Select
        label="Encryption"
        className={styles.security}
        options={SECURITY_OPTIONS}
        value={value?.security === 'starttls' ? 'starttls' : 'tls'}
        onValueChange={(security) => {
          onEdit(which, { security })
        }}
      />
    </fieldset>
  )
}

/** The two spellings `ServerInput::into_settings` accepts. */
const SECURITY_OPTIONS: readonly SelectOption<'tls' | 'starttls'>[] = [
  { value: 'tls', label: 'TLS/SSL' },
  { value: 'starttls', label: 'STARTTLS' },
]

/**
 * An error from the core is already a sentence written for a user. Anything else is a
 * thrown `Error`, whose message is not — so it gets a generic line rather than being shown
 * raw.
 */
/** The core's error code, when the error is one of the core's. */
function codeOf(error: unknown): string | null {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const { code } = error
    if (typeof code === 'string') return code
  }
  return null
}

function messageOf(error: unknown): string {
  if (typeof error === 'object' && error !== null && 'message' in error) {
    const { message } = error
    if (typeof message === 'string' && message.length > 0) return message
  }
  return 'Something went wrong. Please try again.'
}

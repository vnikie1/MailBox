/**
 * The IPC client. docs/03-architecture.md §4.
 *
 * The UI reaches the core through this module and nowhere else — standing rule 9 means
 * there is never a network call on this side of the seam, and standing rule 14 means
 * changes arrive as events rather than by polling.
 *
 * Every entry point also has a browser path. That is not a mock of the app: it is what
 * the shell genuinely is when served by Vite rather than hosted in a WebView, and it is
 * what Playwright and the Phase 1 component gallery run against. Where the browser can
 * answer honestly (the OS theme, reduced transparency, window focus) it does; where it
 * cannot (a DWM material) it reports the truth, which is that there is none.
 */

import { invoke, isTauri } from '@tauri-apps/api/core'
import { emit, listen, type UnlistenFn } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { getCurrentWindow } from '@tauri-apps/api/window'

import {
  DEFAULT_APPEARANCE,
  type Appearance,
  type DisplayPreferences,
  type ThemePreference,
  type ThemeName,
} from './appearance'

export const runningInTauri: boolean = isTauri()

/**
 * The sentence out of whatever the core rejected a command with.
 *
 * A rejected Tauri command arrives as `{ code, message }` — `AppError` in `ipc/mail.rs` is a
 * plain `#[derive(Serialize)]` struct, not an `Error` — so the reflex
 * `cause instanceof Error ? cause.message : String(cause)` renders every one of them as
 * "[object Object]": the exact error class the catch was written for is the one it cannot
 * read.
 *
 * This lived in `app/queries.ts` and was not exported, so the Settings window — a separate
 * React root that reaches the same commands — could not use it, and the one `.catch()` in the
 * accounts pane used the broken idiom instead. It belongs here, with the module that knows
 * what a rejection from the core looks like.
 */
export function reasonFor(cause: unknown): string {
  if (cause instanceof Error) return cause.message
  // `'message' in cause` already narrows the type, so no assertion is needed here.
  if (typeof cause === 'object' && cause !== null && 'message' in cause) {
    return String(cause.message)
  }
  return String(cause)
}

/**
 * The core's machine-readable code from a rejection — `timedOut`, `needsReauth` and the rest —
 * or `undefined` for anything that did not come from the core. `reasonFor`'s twin, for the
 * callers that have to branch rather than display.
 */
export function codeFor(cause: unknown): string | undefined {
  if (typeof cause === 'object' && cause !== null && 'code' in cause) {
    return String(cause.code)
  }
  return undefined
}

/* ------------------------------------------------------------------ appearance */

function browserAppearance(): Appearance {
  const dark = window.matchMedia('(prefers-color-scheme: dark)').matches
  const reduceTransparency = window.matchMedia('(prefers-reduced-transparency: reduce)').matches
  return {
    ...DEFAULT_APPEARANCE,
    theme: (dark ? 'dark' : 'light') satisfies ThemeName,
    reduceTransparency,
  }
}

export async function getAppearance(): Promise<Appearance> {
  if (!runningInTauri) return browserAppearance()
  return invoke<Appearance>('appearance_get')
}

export async function onAppearanceChanged(
  handler: (appearance: Appearance) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) {
    const queries = [
      window.matchMedia('(prefers-color-scheme: dark)'),
      window.matchMedia('(prefers-reduced-transparency: reduce)'),
    ]
    const relay = () => {
      handler(browserAppearance())
    }
    queries.forEach((q) => {
      q.addEventListener('change', relay)
    })
    return () => {
      queries.forEach((q) => {
        q.removeEventListener('change', relay)
      })
    }
  }
  return listen<Appearance>('system:appearance', (event) => {
    handler(event.payload)
  })
}

/* --------------------------------------------------------------- window chrome */

export async function onWindowFocusChanged(
  handler: (focused: boolean) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) {
    const onFocus = () => {
      handler(true)
    }
    const onBlur = () => {
      handler(false)
    }
    window.addEventListener('focus', onFocus)
    window.addEventListener('blur', onBlur)
    return () => {
      window.removeEventListener('focus', onFocus)
      window.removeEventListener('blur', onBlur)
    }
  }
  return getCurrentWindow().onFocusChanged(({ payload }) => {
    handler(payload)
  })
}

/* -------------------------------------------------------------------------- mail */

import type { AccountRow } from './generated/AccountRow'
import type { ComposeAddress } from './generated/ComposeAddress'
import type { DescribedFiles } from './generated/DescribedFiles'
import type { CrashReport } from './generated/CrashReport'
import type { ImportRequest } from './generated/ImportRequest'
import type { ImportSource } from './generated/ImportSource'
import type { TransferProgress } from './generated/TransferProgress'
import type { UpdateStatus } from './generated/UpdateStatus'
import type { FlagPatch } from './generated/FlagPatch'
import type { ListQuery } from './generated/ListQuery'
import type { EmlMessage } from './generated/EmlMessage'
import type { MailboxRow } from './generated/MailboxRow'
export type { ImportFolder } from './generated/ImportFolder'
export type { ImportRequest } from './generated/ImportRequest'
export type { ImportSource } from './generated/ImportSource'
export type { TransferProgress } from './generated/TransferProgress'
export type { TransferResult } from './generated/TransferResult'
export type { UpdateStatus } from './generated/UpdateStatus'
export type { MailtoRequest } from './generated/MailtoRequest'
import type { MailtoRequest } from './generated/MailtoRequest'
import type { MessageFull } from './generated/MessageFull'
import type { MessageRow } from './generated/MessageRow'
import type { Page } from './generated/Page'
import type { SearchQuery } from './generated/SearchQuery'

import * as browser from '@/mock/browserStore'

/**
 * The mail commands. docs/03-architecture.md §4.
 *
 * Every signature here comes from `./generated/`, which `cargo test` writes from the Rust
 * types. Renaming a field on one side without the other is a TypeScript error rather than
 * an `undefined` discovered at runtime.
 *
 * Each has a browser path, backed by `src/mock/browserStore.ts`. That is not a mock of the
 * app — it is what the app genuinely is when served by Vite instead of hosted in a WebView,
 * and it is what the Playwright suite drives. The two implementations match deliberately,
 * down to the keyset cursor semantics.
 */

export async function accountsList(): Promise<AccountRow[]> {
  if (!runningInTauri) return browser.accountsList()
  return invoke<AccountRow[]>('accounts_list')
}

export async function mailboxesTree(accountId?: number): Promise<MailboxRow[]> {
  if (!runningInTauri) return browser.mailboxesTree(accountId)
  return invoke<MailboxRow[]>('mailboxes_tree', { accountId: accountId ?? null })
}

export async function messagesPage(query: ListQuery): Promise<Page<MessageRow>> {
  if (!runningInTauri) return browser.messagesPage(query)
  return invoke<Page<MessageRow>>('messages_page', { query })
}

export async function messageGet(id: number): Promise<MessageFull | null> {
  if (!runningInTauri) return browser.messageGet(id)
  return invoke<MessageFull | null>('message_get', { id })
}

/**
 * Every message in the conversation the given message belongs to, oldest first.
 *
 * Takes a **message** id. It used to be called with one while both sides treated it as a
 * thread id, so only the oldest message of any conversation opened as a conversation.
 */
export async function threadGet(messageId: number): Promise<MessageFull[]> {
  if (!runningInTauri) return browser.threadGet(messageId)
  return invoke<MessageFull[]>('thread_get', { messageId })
}

export async function searchMessages(query: SearchQuery): Promise<MessageRow[]> {
  if (!runningInTauri) return browser.search(query)
  return invoke<MessageRow[]>('search', { query })
}

export async function msgSetFlags(ids: number[], patch: FlagPatch): Promise<number> {
  if (!runningInTauri) return browser.setFlags(ids, patch).changed
  return invoke<number>('msg_set_flags', { ids, patch })
}

/**
 * Toggles read and unread, with the core deciding which way. Ctrl+U.
 *
 * The direction is not passed in: the window would have to keep its own idea of what is read,
 * which is a second copy of state the database already holds and is stale the moment another
 * client marks something read. Returns the state everything ended up in.
 */
export async function msgToggleRead(ids: number[]): Promise<boolean> {
  if (!runningInTauri) return true
  return invoke<boolean>('msg_toggle_read', { ids })
}

/** Toggles the flag, with the core deciding the direction. Ctrl+L. */
export async function msgToggleFlag(ids: number[]): Promise<boolean> {
  if (!runningInTauri) return true
  return invoke<boolean>('msg_toggle_flag', { ids })
}

/**
 * Archives into each message's *own* account Archive. Ctrl+Shift+A.
 *
 * Resolved per message in the core, because "All Inboxes" means a selection routinely spans
 * two accounts and there is no single archive to move it to.
 */
export async function msgArchive(ids: number[]): Promise<number> {
  if (!runningInTauri) return 0
  return invoke<number>('msg_archive', { ids })
}

export async function msgMove(ids: number[], mailboxId: number): Promise<number> {
  if (!runningInTauri) return browser.moveTo(ids, mailboxId).changed
  return invoke<number>('msg_move', { ids, mailboxId })
}

export async function msgDelete(ids: number[], permanent: boolean): Promise<number> {
  if (!runningInTauri) return browser.remove(ids, permanent).changed
  return invoke<number>('msg_delete', { ids, permanent })
}

export interface MailboxChanged {
  mailboxId: number
  unread: number
  total: number
}

/**
 * The core pushes these; the UI invalidates query keys in response and never polls
 * (standing rule 14).
 *
 * In the browser there is no core to push, so mutations there notify through the same
 * channel synchronously — the UI cannot tell the difference, which is the point.
 */
type Listener<T> = (payload: T) => void

const browserBus = new EventTarget()

export function notifyBrowserMailboxChange(mailboxIds: number[]): void {
  if (runningInTauri) return
  for (const entry of browser.mailboxCounts(mailboxIds)) {
    browserBus.dispatchEvent(new CustomEvent('mailbox:changed', { detail: entry }))
  }
}

export async function onMailboxChanged(handler: Listener<MailboxChanged>): Promise<UnlistenFn> {
  if (!runningInTauri) {
    const relay = (event: Event) => {
      handler((event as CustomEvent<MailboxChanged>).detail)
    }
    browserBus.addEventListener('mailbox:changed', relay)
    return () => {
      browserBus.removeEventListener('mailbox:changed', relay)
    }
  }

  return listen<MailboxChanged>('mailbox:changed', (event) => {
    handler(event.payload)
  })
}

export async function onMessagesUpdated(handler: Listener<number[]>): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<number[]>('messages:updated', (event) => {
    handler(event.payload)
  })
}

/**
 * What "now" means to the store the UI is talking to.
 *
 * In the app this is the clock, because the mail has real dates. In the browser it is the
 * instant the browser fixtures were generated relative to — a real clock there would put
 * every fixture in the past and empty the Today section, and the visual baselines would
 * shift every time they were regenerated.
 *
 * One function rather than a conditional at each call site, so the two halves cannot
 * disagree about which day it is.
 */
export function storeNow(): Date {
  return runningInTauri ? new Date() : browser.BROWSER_NOW
}

/* --------------------------------------------------------------------- accounts */

import type { AccountDetail } from './generated/AccountDetail'
import type { AccountInput } from './generated/AccountInput'
import type { AddedAccount } from './generated/AddedAccount'
import type { DiagnosticReport } from './generated/DiagnosticReport'
import type { DiscoveryResult } from './generated/DiscoveryResult'
import type { OAuthClientStatus } from './generated/OAuthClientStatus'
import type { ProviderInfo } from './generated/ProviderInfo'
import type { ProviderPage } from './generated/ProviderPage'
import type { ServerInput } from './generated/ServerInput'

/**
 * The account commands. docs/04 Phase 4.
 *
 * **No function here carries a secret out of the core.** A password goes in, to
 * `accountAddPassword` and `accountTest`, and is never returned by anything — there is no
 * `credentialGet` to call. Standing rule 12 holds on this side of the seam as well.
 *
 * The browser path is deliberately partial, and says so rather than pretending. A page
 * served by Vite has no Credential Manager and no way to open a TLS connection to port 993,
 * so the two commands that need those refuse in plain words. Everything that is genuinely
 * possible in a browser — the provider list, the known-domain lookups, editing and removing
 * accounts in the in-memory store — works for real, which is what the Playwright suite
 * drives.
 */

export async function providersList(): Promise<ProviderInfo[]> {
  if (!runningInTauri) return browser.providersList()
  return invoke<ProviderInfo[]>('providers_list')
}

export async function accountDiscover(email: string): Promise<DiscoveryResult | null> {
  if (!runningInTauri) return browser.accountDiscover(email)
  return invoke<DiscoveryResult | null>('account_discover', { email })
}

export interface TestRequest {
  email: string
  provider: string
  password?: string | undefined
  imap?: ServerInput | undefined
  smtp?: ServerInput | undefined
}

export async function accountTest(request: TestRequest): Promise<DiagnosticReport> {
  if (!runningInTauri) return browser.accountTest()
  return invoke<DiagnosticReport>('account_test', {
    email: request.email,
    provider: request.provider,
    password: request.password ?? null,
    imap: request.imap ?? null,
    smtp: request.smtp ?? null,
  })
}

export async function accountAddPassword(
  input: AccountInput,
  password: string,
): Promise<AddedAccount> {
  if (!runningInTauri) return browser.accountAdd()
  return invoke<AddedAccount>('account_add_password', { input, password })
}

/**
 * Signs in again to an existing OAuth account, keeping its mail.
 *
 * Opens the provider's page in the real browser and resolves once the tokens are stored, so it
 * is slow by nature -- the user has to type a password and probably approve a second factor.
 * Only the credential is replaced; the account and everything in it stay put.
 */
export async function accountReauth(id: number): Promise<void> {
  if (!runningInTauri) return
  await invoke('account_reauth', { id })
}

export async function accountAddOauth(input: AccountInput): Promise<AddedAccount> {
  if (!runningInTauri) return browser.accountAdd()
  return invoke<AddedAccount>('account_add_oauth', { input })
}

/**
 * Gives up on the browser sign-in under way. The pending `accountAddOauth` then fails with the
 * code `cancelled`. L30 in the 2026-11-14 audit: the wait was five minutes with nothing to end it.
 */
export async function oauthCancel(): Promise<void> {
  if (!runningInTauri) return
  return invoke<undefined>('oauth_cancel')
}

export async function accountsDetail(): Promise<AccountDetail[]> {
  if (!runningInTauri) return browser.accountsDetail()
  return invoke<AccountDetail[]>('accounts_detail')
}

export async function accountUpdate(
  id: number,
  patch: {
    displayName?: string | undefined
    color?: string | null | undefined
    syncEnabled?: boolean | undefined
  },
): Promise<void> {
  if (!runningInTauri) {
    browser.accountUpdate(id, patch)
    return
  }
  await invoke('account_update', {
    id,
    displayName: patch.displayName ?? null,
    // `undefined` means "leave it alone" and `null` means "clear it". The two are told apart
    // by an object rather than by nesting: the core used to take `Option<Option<String>>`,
    // which cannot express the difference over JSON at all — serde resolves a null against
    // the outer option — and the array this once sent to get around that was rejected as
    // "invalid type: sequence, expected a string", so no colour change ever reached the
    // database. See `ColorChange` in ipc/accounts.rs.
    color: patch.color === undefined ? null : { value: patch.color },
    syncEnabled: patch.syncEnabled ?? null,
  })
}

export async function accountsReorder(ids: number[]): Promise<void> {
  if (!runningInTauri) {
    browser.accountsReorder(ids)
    return
  }
  await invoke('accounts_reorder', { ids })
}

export async function accountRemove(id: number): Promise<void> {
  if (!runningInTauri) {
    browser.accountRemove(id)
    return
  }
  await invoke('account_remove', { id })
}

export async function oauthClientGet(provider: string): Promise<OAuthClientStatus> {
  if (!runningInTauri) return browser.oauthClientGet(provider)
  return invoke<OAuthClientStatus>('oauth_client_get', { provider })
}

export async function oauthClientSet(
  provider: string,
  clientId: string,
  clientSecret?: string,
): Promise<void> {
  if (!runningInTauri) {
    browser.oauthClientSet(provider, clientId)
    return
  }
  await invoke('oauth_client_set', {
    provider,
    clientId,
    clientSecret: clientSecret ?? null,
  })
}

/**
 * Opens one of a provider's pages in the browser: its setup page, or the one named. Which
 * address that is belongs to the core: only the provider and the page's name go over.
 */
export async function providerOpenSetup(
  provider: string,
  page: ProviderPage = 'setup',
): Promise<void> {
  if (!runningInTauri) {
    // A browser can open its own tab, and doing the real thing is better than refusing.
    const url = browser.providerSetupUrl(provider, page)
    if (url !== null) window.open(url, '_blank', 'noopener,noreferrer')
    return
  }
  await invoke('provider_open_setup', { provider, page })
}

export async function onAccountsChanged(handler: () => void): Promise<UnlistenFn> {
  if (!runningInTauri) {
    const relay = () => {
      handler()
    }
    browserBus.addEventListener('accounts:changed', relay)
    return () => {
      browserBus.removeEventListener('accounts:changed', relay)
    }
  }
  return listen('accounts:changed', () => {
    handler()
  })
}

export function notifyBrowserAccountsChanged(): void {
  if (runningInTauri) return
  browserBus.dispatchEvent(new Event('accounts:changed'))
}

/* ------------------------------------------------------------------------- sync */

export interface SyncProgress {
  accountId: number
  mailbox: string
  written: number
  usable: boolean
  done: boolean
}

export interface SyncAccountError {
  accountId: number
  message: string
  retryInSeconds: number
  needsReauth: boolean
}

export interface SyncActivity {
  accountId: number
  /** True for a real IDLE notification, false for a tick of the polling fallback. */
  live: boolean
}

/**
 * The sync commands. docs/06 Phase 5.
 *
 * Both return as soon as the work is *scheduled*. A first sync of a large mailbox takes
 * minutes, and an IPC call that blocked for minutes would make the window look hung — the
 * events below are how the UI follows along (standing rule 14: events, never polling).
 *
 * There is no browser path. A page served by Vite cannot open an IMAP connection, and a
 * fake one would be a command that returns a plausible shape and does nothing — standing
 * rule 18. The browser store's mail is generated, not synced, and says so.
 */
/**
 * Marks everything unread in one mailbox as read. Returns how many changed.
 *
 * A command rather than a loop over `messagesPage`, because that query hides snoozed mail —
 * so a version driven from here would leave those messages unread and the badge non-zero, on
 * the one action whose whole promise is that the count goes to nought.
 */
export async function mailboxMarkRead(mailboxId: number): Promise<number> {
  if (!runningInTauri) {
    const changed = browser.mailboxMarkRead(mailboxId)
    notifyBrowserMailboxChange([mailboxId])
    return changed
  }
  return invoke<number>('mailbox_mark_read', { mailboxId })
}

/* ------------------------------------------------------------ mailbox structure */

export type { EraseTarget } from './generated/EraseTarget'
import type { EraseTarget } from './generated/EraseTarget'
export type { MailboxUse } from './generated/MailboxUse'
import type { MailboxUse } from './generated/MailboxUse'
export type { FavouriteRow } from './generated/FavouriteRow'
import type { FavouriteRow } from './generated/FavouriteRow'
export type { BuiltinFavourite } from './generated/BuiltinFavourite'

/**
 * The mailbox context menu's commands. `ipc/folders.rs`.
 *
 * Each changes the local tree at once and queues the server half, like every other action
 * (standing rule 10). A server that later refuses a change says so through `mailbox:refused`,
 * after the core has put the tree back.
 *
 * The browser path is the in-memory store, which is real in the same sense its moves and
 * deletes are: the sidebar the Playwright suite drives is built from it.
 */
export async function mailboxCreate(
  accountId: number,
  parentId: number | null,
  name: string,
): Promise<number> {
  if (!runningInTauri) {
    const id = browser.mailboxCreate(accountId, parentId, name)
    notifyBrowserMailboxesChanged(accountId)
    return id
  }
  return invoke<number>('mailbox_create', { accountId, parentId, name })
}

export async function mailboxRename(mailboxId: number, name: string): Promise<void> {
  if (!runningInTauri) {
    notifyBrowserMailboxesChanged(browser.mailboxRename(mailboxId, name))
    return
  }
  await invoke('mailbox_rename', { mailboxId, name })
}

/** Deletes a mailbox, everything inside it, and all their mail. Returns how many messages. */
export async function mailboxDelete(mailboxId: number): Promise<number> {
  if (!runningInTauri) {
    const deleted = browser.mailboxDelete(mailboxId)
    // Zero counts, as the core sends them: `mailboxCounts` cannot read back rows that are gone,
    // and a list still showing the deleted folder has to be told to let go of it.
    for (const id of deleted.mailboxIds) {
      browserBus.dispatchEvent(
        new CustomEvent('mailbox:changed', { detail: { mailboxId: id, unread: 0, total: 0 } }),
      )
    }
    notifyBrowserMailboxesChanged(deleted.accountId)
    return deleted.messages
  }
  return invoke<number>('mailbox_delete', { mailboxId })
}

/** Erase Deleted Items and Erase Junk Mail. Returns how many messages were erased here. */
export async function mailboxErase(accountId: number, target: EraseTarget): Promise<number> {
  if (!runningInTauri) {
    const erased = browser.mailboxErase(accountId, target)
    notifyBrowserMailboxChange([erased.mailboxId])
    return erased.messages
  }
  return invoke<number>('mailbox_erase', { accountId, target })
}

/**
 * Add to Favourites and Remove from Favourites. `before` is where a mailbox dragged into
 * Favourites was dropped — the favourite it goes in front of; without it, the end.
 */
export async function mailboxSetFavourite(
  mailboxId: number,
  favourite: boolean,
  before: number | null = null,
): Promise<void> {
  if (!runningInTauri) {
    notifyBrowserMailboxesChanged(browser.mailboxSetFavourite(mailboxId, favourite, before))
    return
  }
  await invoke('mailbox_set_favourite', { mailboxId, favourite, before })
}

/** Favourites in order: the rows every sidebar starts with, and the mailboxes added to them. */
export async function favouritesList(): Promise<FavouriteRow[]> {
  if (!runningInTauri) return browser.favouritesList()
  return invoke<FavouriteRow[]>('favourites_list')
}

/** Moves a favourite in front of `before`, or to the end. */
export async function favouriteMove(favouriteId: number, before: number | null): Promise<void> {
  if (!runningInTauri) {
    browser.favouriteMove(favouriteId, before)
    notifyBrowserMailboxesChanged(0)
    return
  }
  await invoke('favourite_move', { favouriteId, before })
}

/** Use This Mailbox As. The mailbox takes the role, and whichever had it gives it up. */
export async function mailboxUseAs(mailboxId: number, usage: MailboxUse): Promise<void> {
  if (!runningInTauri) {
    notifyBrowserMailboxesChanged(browser.mailboxUseAs(mailboxId, usage))
    return
  }
  await invoke('mailbox_use_as', { mailboxId, usage })
}

/**
 * Rebuild: the mailbox is read from the server again by the sync this starts, and
 * `mailbox:rebuilt` says when it has been.
 */
export async function mailboxRebuild(mailboxId: number): Promise<void> {
  if (!runningInTauri) {
    // The browser's mail is generated rather than synced, so there is nothing to read again —
    // but the menu's promise is a finish, and it gets one, after a pause a real one would take.
    const rebuilt = browser.mailboxRebuild(mailboxId)
    window.setTimeout(() => {
      browserBus.dispatchEvent(new CustomEvent('mailbox:rebuilt', { detail: rebuilt }))
    }, 300)
    return
  }
  await invoke('mailbox_rebuild', { mailboxId })
}

export interface MailboxRebuilt {
  accountId: number
  mailboxId: number
  /** How many messages the mailbox holds here now. */
  messages: number
}

/** A rebuild the sync has finished. */
export async function onMailboxRebuilt(
  handler: (rebuilt: MailboxRebuilt) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) {
    const relay = (event: Event) => {
      handler((event as CustomEvent<MailboxRebuilt>).detail)
    }
    browserBus.addEventListener('mailbox:rebuilt', relay)
    return () => {
      browserBus.removeEventListener('mailbox:rebuilt', relay)
    }
  }
  return listen<MailboxRebuilt>('mailbox:rebuilt', (event) => {
    handler(event.payload)
  })
}

export interface MailboxRefused {
  accountId: number
  /** What was refused, what happened as a result, and the server's own words. */
  message: string
}

/** A mailbox change the server turned down, after the core has put the tree back. */
export async function onMailboxRefused(
  handler: (refused: MailboxRefused) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<MailboxRefused>('mailbox:refused', (event) => {
    handler(event.payload)
  })
}

export async function syncNow(accountId: number): Promise<void> {
  if (!runningInTauri) return
  await invoke('sync_now', { accountId })
}

export async function syncAll(): Promise<void> {
  if (!runningInTauri) return
  await invoke('sync_all')
}

/**
 * Starts the per-account IDLE watchers, so new mail arrives without being asked for.
 *
 * Idempotent: call it on launch and again whenever accounts change rather than tracking what
 * is already running. Starting a second watcher for an account would double every
 * notification and hold a connection the account's budget does not have — the core checks,
 * but the caller should not rely on that being the only guard.
 */
export async function syncWatch(): Promise<void> {
  if (!runningInTauri) return
  await invoke('sync_watch')
}

/**
 * Fires when the server itself reports a change — a real IDLE notification, or a tick of the
 * polling fallback on a server without IDLE.
 */
export async function onSyncActivity(
  handler: (activity: SyncActivity) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<SyncActivity>('sync:activity', (event) => {
    handler(event.payload)
  })
}

export async function onSyncProgress(
  handler: (progress: SyncProgress) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<SyncProgress>('sync:progress', (event) => {
    handler(event.payload)
  })
}

export async function onMessagesAdded(handler: (mailboxId: number) => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<number>('messages:added', (event) => {
    handler(event.payload)
  })
}

export async function onMailboxesChanged(
  handler: (accountId: number) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) {
    // The browser store's folder commands announce themselves here, the way the core's do.
    const relay = (event: Event) => {
      handler((event as CustomEvent<number>).detail)
    }
    browserBus.addEventListener('mailboxes:changed', relay)
    return () => {
      browserBus.removeEventListener('mailboxes:changed', relay)
    }
  }
  return listen<number>('mailboxes:changed', (event) => {
    handler(event.payload)
  })
}

export function notifyBrowserMailboxesChanged(accountId: number): void {
  if (runningInTauri) return
  browserBus.dispatchEvent(new CustomEvent('mailboxes:changed', { detail: accountId }))
}

export async function onAccountError(
  handler: (error: SyncAccountError) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<SyncAccountError>('account:error', (event) => {
    handler(event.payload)
  })
}

/**
 * Fires when an account has been signed in again and the new sign-in is stored.
 *
 * The core has already proved it works — the re-authentication only stores a token that has
 * just signed in to the account's own mailbox — so whatever refusal the window is showing for
 * the account is out of date the moment this arrives. From the core rather than from the button
 * that started it, because Settings is a separate window and cannot reach the sidebar's state.
 */
export async function onAccountReauthenticated(
  handler: (accountId: number) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<number>('account:reauthenticated', (event) => {
    handler(event.payload)
  })
}

/**
 * Downloads the bodies for these messages if they are not already cached.
 *
 * docs/06 Phase 5 §3 — lazy fetch on selection, plus a prefetch of the next three rows.
 * Messages already held cost nothing, so the caller need not track what it has.
 *
 * Returns once the work is scheduled; `messages:updated` says it arrived.
 */
export async function bodiesEnsure(accountId: number, messageIds: number[]): Promise<void> {
  if (!runningInTauri) return
  if (messageIds.length === 0) return
  await invoke('bodies_ensure', { accountId, messageIds })
}

/* ---------------------------------------------------------------- message rendering */

import type { HostMismatch } from './generated/HostMismatch'
import type { LinkOutcome } from './generated/LinkOutcome'
import type { Rendered } from './generated/Rendered'
import type { AttachmentData } from './generated/AttachmentData'
import type { SavedAll } from '@/lib/generated/SavedAll'
import type { OutgoingMessage } from './generated/OutgoingMessage'
import type { PickedFile } from './generated/PickedFile'
import type { OutboxRow } from './generated/OutboxRow'
import type { ReplyDraft } from './generated/ReplyDraft'
import type { Contact } from './generated/Contact'
import type { DraftState } from './generated/DraftState'
import type { LoadedDraft } from './generated/LoadedDraft'
import type { Signature } from './generated/Signature'

/**
 * A message body, sanitised and ready for the sandboxed frame. docs/03 §6.
 *
 * This is the **only** way message HTML reaches the UI, and the core sanitises on every call.
 * There is deliberately no command that returns the stored HTML unprocessed — the sanitiser
 * cannot be forgotten because there is nothing else to call.
 *
 * `loadRemote` is the user's explicit, per-message consent.
 */
export async function messageBody(messageId: number, loadRemote: boolean): Promise<Rendered> {
  if (!runningInTauri) {
    // A browser has no `.eml` cache and no core to proxy through. Refusing is honest;
    // rendering the raw stored HTML here would be the one place the sanitiser is skipped.
    return {
      html: '<pre class="halcyon-plain">Message bodies are only available in the desktop app.</pre>',
      blockedRemote: 0,
      loadedRemote: 0,
      failedRemote: 0,
      inlined: 0,
      fromPlainText: true,
      css: '',
    }
  }
  return invoke<Rendered>('message_body', { messageId, loadRemote })
}

/**
 * Opens a link from a message in the default browser. docs/03 §6.6.
 *
 * Returns without opening when the visible link text names a different host from the real
 * destination — the caller confirms first. `visibleText` is what the message displayed.
 */
export async function openExternal(url: string, visibleText: string): Promise<LinkOutcome> {
  if (!runningInTauri) {
    window.open(url, '_blank', 'noopener,noreferrer')
    return { opened: true, mismatch: null }
  }
  return invoke<LinkOutcome>('open_external', { url, visibleText })
}

/** Opens a link the user has confirmed despite a host mismatch. */
export async function openExternalConfirmed(mismatch: HostMismatch): Promise<void> {
  if (!runningInTauri) {
    window.open(mismatch.url, '_blank', 'noopener,noreferrer')
    return
  }
  await invoke('open_external_confirmed', { url: mismatch.url })
}

/* ------------------------------------------------------------------- attachments */

/**
 * An attachment's bytes, as a `data:` URI the previewer can show directly.
 *
 * Only ever a type the core considers previewable — an image, text, JSON or a PDF. Anything
 * else is refused there rather than here: the decision about what the app will render is a
 * security decision, and it belongs on the side of the boundary that cannot be bypassed.
 */
export async function attachmentPreview(attachmentId: number): Promise<AttachmentData> {
  if (!runningInTauri) throw new Error('Attachments are only available in the app.')
  return invoke<AttachmentData>('attachment_preview', { attachmentId })
}

/**
 * Saves an attachment, asking the user where. Resolves to `null` if they cancelled.
 *
 * There is deliberately no "open" — see `ipc/attachments.rs`. Saving puts the file where the
 * user chose, with the shell's own warnings intact when they open it themselves.
 */
/**
 * Saves every attachment on a message into one folder, asked for once.
 *
 * Not a loop over `attachmentSave`: that opens a file dialog per attachment, so a message with
 * six receipts would ask the user where to put a file six times.
 */
export async function attachmentsSaveAll(messageId: number): Promise<SavedAll> {
  if (!runningInTauri) return { directory: null, saved: 0, failed: [] }
  return invoke<SavedAll>('attachments_save_all', { messageId })
}

export async function attachmentSave(attachmentId: number): Promise<string | null> {
  if (!runningInTauri) return null
  return invoke<string | null>('attachment_save', { attachmentId })
}

/* ---------------------------------------------------------------------- compose */

/**
 * Opens a compose window. docs/01 §6 — *a separate floating window, not a pane.*
 *
 * Returns the new window's label. Each call opens a distinct window, so several drafts can be
 * open at once and Windows treats them as separate taskbar entries — which is what a separate
 * window is for.
 */
export async function composeOpen(messageId?: number, kind?: string): Promise<string> {
  if (!runningInTauri) return ''
  return invoke<string>('compose_open', {
    messageId: messageId ?? null,
    kind: kind ?? null,
  })
}

/** Who a reply goes to, what it quotes, and how it threads. Computed by the core. */
export async function composeReply(messageId: number, kind: string): Promise<ReplyDraft> {
  if (!runningInTauri) throw new Error('Composing is only available in the app.')
  return invoke<ReplyDraft>('compose_reply', { messageId, kind })
}

/**
 * Queues a message and returns its outbox id, which is what Undo Send cancels.
 *
 * Resolves once the message is **durably on disk and in the outbox** — not once it has been
 * transmitted. The window can close immediately without risking the message, and for the length
 * of the undo hold nothing has been sent.
 */
export async function composeSend(
  message: OutgoingMessage,
  draftMessageId: string | null = null,
): Promise<number> {
  if (!runningInTauri) throw new Error('Sending is only available in the app.')
  // The draft it was written as, which the core lets go of once the message has actually gone.
  return invoke<number>('compose_send', { message, draftMessageId })
}

/**
 * Cancels a queued message. This is Undo Send.
 *
 * Resolves to false when it is too late — the message is already on its way and no local action
 * recalls it. Say so rather than reporting success; the user would otherwise find out from the
 * recipient.
 */
export async function composeUndo(id: number): Promise<boolean> {
  if (!runningInTauri) return false
  return invoke<boolean>('compose_undo', { id })
}

/** Everything waiting or failed in the outbox. */
export async function outboxList(): Promise<OutboxRow[]> {
  if (!runningInTauri) return []
  return invoke<OutboxRow[]>('outbox_list')
}

/** Closes the window this code is running in. Used by compose once a message is queued. */
export async function closeThisWindow(): Promise<void> {
  if (!runningInTauri) return
  await getCurrentWindow().close()
}

/** Fires as a queued message moves through the outbox. */
export async function onOutboxProgress(
  handler: (progress: OutboxProgress) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<OutboxProgress>('outbox:progress', (event) => {
    handler(event.payload)
  })
}

export interface OutboxProgress {
  id: number
  accountId: number
  state: string
  error: string | null
}

/** Puts a failed message back in the queue. The Try Again button on the failure banner. */
export async function outboxRetry(id: number): Promise<boolean> {
  if (!runningInTauri) return false
  return invoke<boolean>('outbox_retry', { id })
}

/**
 * Deletes a message that failed to send. The Delete button on the failure banner.
 *
 * False when the message is no longer failed — already retried, or deleted elsewhere.
 */
export async function outboxDiscard(id: number): Promise<boolean> {
  if (!runningInTauri) return false
  return invoke<boolean>('outbox_discard', { id })
}

/**
 * Holds a message until a chosen time. Send Later.
 *
 * `sendAt` is absolute epoch seconds and is computed here rather than in the core: "Tonight
 * 9 PM" means nine in the evening where the user is, and the window knows the timezone the
 * core would have to guess at.
 */
export async function outboxSchedule(id: number, sendAt: number): Promise<boolean> {
  if (!runningInTauri) return false
  return invoke<boolean>('outbox_schedule', { id, sendAt })
}

/**
 * Opens the system file picker for attachments.
 *
 * Returns paths rather than contents: the window needs a name and a size to draw a chip, and
 * moving a 20MB file across the IPC boundary to show "20 MB" would be absurd. The core opens
 * them again at send time.
 */
export async function composePickFiles(): Promise<PickedFile[]> {
  if (!runningInTauri) return []
  return invoke<PickedFile[]>('compose_pick_files')
}

/**
 * Names and sizes for files dropped on a compose window, plus what could not be attached.
 *
 * Same contract as the picker: paths go in, chips come out, and the core reads the bytes only
 * when the message is sent.
 */
export async function composeDescribeFiles(paths: string[]): Promise<DescribedFiles> {
  if (!runningInTauri) return { files: [], skipped: [] }
  return invoke<DescribedFiles>('compose_describe_files', { paths })
}

/** A file drag over this window, as the compose window needs to know it. */
export type FileDrop = { type: 'hover' } | { type: 'leave' } | { type: 'drop'; paths: string[] }

/**
 * Files dragged onto this window from outside the app — Explorer, the desktop.
 *
 * Through Tauri's native drag-and-drop handler rather than HTML5's `drop`, because only the
 * native handler says *which files*: a WebView2 `File` from an HTML5 drop carries no path, and
 * the attachment pipeline is built on paths. The handler has to be enabled on the window for
 * this to fire — it is for compose windows and deliberately is not for the main one; see
 * `compose_open` in `ipc/compose.rs`.
 *
 * `enter` and `over` are folded into one `hover`: the window only needs to know whether to show
 * the drop target, and `over` repeats at pointer rate.
 */
export async function onFileDrop(handler: (event: FileDrop) => void): Promise<UnlistenFn> {
  // No native handler in a browser, and an HTML5 drop there has no paths to offer.
  if (!runningInTauri) return () => undefined

  return getCurrentWebview().onDragDropEvent((event) => {
    switch (event.payload.type) {
      case 'enter':
      case 'over':
        handler({ type: 'hover' })
        break
      case 'leave':
        handler({ type: 'leave' })
        break
      case 'drop':
        handler({ type: 'drop', paths: event.payload.paths })
        break
    }
  })
}

/** The total attachment size at which to warn. Decided by the core. */
export async function composeSizeLimit(): Promise<number> {
  if (!runningInTauri) return 25 * 1024 * 1024
  return invoke<number>('compose_size_limit')
}

/** A new message, carrying only the account's signature. */
export async function composeBlank(accountId: number): Promise<ReplyDraft> {
  if (!runningInTauri) throw new Error('Composing is only available in the app.')
  return invoke<ReplyDraft>('compose_blank', { accountId })
}

/** An account's signature and where it should sit relative to a quoted reply. */
export async function signatureGet(accountId: number): Promise<Signature> {
  if (!runningInTauri) return { html: '', placement: 'above' }
  return invoke<Signature>('signature_get', { accountId })
}

export async function signatureSet(
  accountId: number,
  html: string,
  placement: string,
): Promise<void> {
  if (!runningInTauri) return
  await invoke('signature_set', { accountId, html, placement })
}

/**
 * Saves a draft. Resolves once it is stored **locally** — the server copy is queued.
 *
 * Autosave runs every thirty seconds while someone is typing. Waiting for a round trip would
 * make writing a message a stream of network stalls, and a draft written with no connection
 * would be no draft at all.
 */
export async function composeSaveDraft(
  message: OutgoingMessage,
  messageId: string | null,
): Promise<DraftState> {
  if (!runningInTauri) throw new Error('Drafts are only available in the app.')
  return invoke<DraftState>('compose_save_draft', { message, messageId })
}

/** Throws a draft away, here and on the server. Delete in the close sheet. */
export async function composeDiscardDraft(messageId: string): Promise<void> {
  if (!runningInTauri) return
  await invoke('compose_discard_draft', { messageId })
}

/** Opens a compose window on a draft from a Drafts mailbox. Edit Draft. */
export async function composeOpenDraft(messageId: number): Promise<string> {
  if (!runningInTauri) return ''
  return invoke<string>('compose_open_draft', { messageId })
}

/** What a compose window opened on a draft starts with. */
export async function composeLoadDraft(messageId: number): Promise<LoadedDraft> {
  if (!runningInTauri) throw new Error('Drafts are only available in the app.')
  return invoke<LoadedDraft>('compose_load_draft', { messageId })
}

/**
 * Suggests recipients from people already in the mailbox.
 *
 * There is no address book on Windows that every user has, so the mailbox is the address book.
 * Ranked by how often an address appears rather than how recently — recency puts whoever sent
 * the last newsletter at the top of every field.
 */
export async function contactsSuggest(prefix: string, limit?: number): Promise<Contact[]> {
  if (!runningInTauri) return []
  return invoke<Contact[]>('contacts_suggest', { prefix, limit: limit ?? null })
}

/**
 * Whether remote images load without being asked for.
 *
 * Defaults to **on**, at the owner's request. A remote image is the standard read receipt
 * nobody consented to — a unique URL per recipient tells the sender when a message was opened
 * and roughly from where — so this is the one default in the app chosen against the security
 * advice, and it is a setting rather than a decision baked in.
 */
export async function remoteImagesEnabled(): Promise<boolean> {
  if (!runningInTauri) return true
  return invoke<boolean>('remote_images_enabled')
}

export async function setRemoteImagesEnabled(enabled: boolean): Promise<void> {
  if (!runningInTauri) return
  await invoke('set_remote_images_enabled', { enabled })
}

/**
 * Passes a message on unaltered, still from its original sender. docs/01 §6.
 *
 * Separate from `sendMessage` because it is not a send: nothing is composed, and the bytes
 * that go out are the ones that arrived. The core refuses if the original is not cached.
 */
export async function redirectMessage(
  messageId: number,
  to: ComposeAddress[],
  cc: ComposeAddress[],
  bcc: ComposeAddress[],
): Promise<number> {
  return invoke<number>('compose_redirect', { messageId, to, cc, bcc })
}

/**
 * How long Undo Send holds a message, in seconds. `0` is off.
 *
 * Read from the core rather than kept in the UI, so the compose window and the settings sheet
 * — separate OS windows with separate React trees — cannot disagree about it.
 */
export async function getUndoSeconds(): Promise<number> {
  if (!runningInTauri) return 10
  return invoke<number>('compose_undo_seconds')
}

/** Returns the value actually stored, which is the clamped one. */
export async function setUndoSeconds(seconds: number): Promise<number> {
  if (!runningInTauri) return seconds
  return invoke<number>('compose_set_undo_seconds', { seconds })
}

/**
 * Runs a handler when the user tries to close this window, and lets it stop the close.
 *
 * Compose uses it to offer Save as Draft / Delete / Cancel, per docs/01 §6. Closing a window
 * with something typed in it is the one action in a mail client that destroys work with a
 * single click and no undo.
 */
export async function onCloseRequested(handler: () => boolean): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined

  return getCurrentWindow().onCloseRequested((event) => {
    // The handler returns true when the window may go. Anything else holds it open while a
    // question is put to the user.
    if (!handler()) event.preventDefault()
  })
}

/** A button pressed on a new-mail toast, or the toast body itself. See platform/toast.rs. */
export interface ToastAction {
  action: 'reply' | 'archive' | 'read' | 'open'
  messageId: number
}

export async function onNotificationAction(
  handler: (action: ToastAction) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<ToastAction>('notification:action', (event) => {
    handler(event.payload)
  })
}

/** The summary toast was clicked. There is no message to open — just come to the front. */
export async function onNotificationShow(handler: () => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen('notification:show', () => {
    handler()
  })
}

/** A `mailto:` link was opened, here or in another app. See platform/links.rs. */
export async function onMailto(handler: (request: MailtoRequest) => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<MailtoRequest>('mailto:open', (event) => {
    handler(event.payload)
  })
}

/** A taskbar Jump List task was picked. See platform/jumplist.rs. */
export async function onJumpListTask(handler: (task: string) => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<string>('jumplist:task', (event) => {
    handler(event.payload)
  })
}

/**
 * What Windows asked of this window before it was listening, for one event. Call it once the
 * listener for that event is subscribed: the core holds the event until then, and lets later
 * ones straight through afterwards.
 *
 * A Jump List task that started the app, or a toast pressed while the main window was being
 * made again, arrives before the page has loaded (H19, M30). See platform/handoff.rs.
 */
export async function handoffTake<T>(event: 'jumplist:task' | 'notification:action'): Promise<T[]> {
  if (!runningInTauri) return []
  return invoke<T[]>('handoff_take', { event })
}

/**
 * Plays the sent sound, if this account has sounds turned on.
 *
 * The preference is checked in Rust rather than here, so both sounds — this one and the toast's
 * — answer "should this make a noise" in the same place. docs/06 Phase 10.
 */
export async function soundSent(accountId: number): Promise<void> {
  if (!runningInTauri) return
  await invoke('sound_sent', { accountId })
}

/**
 * Reads and renders a `.eml` from disk for the viewer window.
 *
 * Goes through the same sanitiser a mailbox message does — see `ipc/eml.rs`. A file that
 * arrived as a download has had less scrutiny than a synced message, not more.
 */
export async function emlRead(path: string): Promise<EmlMessage> {
  return invoke<EmlMessage>('eml_read', { path })
}

/* -------------------------------------------------------------------- settings */

/** The Settings panes, as both windows name them. */
export type SettingsPane =
  | 'general'
  | 'accounts'
  | 'sync'
  | 'composing'
  | 'signatures'
  | 'rules'
  | 'autodelete'
  | 'privacy'
  | 'advanced'

/**
 * Opens Settings, or brings it forward and moves it to `pane` if it is already open.
 *
 * There is one Settings window, not one per caller — see `ipc/window.rs`. In the browser there
 * are no OS windows at all, so this opens a tab instead, which is what the Playwright run and
 * the component gallery need it to do.
 */
/**
 * Replaces a password account's password, after checking it with the account's server.
 *
 * Rejects with the server's verdict when it does not sign in, and stores nothing then.
 */
export async function accountSetPassword(id: number, password: string): Promise<void> {
  if (!runningInTauri) throw new Error('Accounts are only available in the app.')
  await invoke('account_set_password', { id, password })
}

export async function settingsOpen(
  pane: SettingsPane = 'general',
  accountId?: number,
): Promise<void> {
  if (!runningInTauri) {
    const account = accountId === undefined ? '' : `&account=${String(accountId)}`
    window.open(`${window.location.pathname}?settings=1&pane=${pane}${account}`, '_blank')
    return
  }
  await invoke('settings_open', { pane, account: accountId ?? null })
}

/** The already-open Settings window being told to show a different pane. */
export async function onSettingsPane(handler: (pane: SettingsPane) => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<SettingsPane>('settings:pane', (event) => {
    handler(event.payload)
  })
}

/** The already-open Settings window being asked to show one account. `Edit "Account"…`. */
export async function onSettingsAccount(handler: (accountId: number) => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<number>('settings:account', (event) => {
    handler(event.payload)
  })
}

/* --------------------------------------------------------- display preferences */

/**
 * Theme, density and transparency, told to every window.
 *
 * These three are the only settings the UI owns outright — everything else is read back from
 * the core, so a second window sees a change the moment it asks. These live in the WebView's
 * own storage, and `localStorage` does not notify another window in any way this project is
 * willing to depend on, so the change is announced explicitly.
 *
 * Without this the Settings window would be the one place in the app where changing the theme
 * appears to do nothing: it would repaint itself and leave the mailbox behind it in the old one.
 */
const DISPLAY_CHANNEL = 'halcyon.settings.display'

/**
 * Tells the core what colour to draw the taskbar badge.
 *
 * The badge is drawn into a bitmap the shell owns, so it cannot read a CSS custom property —
 * the colour has to be handed over deliberately. It comes from here rather than being read
 * from Windows in Rust because the app draws with the OS accent only until someone pins one in
 * Settings, and that preference lives in the WebView. Two resolutions would mean the taskbar
 * and the window disagreeing the first time anyone used the feature.
 *
 * Both values are `0x00RRGGBB`.
 */
export async function setBadgePaint(fill: number, ink: number): Promise<void> {
  if (!runningInTauri) return
  await invoke('badge_paint', { fill, ink })
}

/**
 * Dresses the caption and the window material in the pinned theme, or in Windows' for `system`.
 *
 * They are drawn by Windows, so no token reaches them. Applies to every window of the app.
 */
export async function setFrameTheme(theme: ThemePreference): Promise<void> {
  if (!runningInTauri) return
  await invoke('frame_theme', { dark: theme === 'system' ? null : theme === 'dark' })
}

/**
 * The display preferences as the database holds them, or null if none were ever stored.
 *
 * The database, not `localStorage`, is the source of truth for these. On this machine the
 * WebView's own storage turned out to be unreliable — LevelDB reported `dropping 3706 bytes;
 * Corruption: checksum mismatch` on every launch and discarded every preference ever written —
 * so what the window remembers between runs cannot rest on it. See `ipc/window.rs`.
 */
export async function displayPreferencesGet(): Promise<DisplayPreferences | null> {
  if (!runningInTauri) return null

  const stored = await invoke<string | null>('display_preferences_get')
  if (stored === null) return null

  try {
    return JSON.parse(stored) as DisplayPreferences
  } catch {
    // A value that will not parse is a value that cannot be honoured. Falling back to whatever
    // the window already has beats refusing to start.
    return null
  }
}

export async function displayPreferencesSet(preferences: DisplayPreferences): Promise<void> {
  if (!runningInTauri) return
  await invoke('display_preferences_set', { value: JSON.stringify(preferences) })
}

export async function broadcastDisplayPreferences(preferences: DisplayPreferences): Promise<void> {
  if (!runningInTauri) {
    // Same-origin tabs, which is what the browser path's second window is.
    new BroadcastChannel(DISPLAY_CHANNEL).postMessage(preferences)
    return
  }
  await emit('settings:display', preferences)
}

export async function onDisplayPreferencesChanged(
  handler: (preferences: DisplayPreferences) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) {
    const channel = new BroadcastChannel(DISPLAY_CHANNEL)
    channel.onmessage = (event: MessageEvent<DisplayPreferences>) => {
      handler(event.data)
    }
    return () => {
      channel.close()
    }
  }

  return listen<DisplayPreferences>('settings:display', (event) => {
    handler(event.payload)
  })
}

/* ----------------------------------------------------------------- diagnostics */

/**
 * Crash reports written by the panic hook. See `diagnostics.rs`.
 *
 * Nothing here uploads. The Advanced pane shows the report and opens the folder; who sees it
 * after that is the user's decision, which is what standing rule 16 requires.
 */
export async function crashReports(): Promise<CrashReport[]> {
  if (!runningInTauri) return []
  return invoke<CrashReport[]>('crash_reports')
}

export async function crashReportRead(name: string): Promise<string> {
  return invoke<string>('crash_report_read', { name })
}

export async function crashReportsClear(): Promise<number> {
  if (!runningInTauri) return 0
  return invoke<number>('crash_reports_clear')
}

/** Opens the folder holding the logs and reports in Explorer. */
export async function diagnosticsReveal(): Promise<void> {
  if (!runningInTauri) return
  await invoke('diagnostics_reveal')
}

/**
 * Renames this OS window.
 *
 * Separate from `document.title`, which only names the WebView. Tauri gives a window its title
 * at build time and does not track the document's, so a window that wants its title to follow
 * what is on screen has to say so. `core:window:allow-set-title` is already granted.
 */
export async function setWindowTitle(title: string): Promise<void> {
  if (!runningInTauri) return
  await getCurrentWindow().setTitle(title)
}

/* ----------------------------------------------------------- import and export */

/**
 * Thunderbird profiles found on this machine, with the folders in each.
 *
 * An empty list means Thunderbird is not installed, or has no mail. That is not an error and
 * is not reported as one — a red banner in front of somebody whose only mistake was using a
 * different mail client would be absurd.
 */
export async function importSources(): Promise<ImportSource[]> {
  if (!runningInTauri) return []
  return invoke<ImportSource[]>('import_sources')
}

/** The system file picker, for loose mbox files. Empty when cancelled. */
export async function importPickFiles(): Promise<string[]> {
  if (!runningInTauri) return []
  return invoke<string[]>('import_pick_files')
}

/** The system folder picker, for where an export goes. `null` when cancelled. */
export async function exportPickFolder(): Promise<string | null> {
  if (!runningInTauri) return null
  return invoke<string | null>('export_pick_folder')
}

/**
 * Starts an import. Returns as soon as the work is scheduled.
 *
 * Everything after that arrives on `transfer:progress` — a Thunderbird profile of fifteen
 * years is tens of thousands of messages, and a call that returned nothing until it finished
 * would be indistinguishable from one that had hung.
 */
export async function importRun(requests: ImportRequest[]): Promise<void> {
  if (!runningInTauri) return
  await invoke('import_run', { requests })
}

/** Starts an export. `format` is `mbox` or `eml`. */
export async function exportRun(
  mailboxIds: number[],
  format: 'mbox' | 'eml',
  directory: string,
): Promise<void> {
  if (!runningInTauri) return
  await invoke('export_run', { mailboxIds, format, directory })
}

export async function onTransferProgress(
  handler: (progress: TransferProgress) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<TransferProgress>('transfer:progress', (event) => {
    handler(event.payload)
  })
}

/* --------------------------------------------------------------------- updates */

/**
 * Whether a newer version exists. Never installs anything.
 *
 * The one outbound request this app makes that is not mail: a GET for a static JSON file. The
 * only thing the server learns is that some address asked — no account, no counts, no
 * identifier. It is still a request, so it happens when the user asks rather than on a timer.
 */
export async function updateCheck(): Promise<UpdateStatus> {
  if (!runningInTauri) {
    return {
      supported: false,
      available: false,
      version: null,
      notes: null,
      error: null,
      problem: null,
    }
  }
  return invoke<UpdateStatus>('update_check')
}

/** Downloads, verifies the signature, installs and relaunches. */
export async function updateInstall(): Promise<void> {
  await invoke('update_install')
}

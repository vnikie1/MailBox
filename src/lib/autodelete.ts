import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

import type { AutoDeleteAdded } from '@/lib/generated/AutoDeleteAdded'
import type { AutoDeleteEntry } from '@/lib/generated/AutoDeleteEntry'
import type { AutoDeleteListAdded } from '@/lib/generated/AutoDeleteListAdded'
import type { AutoDeleteOffer } from '@/lib/generated/AutoDeleteOffer'
import type { AutoDeletePreview } from '@/lib/generated/AutoDeletePreview'
import type { AutoDeleteStatus } from '@/lib/generated/AutoDeleteStatus'
import type { AutoDeleteTimes } from '@/lib/generated/AutoDeleteTimes'

import { runningInTauri } from './ipc'

/**
 * Auto-Delete: mail from chosen senders goes to the Bin by itself.
 *
 * The core's half is `src-tauri/src/ipc/autodelete.rs`, and what both apps have to do alike is in
 * docs/settings-format.md. In a browser there is no core and no mail to clear, so it is off and
 * empty there.
 */

/** `null` for an account that is on no server. */
export async function autoDeleteStatus(accountId: number): Promise<AutoDeleteStatus | null> {
  if (runningInTauri) return invoke<AutoDeleteStatus | null>('autodelete_status', { accountId })
  return {
    accountId,
    enabled: false,
    hours: 24,
    times: [420, 1260],
    every: null,
    senders: [],
    keep: [],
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
}

export async function autoDeleteSetEnabled(accountId: number, enabled: boolean): Promise<void> {
  await invoke('autodelete_set_enabled', { accountId, enabled })
}

export async function autoDeleteSetTimes(accountId: number, times: AutoDeleteTimes): Promise<void> {
  await invoke('autodelete_set_times', { accountId, times })
}

/** Resolves to `shared`, and adds nothing, where anybody can have an address, until `sure`. */
export async function autoDeleteAdd(
  accountId: number,
  text: string,
  sure: boolean,
): Promise<AutoDeleteAdded> {
  return invoke<AutoDeleteAdded>('autodelete_add', { accountId, text, sure })
}

export async function autoDeleteAddList(
  accountId: number,
  text: string,
): Promise<AutoDeleteListAdded> {
  return invoke<AutoDeleteListAdded>('autodelete_add_list', { accountId, text })
}

export async function autoDeleteList(accountId: number): Promise<string> {
  return invoke<string>('autodelete_list', { accountId })
}

export async function autoDeleteIgnoreKept(
  accountId: number,
  pattern: string,
  ignoresKept: boolean,
): Promise<void> {
  await invoke('autodelete_ignore_kept', { accountId, pattern, ignoresKept })
}

export async function autoDeleteRemove(accountId: number, pattern: string): Promise<void> {
  await invoke('autodelete_remove', { accountId, pattern })
}

export async function autoDeleteKeepAdd(accountId: number, word: string): Promise<void> {
  await invoke('autodelete_keep_add', { accountId, word })
}

export async function autoDeleteKeepRemove(accountId: number, word: string): Promise<void> {
  await invoke('autodelete_keep_remove', { accountId, word })
}

/** What would go now, and what would stay. Moves nothing. */
export async function autoDeletePreview(accountId: number): Promise<AutoDeletePreview[]> {
  return invoke<AutoDeletePreview[]>('autodelete_preview', { accountId })
}

/** Resolves to how many messages went to the Bin. */
export async function autoDeleteRun(accountId: number): Promise<number> {
  return invoke<number>('autodelete_run', { accountId })
}

export async function autoDeleteActivity(accountId: number): Promise<AutoDeleteEntry[]> {
  if (!runningInTauri) return []
  return invoke<AutoDeleteEntry[]>('autodelete_activity', { accountId })
}

/** The senders of these messages, each once, for the message menu. */
export async function autoDeleteOffer(messageIds: number[]): Promise<AutoDeleteOffer[]> {
  if (!runningInTauri) return []
  return invoke<AutoDeleteOffer[]>('autodelete_offer', { messageIds })
}

/** Lists these and switches it on. */
export async function autoDeleteFromSenders(accountId: number, patterns: string[]): Promise<void> {
  await invoke('autodelete_from_senders', { accountId, patterns })
}

/** A run has begun or ended. Passes the account it was for. */
export async function onAutoDeleteChanged(
  handler: (accountId: number) => void,
): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen<number>('autodelete:changed', (event) => {
    handler(event.payload)
  })
}

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

import type { SyncDifference } from '@/lib/generated/SyncDifference'
import type { SyncSide } from '@/lib/generated/SyncSide'
import type { SyncStatus } from '@/lib/generated/SyncStatus'

import { runningInTauri } from './ipc'

/**
 * Sync, the backup file, and the layout settings that are handed to the core for both.
 *
 * In a file of its own rather than in `ipc.ts`, which is long enough. The core's half is
 * `src-tauri/src/ipc/carry.rs`, and what is shared is described in docs/settings-format.md.
 */

const OFF: SyncStatus = {
  accountId: null,
  lastSynced: null,
  trouble: null,
  computers: [],
  accountsElsewhere: [],
  foundIn: [],
}

export async function carryStatus(): Promise<SyncStatus> {
  if (!runningInTauri) return OFF
  return invoke<SyncStatus>('carry_status')
}

export async function carryNow(): Promise<void> {
  if (!runningInTauri) return
  await invoke('carry_now')
}

/** Turns Sync on and resolves to the recovery code. Rejects with `alreadyThere` where another
 *  computer keeps its settings; `replace` is for somebody who no longer has the code of those. */
export async function carryTurnOn(accountId: number, replace: boolean): Promise<string> {
  return invoke<string>('carry_turn_on', { accountId, replace })
}

/** What has to be asked before `carryEnter`. Changes nothing. */
export async function carryPeek(accountId: number, code: string): Promise<SyncDifference[]> {
  return invoke<SyncDifference[]>('carry_peek', { accountId, code })
}

export async function carryEnter(accountId: number, code: string, side: SyncSide): Promise<void> {
  await invoke('carry_enter', { accountId, code, side })
}

export async function carryTurnOff(remove: boolean): Promise<void> {
  await invoke('carry_turn_off', { remove })
}

/** `null` when Windows has lost it. */
export async function carryCode(): Promise<string | null> {
  return invoke<string | null>('carry_code')
}

export async function carryNewCode(): Promise<string> {
  return invoke<string>('carry_new_code')
}

export async function carryForgetComputer(id: string): Promise<void> {
  await invoke('carry_forget_computer', { id })
}

export async function carryNotHere(address: string): Promise<void> {
  await invoke('carry_not_here', { address })
}

/** Resolves to whether it was saved: false when the dialog was cancelled. */
export async function carryBackupSave(password: string): Promise<boolean> {
  return invoke<boolean>('carry_backup_save', { password })
}

export async function carryBackupPick(): Promise<string | null> {
  return invoke<string | null>('carry_backup_pick')
}

export async function carryBackupRestore(path: string, password: string): Promise<void> {
  await invoke('carry_backup_restore', { path, password })
}

/** Something on the Sync page has changed. */
export async function onSyncStatus(handler: () => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen('settings:sync', () => {
    handler()
  })
}

/** Settings of another computer were put in place, and may be on screen. */
export async function onSettingsCarried(handler: () => void): Promise<UnlistenFn> {
  if (!runningInTauri) return () => undefined
  return listen('settings:carried', () => {
    handler()
  })
}

/* ------------------------------------------------------------------ the layout */

export async function layoutPreferencesGet(): Promise<unknown> {
  if (!runningInTauri) return null

  const stored = await invoke<string | null>('layout_preferences_get')
  if (stored === null) return null
  try {
    return JSON.parse(stored) as unknown
  } catch {
    return null
  }
}

export async function layoutPreferencesSet(preferences: object): Promise<void> {
  if (!runningInTauri) return
  await invoke('layout_preferences_set', { value: JSON.stringify(preferences) })
}

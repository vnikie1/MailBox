import { differenceInCalendarDays, format } from 'date-fns'

import type { AutoDeleteStatus } from '@/lib/generated/AutoDeleteStatus'
import type { SenderReach } from '@/lib/generated/SenderReach'
import type { Stays } from '@/lib/generated/Stays'

/** What the Auto-Delete page says, apart from the page, so that every case can be read in a test. */

/** A time as the message list writes it. */
const TIME = 'h:mm a'

/** `today at 9:00 PM`, `yesterday at 9:00 PM`, `on 24 Dec at 9:00 PM`. */
export function when(at: number, now: Date): string {
  const date = new Date(at)
  const days = differenceInCalendarDays(date, now)
  const word =
    days === 0
      ? 'today'
      : days === 1
        ? 'tomorrow'
        : days === -1
          ? 'yesterday'
          : `on ${format(date, 'd MMM')}`
  return `${word} at ${format(date, TIME)}`
}

/** Minutes after midnight, as a time of day. */
export function timeOfDay(minutes: number): string {
  return format(new Date(2026, 0, 1, 0, minutes), TIME)
}

/** What happens next. */
export function nextInWords(status: AutoDeleteStatus, now: Date): string {
  if (status.isRunning) return 'Looking for mail to delete…'
  if (status.senders.length === 0) return 'Add a sender below to begin.'
  if (!status.enabled) return 'Off. Nothing is deleted by itself.'
  if (status.times.length === 0 && status.every === null) {
    return 'Choose at least one time, or an interval.'
  }
  if (status.waitsForSync) {
    return 'Waiting for Sync, because another computer may be doing this. Run Now works meanwhile.'
  }

  const holder = status.helpers.find((helper) => helper.hasTheJob)
  if (holder !== undefined) {
    return `“${holder.name}” is doing this now. This PC takes over when it stops.`
  }
  if (status.nextRun === null || status.nextRun <= now.getTime()) {
    return 'The next run is about to start.'
  }
  const at = when(status.nextRun, now)
  return status.isRetrying ? `Trying again ${at}.` : `Next run ${at}.`
}

export function lastInWords(status: AutoDeleteStatus, now: Date): string | null {
  if (status.lastRun === null) return null

  const at = `Last run ${when(status.lastRun, now)}`
  if (status.lastRunBy !== null) return `${at}, on “${status.lastRunBy}”.`
  return `${at}: ${moved(status.lastMoved)}`
}

export function moved(count: number): string {
  if (count === 0) return 'nothing to move.'
  return count === 1
    ? 'one message moved to the Bin.'
    : `${String(count)} messages moved to the Bin.`
}

/** Where both do it: who comes after whom. */
export function helpersInWords(status: AutoDeleteStatus): string | null {
  if (!status.enabled || status.helpers.length === 0) return null
  if (status.helpers.some((helper) => helper.hasTheJob)) return null

  const names = status.helpers.map((helper) => `“${helper.name}”`).join(' and ')
  const verb = status.helpers.length === 1 ? 'takes' : 'take'
  return `Only one computer does this at a time. ${names} ${verb} over when Halcyon is closed here.`
}

export function reachInWords(reach: SenderReach, pattern: string): string {
  switch (reach) {
    case 'address':
      return 'This address only'
    case 'domain':
      return `Everybody at ${pattern}`
    case 'addresses':
      return 'Every address like this'
    case 'domains':
      return 'Every domain like this'
  }
}

export function staysInWords(stays: Stays | null): string {
  switch (stays) {
    case null:
      return 'Goes'
    case 'flagged':
      return 'Stays: flagged'
    case 'keepWord':
      return 'Stays: a word in the subject'
    case 'takenBack':
      return 'Stays: you kept it'
    case 'reminder':
      return 'Stays: you have a reminder'
  }
}

/** A time field's value, as minutes after midnight. `null` while the field is not filled in. */
export function fromField(text: string): number | null {
  const match = /^(\d{2}):(\d{2})/.exec(text)
  if (match === null) return null
  return Number(match[1]) * 60 + Number(match[2])
}

const ANY_AGE = 'any'
const NEVER = 'never'

export const AGES: { value: string; label: string }[] = [
  { value: '24', label: 'In the last day' },
  { value: '72', label: 'In the last 3 days' },
  { value: '168', label: 'In the last week' },
  { value: '720', label: 'In the last 30 days' },
  { value: ANY_AGE, label: 'At any time' },
]

export const INTERVALS: { value: string; label: string }[] = [
  { value: NEVER, label: 'No interval' },
  { value: '5', label: '5 minutes' },
  { value: '15', label: '15 minutes' },
  { value: '30', label: '30 minutes' },
  { value: '60', label: 'Hour' },
  { value: '120', label: '2 hours' },
  { value: '180', label: '3 hours' },
  { value: '240', label: '4 hours' },
  { value: '360', label: '6 hours' },
  { value: '720', label: '12 hours' },
]

export const ageValue = (hours: number | null) => (hours === null ? ANY_AGE : String(hours))
export const ageFrom = (value: string) => (value === ANY_AGE ? null : Number(value))
export const intervalValue = (every: number | null) => (every === null ? NEVER : String(every))
export const intervalFrom = (value: string) => (value === NEVER ? null : Number(value))

/** With the one that is set, should another computer have set one that is not in the list. */
export function withCurrent(
  options: { value: string; label: string }[],
  value: string,
  label: string,
): { value: string; label: string }[] {
  return options.some((option) => option.value === value) ? options : [{ value, label }, ...options]
}

/** What switching it on from the message menu does besides. */
export function othersInWords(count: number, account: string): string {
  const others = count === 1 ? 'the other sender' : `the ${String(count)} other senders`
  return `Auto-Delete is off for ${account}. This switches it on, also for ${others} already in its list.`
}

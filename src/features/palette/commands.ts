import type { LucideIcon } from 'lucide-react'

import { rankName } from '@/lib/rank'

/** One thing the palette can do. */
export interface PaletteCommand {
  id: string
  label: string
  /** The heading it is listed under. */
  group: 'Actions' | 'Mailboxes'
  icon: LucideIcon
  /** The keyboard shortcut, or the account a mailbox belongs to. */
  detail?: string | undefined
  run: () => void
}

/** Few enough to read. The answer to a longer list is another letter, not a scroll. */
const LIMIT = 40

/**
 * The commands that match, best first within each group, and the groups in the order given.
 *
 * Groups stay together rather than the two being mixed by rank: "arch" is both the Archive
 * action and three Archive mailboxes, and one files the open message while the others only go
 * somewhere. Actions come first because the palette was opened to do something; a mailbox whose
 * name matches better than any action still comes first, by its whole group moving up.
 */
export function matchCommands(commands: PaletteCommand[], query: string): PaletteCommand[] {
  const typed = query.trim()

  const ranked = commands
    .map((command, order) => ({ command, order, rank: rankName(command.label, typed) }))
    .filter((entry): entry is typeof entry & { rank: number } => entry.rank !== null)

  const best = new Map<PaletteCommand['group'], number>()
  for (const { command, rank } of ranked) {
    best.set(command.group, Math.max(best.get(command.group) ?? 0, rank))
  }

  const first = (group: PaletteCommand['group']) => (group === 'Actions' ? 0 : 1)

  return ranked
    .sort(
      (a, b) =>
        (best.get(b.command.group) ?? 0) - (best.get(a.command.group) ?? 0) ||
        first(a.command.group) - first(b.command.group) ||
        b.rank - a.rank ||
        a.order - b.order,
    )
    .slice(0, LIMIT)
    .map(({ command }) => command)
}

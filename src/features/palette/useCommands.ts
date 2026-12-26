import { useMemo } from 'react'
import {
  Archive,
  ArrowDown,
  ArrowUp,
  CornerUpRight,
  Flag,
  FolderInput,
  Forward,
  Keyboard,
  ListChecks,
  MailOpen,
  PanelLeft,
  PenSquare,
  Redo2,
  RefreshCw,
  Reply,
  ReplyAll,
  Search,
  Settings,
  ShieldAlert,
  Trash2,
  Undo2,
  type LucideIcon,
} from 'lucide-react'

import { SHORTCUTS, type ShortcutId } from '@/app/shortcuts'
import type { Handlers } from '@/app/useShortcuts'
import { selectionForNode, type SidebarNode } from '@/features/sidebar/model'
import { useMailStore } from '@/store/mail'

import type { PaletteCommand } from './commands'

/**
 * The actions the palette offers, and the icon each is drawn with.
 *
 * Only the icon is said here. The name and the keys come from the shortcut table, so the palette,
 * the Help sheet and the keyboard cannot disagree about what a thing is called.
 *
 * `deletePermanently` is left out on purpose: it cannot be undone, and one mistyped letter and
 * Enter is too short a way to it.
 */
const ICONS: Partial<Record<ShortcutId, LucideIcon>> = {
  newMessage: PenSquare,
  reply: Reply,
  replyAll: ReplyAll,
  forward: Forward,
  redirect: CornerUpRight,
  archive: Archive,
  delete: Trash2,
  toggleRead: MailOpen,
  flag: Flag,
  markJunk: ShieldAlert,
  moveTo: FolderInput,
  runRules: ListChecks,
  undo: Undo2,
  redo: Redo2,
  search: Search,
  getMail: RefreshCw,
  nextInThread: ArrowDown,
  previousInThread: ArrowUp,
  toggleSidebar: PanelLeft,
  showShortcuts: Keyboard,
  settings: Settings,
}

/** Everything the palette can do right now: the actions that apply, then every mailbox. */
export function useCommands(
  actions: Handlers,
  hasSelection: boolean,
  nodes: SidebarNode[],
  accountNames: Map<number, string>,
): PaletteCommand[] {
  const selectMailbox = useMailStore((state) => state.selectMailbox)

  const mailboxes = useMemo(() => {
    const seen = new Set<string>()
    const found: PaletteCommand[] = []

    for (const node of nodes) {
      const selection = selectionForNode(node)
      if (selection === null) continue

      const account = node.accountId === undefined ? undefined : accountNames.get(node.accountId)

      // The sidebar lists an inbox twice, under All Inboxes and under its account. One is enough.
      const place = JSON.stringify([selection.mailboxIds, selection.predicate])
      if (seen.has(place)) continue
      seen.add(place)

      found.push({
        id: `mailbox:${node.id}`,
        label: node.label,
        group: 'Mailboxes',
        icon: node.icon,
        detail: account === node.label ? undefined : account,
        run: () => {
          selectMailbox(selection)
        },
      })
    }

    return found
  }, [nodes, accountNames, selectMailbox])

  const verbs: PaletteCommand[] = []
  for (const shortcut of SHORTCUTS) {
    const icon = ICONS[shortcut.id]
    if (icon === undefined || shortcut.id === 'jumpToMailbox') continue

    const run = actions[shortcut.id]
    if (run === undefined) continue

    // Left out rather than greyed: with nothing selected there is nothing to reply to, and a row
    // that cannot be chosen is one more to read past.
    if (shortcut.requires?.selection === true && !hasSelection) continue

    verbs.push({
      id: `action:${shortcut.id}`,
      label: shortcut.label,
      group: 'Actions',
      icon,
      detail: shortcut.keys,
      run,
    })
  }

  return [...verbs, ...mailboxes]
}

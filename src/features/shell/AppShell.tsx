import { useMemo, useCallback, useEffect, useRef, useState } from 'react'
import { AlertTriangle, ChevronLeft } from 'lucide-react'

import { cx } from '@/lib/cx'
import { LIST_MAX, LIST_MIN, SIDEBAR_MAX, SIDEBAR_MIN, useLayoutStore } from '@/store/layout'
import {
  useAccounts,
  useArchiveMessages,
  useBlockedSenders,
  useDeleteMessages,
  useFavourites,
  useFlagNames,
  useMailboxes,
  useMoveMessages,
  useSmartMailboxes,
  useThread,
  useToggleFlag,
  useToggleRead,
  useVips,
} from '@/app/queries'
import { MessageContextMenu } from '@/features/messageList/MessageContextMenu'
import { useMailboxMenu } from '@/features/sidebar/useMailboxMenu'
import { blockSender, flagSet, muteThread, unblockSender } from '@/lib/organise'
import { useMailStore } from '@/store/mail'
import { Button, EmptyState, ErrorBoundary, useToast } from '@/ui'
import { MessageList } from '@/features/messageList/MessageList'
import { Reader } from '@/features/reader/Reader'
import { RedirectSheet } from '@/features/reader/RedirectSheet'
import { Sidebar } from '@/features/sidebar/Sidebar'
import { allNodes, buildSidebar, selectionForNode } from '@/features/sidebar/model'
import { AutoDeleteSheet, MailboxPicker, useUndo } from '@/features/organise'
import { useShortcuts } from '@/app/useShortcuts'
import { ShortcutSheet } from '@/features/help/ShortcutSheet'
import { CommandPalette } from '@/features/palette'
import { useCommands } from '@/features/palette/useCommands'
import { ScopeBar, useSearch } from '@/features/search'
import { SaveSearchSheet } from '@/features/search/SaveSearchSheet'
import { junkMark, rulesRun } from '@/lib/organise'
import {
  composeOpen,
  handoffTake,
  onJumpListTask,
  reasonFor,
  settingsOpen,
  syncAll,
} from '@/lib/ipc'
import type { FavouriteRow } from '@/lib/generated/FavouriteRow'

import { PaneDivider } from './PaneDivider'
import { useBreakpoint } from './useBreakpoint'

import styles from './AppShell.module.css'

/** Which pane is on screen in the one-pane layout. docs/01 §1 — push navigation. */
type Level = 'mailboxes' | 'list' | 'reader'

/** Favourites before the store has answered, as one array rather than a new one per render. */
const NO_FAVOURITES: FavouriteRow[] = []

/**
 * The window. docs/01 §1.
 *
 * Three resizable columns above 1000px, two between 1000 and 700, and one with push
 * navigation below that. docs/01 §1 singles the breakpoints out as "where every Windows
 * client falls apart", so they are treated as a feature rather than as a media query
 * bolted on at the end.
 *
 * There is no separate toolbar band. docs/02 §6.1 describes one unified 52pt bar across
 * the window, but the macOS 26 captures in assets/reference/ show three pane headers at a
 * shared height instead — sidebar toggle over the sidebar, mailbox title over the list,
 * actions and search over the reader. Stacking a window-wide toolbar on top of those, as
 * the first version of this did, cost 104pt of chrome against Mail's 52.
 */
export function AppShell() {
  const breakpoint = useBreakpoint()

  // Which pane the one-pane layout shows. Up here because the message actions need it: see
  // `leaveReaderIfRemoving`.
  const [level, setLevel] = useState<Level>('list')

  /**
   * One pane, on the reader, and the message is going: back to the list.
   *
   * The list follows a message that leaves it by selecting the next row, but in one pane the list
   * is not mounted while the reader is up, so nothing moved on: the reader went on showing the
   * deleted message from the Trash (M38, 2026-11-14 audit). Back on the list, it moves on as it
   * does in every other layout, and because that selection is the app's, it does not open.
   */
  const leaveReaderIfRemoving = useCallback(() => {
    if (breakpoint === 'one' && level === 'reader') setLevel('list')
  }, [breakpoint, level])

  /**
   * Settings is a window of its own since Phase 11, so opening it is an IPC call rather than
   * a piece of state the root has to hold. It used to be a sheet mounted by the accounts
   * gate, which meant the root threaded an open flag and two callbacks through three
   * components to reach the one button that set it.
   */
  const openSettings = useCallback(() => {
    void settingsOpen()
  }, [])

  const sidebarWidth = useLayoutStore((state) => state.sidebarWidth)
  const listWidth = useLayoutStore((state) => state.listWidth)
  const sidebarCollapsed = useLayoutStore((state) => state.sidebarCollapsed)
  const classicLayout = useLayoutStore((state) => state.classicLayout)
  const setSidebarWidth = useLayoutStore((state) => state.setSidebarWidth)
  const setListWidth = useLayoutStore((state) => state.setListWidth)
  const toggleSidebar = useLayoutStore((state) => state.toggleSidebar)

  const selectedMessageIds = useMailStore((state) => state.selectedMessageIds)
  const selectedNodeId = useMailStore((state) => state.selection.nodeId)
  const selectionMailboxIds = useMailStore((state) => state.selection.mailboxIds)
  const selectionLabel = useMailStore((state) => state.selection.label)
  const selectMailbox = useMailStore((state) => state.selectMailbox)
  const moveInThread = useMailStore((state) => state.moveInThread)

  const mailboxesQuery = useMailboxes()
  const mailboxes = useMemo(() => mailboxesQuery.data ?? [], [mailboxesQuery.data])
  const { data: accounts = [] } = useAccounts()

  // For Ctrl+1-9 only. The sidebar mounts these same queries, so this shares its cache
  // entries rather than issuing a second set of reads.
  const { data: smart = [] } = useSmartMailboxes()
  const { data: flagNames = [] } = useFlagNames()
  const { data: blockedSenders = new Set<string>() } = useBlockedSenders()
  const { data: vips = [] } = useVips()
  const { data: favourites = NO_FAVOURITES } = useFavourites()
  const move = useMoveMessages()
  const remove = useDeleteMessages()
  const archive = useArchiveMessages()
  const toggleRead = useToggleRead()
  const toggleFlag = useToggleFlag()
  const toast = useToast()

  const [movingTo, setMovingTo] = useState(false)
  const [redirecting, setRedirecting] = useState(false)
  const [autoDeleting, setAutoDeleting] = useState<number[]>([])
  const [savingSearch, setSavingSearch] = useState(false)
  const [showingShortcuts, setShowingShortcuts] = useState(false)
  const [showingPalette, setShowingPalette] = useState(false)

  // The one selected message, when there is exactly one. Reply and forward act on a single
  // message; with several selected there is no message to reply to.
  const only = selectedMessageIds.length === 1 ? selectedMessageIds[0] : undefined

  const search = useSearch(selectionMailboxIds)
  const searching = search.text.trim() !== ''

  // Ctrl+Z and Ctrl+Shift+Z. Owned by the hook because undo has to reverse a *database*
  // change, and the stack lives in the core rather than in React.
  const { undo, redo } = useUndo()

  const failed = useCallback(
    (title: string) => (error: unknown) => {
      toast.show({
        title,
        description: reasonFor(error),
      })
    },
    [toast],
  )

  // Shared by Ctrl+F and the taskbar's Search task, which have to do the same thing — two
  // implementations would be two answers to "what does Search mean".
  const focusSearch = useCallback(() => {
    // Focus rather than a mode: the field is always there, and Ctrl+F should put the caret
    // in it exactly as it would in any other application.
    //
    // Selected by a data attribute the field sets for this purpose. The previous selector was
    // `input[type="text"][placeholder="Search"]`, which matched nothing: TextField renders a
    // bare <input> and nothing passes `type`, so the attribute is absent and an attribute
    // selector does not see the reflected default. Ctrl+F had therefore never worked — the
    // shortcut was registered, the handler ran, and it focused nothing. Found by pressing it.
    document.querySelector<HTMLInputElement>('input[data-shortcut="search"]')?.focus()
  }, [])

  // The taskbar Jump List. New Message is handled in Rust — it opens a real window — so only
  // the two that are places in this UI arrive here.
  //
  // Not until the mailboxes have loaded. A task that started the app is held by the core until
  // this asks for it (H19), and taken before the list arrived, Inbox would select All Inboxes
  // with no inboxes in it.
  const mailboxesLoaded = mailboxesQuery.isSuccess
  useEffect(() => {
    if (!mailboxesLoaded) return

    let cancelled = false
    let off: (() => void) | undefined

    const onTask = (task: string) => {
      if (task === '--inbox') {
        // The unified row, matching what the sidebar builds. Selecting one account's inbox
        // would be a guess about which account the user meant.
        selectMailbox({
          nodeId: 'all-inboxes',
          label: 'All Inboxes',
          mailboxIds: mailboxes
            .filter((mailbox) => mailbox.role === 'inbox')
            .map((mailbox) => mailbox.id),
        })
      } else if (task === '--search') focusSearch()
    }

    void onJumpListTask(onTask).then((unlisten) => {
      if (cancelled) {
        unlisten()
        return
      }
      off = unlisten

      // Then whatever was picked before this could hear it. Asked for only once the listener
      // is in place, so nothing falls between the two.
      void handoffTake<string>('jumplist:task').then((held) => {
        held.forEach(onTask)
      })
    })

    return () => {
      cancelled = true
      off?.()
    }
  }, [focusSearch, selectMailbox, mailboxes, mailboxesLoaded])

  // One dispatcher for the whole application. See `app/shortcuts.ts` for why they are not
  // registered where they are used.
  // One set of callbacks, driving both the keyboard shortcuts and the toolbar buttons.
  //
  // They drove only the shortcuts until now. Every button in the toolbar -- New Message, Reply,
  // Reply All, Forward, Archive, Delete, Junk, Move to, Flag -- rendered, showed the right
  // enabled state, showed a tooltip, and did nothing at all, because `ToolbarProps` carried no
  // action callbacks for them to call. See the note in Toolbar.tsx.
  // Shares the reader's cache entry rather than issuing a second read: the reader mounts
  // `useThread` with the same key, so this is the same query.
  const { data: openThread = [] } = useThread(only ?? null)
  const selectedMessage = openThread.find((message) => message.id === only)

  /**
   * Where the selection could actually go.
   *
   * The picker used to list every folder of every account, and the core would refuse the
   * cross-account ones after the fact with `crossAccount` — the same fault the sidebar's drop
   * targets had, arriving as an error toast instead of a cursor. Mail cannot move between
   * accounts, so a selection spanning two has no destination at all and is offered none.
   */
  const selectedAccountIds = useMailStore((state) => state.selectedAccountIds)
  const destinations = useMemo(() => {
    if (selectedAccountIds.length !== 1) return []
    const [account] = selectedAccountIds
    return mailboxes.filter((mailbox) => mailbox.accountId === account)
  }, [mailboxes, selectedAccountIds])

  /**
   * The mailbox right-click menu: what its rows do and the sheets they open. Its own hook,
   * because none of it is on the toolbar or a shortcut and all of it is state this layout has
   * no other use for.
   */
  const mailboxMenu = useMailboxMenu()

  const actions = {
    newMessage: useCallback(() => {
      // `composeOpen` opens the window. `composeBlank` -- which this called until now --
      // returns the *contents* of a blank draft and opens nothing, so New Message fetched a
      // draft, dropped it on the floor and left no trace. The compose window calls
      // `composeBlank` itself once it is open, which is what that command is for.
      void composeOpen().catch(failed('A new message could not be opened'))
    }, [failed]),

    reply: useCallback(() => {
      if (only !== undefined) void composeOpen(only, 'reply').catch(failed('Reply failed'))
    }, [only, failed]),
    replyAll: useCallback(() => {
      if (only !== undefined) void composeOpen(only, 'replyAll').catch(failed('Reply failed'))
    }, [only, failed]),
    forward: useCallback(() => {
      if (only !== undefined) void composeOpen(only, 'forward').catch(failed('Forward failed'))
    }, [only, failed]),

    // The original as a file rather than a quote. It can fail for a reason the user can act
    // on — the message has to have been downloaded in full — and the core says so in words.
    forwardAsAttachment: useCallback(() => {
      if (only !== undefined) {
        void composeOpen(only, 'forwardAsAttachment').catch(failed('Forward failed'))
      }
    }, [only, failed]),

    // Each message goes to its *own* account's Archive, resolved in the core. "All Inboxes"
    // means a selection routinely spans two accounts, and there is no single archive.
    archive: useCallback(() => {
      archive.mutate(selectedMessageIds)
      leaveReaderIfRemoving()
    }, [selectedMessageIds, archive, leaveReaderIfRemoving]),

    delete: useCallback(() => {
      remove.mutate({ ids: selectedMessageIds, permanent: false })
      leaveReaderIfRemoving()
    }, [selectedMessageIds, remove, leaveReaderIfRemoving]),

    deletePermanently: useCallback(() => {
      remove.mutate({ ids: selectedMessageIds, permanent: true })
      leaveReaderIfRemoving()
    }, [selectedMessageIds, remove, leaveReaderIfRemoving]),

    // The core decides the direction from the stored rows, so the window keeps no second copy
    // of what is read — which would be stale the moment another client changed it.
    toggleRead: useCallback(() => {
      toggleRead.mutate(selectedMessageIds)
    }, [selectedMessageIds, toggleRead]),

    flag: useCallback(() => {
      toggleFlag.mutate(selectedMessageIds)
    }, [selectedMessageIds, toggleFlag]),

    markJunk: useCallback(() => {
      void junkMark(selectedMessageIds, true).catch(failed('That could not be marked as junk'))
      leaveReaderIfRemoving()
    }, [selectedMessageIds, failed, leaveReaderIfRemoving]),

    moveTo: useCallback(() => {
      setMovingTo(true)
    }, []),

    // Ctrl+Shift+E. The feature existed and the shortcut did not reach it: the redirect sheet
    // is owned by each message row inside the reader, opened by a per-message button, so
    // there was nothing for a shell-level chord to call and no handler was written. The shell
    // owns a second copy for the selected message, the same way it owns the mailbox picker
    // for Move To.
    redirect: useCallback(() => {
      if (only !== undefined) setRedirecting(true)
    }, [only]),

    runRules: useCallback(() => {
      void rulesRun(selectedMessageIds)
        .then((report) => {
          toast.show({
            title:
              report.matched === 0
                ? 'No rules matched'
                : `${String(report.matched)} of ${String(report.examined)} messages matched`,
          })
        })
        .catch(failed('The rules could not be run'))
    }, [selectedMessageIds, toast, failed]),

    // Not on the toolbar — the toolbar's flag control is `FlagMenu`, which sets colours
    // itself. The context menu's swatch strip is a design-system primitive with no opinion
    // about mail, so the shell supplies the verb.
    setFlag: useCallback(
      (colour: string | null) => {
        void flagSet(selectedMessageIds, colour).catch(failed('The flag could not be set'))
      },
      [selectedMessageIds, failed],
    ),

    mute: useCallback(
      (muted: boolean) => {
        void muteThread(selectedMessageIds, muted)
          .then(() => {
            // Said out loud because muting is invisible otherwise: nothing about the row
            // changes, and the effect — no notifications — only shows up by not happening.
            toast.show({
              title: muted ? 'Conversation muted' : 'Conversation unmuted',
              description: muted
                ? 'Replies still arrive, but will not notify you.'
                : 'Replies will notify you again.',
            })
          })
          .catch(failed('That conversation could not be muted'))
      },
      [selectedMessageIds, toast, failed],
    ),

    blockSender: useCallback(
      (address: string) => {
        void blockSender(address)
          .then(() => {
            // Said out loud because blocking is retroactive: the core files everything already
            // here from that address as junk, and a silent menu click would leave the user
            // wondering where their mail went. New mail from it arrives as junk too.
            toast.show({
              title: `Blocked ${address}`,
              description: 'Mail from this address, already here and still to come, is junk.',
            })
          })
          .catch(failed('That sender could not be blocked'))
      },
      [toast, failed],
    ),

    unblockSender: useCallback(
      (address: string) => {
        void unblockSender(address)
          .then(() => {
            // The reverse is not symmetric, and saying so is the honest thing: unblocking stops
            // future mail being filed, it does not walk back what was already filed.
            toast.show({
              title: `Unblocked ${address}`,
              description: 'Mail already marked as junk stays where it is.',
            })
          })
          .catch(failed('That sender could not be unblocked'))
      },
      [toast, failed],
    ),

    autoDelete: useCallback(() => {
      setAutoDeleting(selectedMessageIds)
    }, [selectedMessageIds]),

    undo,
    redo,

    // Ctrl+1 to Ctrl+9. docs/01 §14. Jumps to the nth row of Favourites, which is the list
    // Mail's own Cmd+1-9 walks, and it is built from the same `buildSidebar` the sidebar
    // renders -- so the nth shortcut and the nth visible row cannot disagree.
    //
    // This was listed in the Help sheet and bound nowhere. `parseChord` returns null for the
    // range `Ctrl+1-9`, so the table skipped the row and no handler was ever written for it;
    // the dispatcher now special-cases the digits.
    //
    // In the order the user left Favourites in, so a favourite dragged to the top is Ctrl+1.
    jumpToMailbox: useCallback(
      (position: number) => {
        const section = buildSidebar(accounts, mailboxes, smart, flagNames, vips, favourites)[0]
        const node = section?.nodes[position - 1]
        if (node === undefined) return

        const selection = selectionForNode(node)
        if (selection !== null) selectMailbox(selection)
      },
      [accounts, mailboxes, smart, flagNames, vips, favourites, selectMailbox],
    ),

    // Ctrl+↓ and Ctrl+↑. docs/01 §14 — within the open conversation, not between rows, which
    // is what the plain arrows already do in the list.
    //
    // Both were listed in the Help sheet and bound nowhere: `parseChord` rejected every arrow,
    // including a modified one, so the dispatcher skipped their rows and no handler was ever
    // written. The reader had no notion of a position inside a thread either; it has one now,
    // in the store, so the chord and the pane agree on where "here" is.
    nextInThread: useCallback(() => {
      moveInThread(
        1,
        openThread.map((message) => message.id),
      )
    }, [moveInThread, openThread]),

    previousInThread: useCallback(() => {
      moveInThread(
        -1,
        openThread.map((message) => message.id),
      )
    }, [moveInThread, openThread]),

    search: focusSearch,

    getMail: useCallback(() => {
      void syncAll().catch(failed('Could not check for new mail'))
    }, [failed]),

    toggleSidebar: useCallback(() => {
      toggleSidebar()
    }, [toggleSidebar]),

    showShortcuts: useCallback(() => {
      setShowingShortcuts(true)
    }, []),

    commandPalette: useCallback(() => {
      setShowingPalette(true)
    }, []),

    settings: openSettings,
  }

  useShortcuts(actions, { hasSelection: selectedMessageIds.length > 0 })

  // Open on the first account's inbox once the mailboxes arrive. The store starts with no
  // selection because it no longer owns the data and cannot know what exists.
  const firstInbox = mailboxes.find((mailbox) => mailbox.role === 'inbox') ?? mailboxes[0]
  useEffect(() => {
    if (selectedNodeId === '' && firstInbox) {
      selectMailbox({
        nodeId: `mailbox-${String(firstInbox.id)}`,
        label: firstInbox.displayName,
        mailboxIds: [firstInbox.id],
      })
    }
  }, [selectedNodeId, firstInbox, selectMailbox])

  /**
   * Keeps the selection in step with the sidebar when the sidebar changes under it.
   *
   * Three cases, all new with the mailbox menu:
   *
   *  - **The open folder was renamed.** Its row is the same row, so the highlight stayed, but
   *    the list's heading is the label captured when it was selected, and went on saying the
   *    old name.
   *  - **The favourite it was opened from was removed.** The mailbox is still there, so the
   *    selection moves to the mailbox's own row rather than to nothing — the highlight would
   *    otherwise vanish from under a list that is still showing it.
   *  - **The open folder was deleted.** The list sat on a mailbox that no longer existed: an
   *    empty pane under a name that was gone. Mail moves to the Inbox, and so does this. Only
   *    when *every* mailbox of the selection has gone — All Inboxes losing one account still has
   *    the others to show.
   *
   * The first two keep the open message; only the third starts again.
   */
  const selectionPredicate = useMailStore((state) => state.selection.predicate)
  const retargetSelection = useMailStore((state) => state.retargetSelection)
  const sidebarNodes = useMemo(
    () => allNodes(buildSidebar(accounts, mailboxes, smart, flagNames, vips, favourites)),
    [accounts, mailboxes, smart, flagNames, vips, favourites],
  )

  const accountNames = useMemo(
    () => new Map(accounts.map((account) => [account.id, account.displayName])),
    [accounts],
  )
  const commands = useCommands(actions, selectedMessageIds.length > 0, sidebarNodes, accountNames)

  useEffect(() => {
    if (!mailboxesQuery.isSuccess || selectedNodeId === '') return

    const node = sidebarNodes.find((each) => each.id === selectedNodeId)
    if (node !== undefined) {
      if (node.label !== selectionLabel) retargetSelection(node.id, node.label)
      return
    }

    // A saved search whose row is not built yet, or has gone, is not this effect's business.
    if (selectionPredicate !== undefined || selectionMailboxIds.length === 0) return

    const known = mailboxes.filter((mailbox) => selectionMailboxIds.includes(mailbox.id))
    const [only] = known

    if (known.length === 1 && only !== undefined) {
      retargetSelection(`mailbox-${String(only.id)}`, only.displayName)
      return
    }

    if (known.length === 0 && firstInbox !== undefined) {
      selectMailbox({
        nodeId: `mailbox-${String(firstInbox.id)}`,
        label: firstInbox.displayName,
        mailboxIds: [firstInbox.id],
      })
    }
  }, [
    mailboxesQuery.isSuccess,
    sidebarNodes,
    mailboxes,
    selectedNodeId,
    selectionLabel,
    selectionMailboxIds,
    selectionPredicate,
    firstInbox,
    selectMailbox,
    retargetSelection,
  ])

  /**
   * Push navigation in the one-pane layout. docs/01 §1.
   *
   * These watch for the selection *changing*, not for it being non-empty. A thread is
   * already selected at startup, so an effect that pushed whenever one exists would land
   * on the reader the instant the window narrowed — skipping past the list the user was
   * looking at. The refs remember what was last seen so the first run after a resize is a
   * no-op rather than a jump.
   */
  const lastThread = useRef(selectedMessageIds[0])
  const lastMailbox = useRef(selectedNodeId)

  // Only a selection the user made opens the reader. The list's own choices -- its first row when
  // a mailbox opens, the next row when one leaves -- used to open it too (M38).
  const selectionByUser = useMailStore((state) => state.selectionByUser)
  const lastByUser = useRef(selectionByUser)
  useEffect(() => {
    const current = selectedMessageIds[0]
    const changed = current !== lastThread.current
    // The user clicking the very row the app had picked: the selection does not move, but it is
    // now theirs, and that is a request to open it.
    const takenOver = selectionByUser && !lastByUser.current
    lastThread.current = current
    lastByUser.current = selectionByUser

    if (
      (changed || takenOver) &&
      breakpoint === 'one' &&
      selectedMessageIds.length === 1 &&
      selectionByUser
    ) {
      setLevel('reader')
    }
  }, [breakpoint, selectedMessageIds, selectionByUser])

  useEffect(() => {
    const changed = selectedNodeId !== lastMailbox.current
    lastMailbox.current = selectedNodeId

    if (changed && breakpoint === 'one') setLevel('list')
  }, [breakpoint, selectedNodeId])

  // Narrowing to one pane always lands on the list, whatever was selected before.
  useEffect(() => {
    if (breakpoint === 'one') setLevel('list')
  }, [breakpoint])

  const showSidebar = breakpoint === 'three' && !sidebarCollapsed
  const showList = breakpoint !== 'one' || level === 'list'
  const showReader = breakpoint !== 'one' || level === 'reader'

  return (
    <div className={styles.window}>
      <div className={cx(styles.body, breakpoint === 'one' && styles.stacked)}>
        {breakpoint === 'one' && level !== 'mailboxes' && (
          <div className={styles.backBar}>
            <Button
              variant="plain"
              icon={ChevronLeft}
              onClick={() => {
                setLevel(level === 'reader' ? 'list' : 'mailboxes')
              }}
            >
              {level === 'reader' ? 'Messages' : 'Mailboxes'}
            </Button>
          </div>
        )}

        {(showSidebar || (breakpoint === 'one' && level === 'mailboxes')) && (
          <>
            <div
              className={cx(styles.sidebarPane, breakpoint === 'one' && styles.sidebarPaneFull)}
              style={breakpoint === 'one' ? undefined : { width: `${String(sidebarWidth)}px` }}
            >
              <Sidebar
                onOpenSettings={openSettings}
                onOpenPalette={actions.commandPalette}
                contextMenu={mailboxMenu.menu}
              />
            </div>
            {breakpoint === 'three' && (
              <PaneDivider
                label="Sidebar width"
                quiet
                value={sidebarWidth}
                min={SIDEBAR_MIN}
                max={SIDEBAR_MAX}
                onChange={setSidebarWidth}
              />
            )}
          </>
        )}

        {(showList || showReader) && (
          <div
            className={cx(
              styles.sheet,
              !showSidebar && styles.sheetAlone,
              breakpoint === 'one' && styles.sheetFull,
              classicLayout && breakpoint !== 'one' && styles.classic,
            )}
          >
            {showList && (
              <div
                className={styles.listPane}
                style={
                  breakpoint === 'one' || classicLayout
                    ? undefined
                    : { width: `${String(listWidth)}px` }
                }
              >
                <MessageList
                  showSidebarToggle={!showSidebar}
                  contextMenu={(rows) => (
                    <MessageContextMenu
                      rows={rows}
                      flagNames={flagNames}
                      blocked={blockedSenders}
                      actions={actions}
                    />
                  )}
                  searchRows={searching ? search.visible.map((hit) => hit.row) : undefined}
                  searchRunning={search.running}
                  searchFailed={search.failed}
                  scopeBar={
                    searching ? (
                      <ScopeBar
                        place={search.place}
                        state={search.state}
                        mailboxLabel={selectionLabel}
                        resultCount={search.visible.length}
                        onPlaceChange={search.setPlace}
                        onStateChange={search.setState}
                        onSaveSearch={() => {
                          setSavingSearch(true)
                        }}
                      />
                    ) : undefined
                  }
                />
              </div>
            )}

            {showList && showReader && breakpoint !== 'one' && !classicLayout && (
              <PaneDivider
                label="Message list width"
                value={listWidth}
                min={LIST_MIN}
                max={LIST_MAX}
                onChange={setListWidth}
              />
            )}

            {showReader && (
              <div className={styles.readerPane}>
                {/* The catch-all. The message frame has its own boundary, so this is for anything
                    else in the reader; without one, an error there unmounted the whole window. */}
                <ErrorBoundary
                  label="reader"
                  resetKey={selectedMessageIds.join(',')}
                  fallback={
                    <EmptyState
                      variant="hero"
                      tone="error"
                      icon={AlertTriangle}
                      title="This message could not be shown"
                      description="Choose another message to carry on."
                    />
                  }
                >
                  <Reader
                    toolbar={{
                      search: search.text,
                      onSearchChange: search.setText,
                      onSearchCommit: search.commit,
                      actions,
                      // Only meaningful for one message: with several selected there is no single
                      // colour to tick, and the menu says so by ticking nothing.
                      flagColor: selectedMessage?.flagColor,
                    }}
                  />
                </ErrorBoundary>
              </div>
            )}
          </div>
        )}
      </div>

      <ShortcutSheet open={showingShortcuts} onOpenChange={setShowingShortcuts} />

      <CommandPalette open={showingPalette} onOpenChange={setShowingPalette} commands={commands} />

      <SaveSearchSheet
        open={savingSearch}
        onOpenChange={setSavingSearch}
        text={search.text}
        state={search.state}
        mailboxNames={
          search.place === 'mailbox'
            ? mailboxes
                .filter((mailbox) => selectionMailboxIds.includes(mailbox.id))
                .map((mailbox) => mailbox.displayName)
            : []
        }
      />

      {only !== undefined && (
        <RedirectSheet
          open={redirecting}
          onOpenChange={setRedirecting}
          messageId={only}
          subject={selectedMessage?.subject ?? ''}
        />
      )}

      <AutoDeleteSheet
        messageIds={autoDeleting}
        onClose={() => {
          setAutoDeleting([])
        }}
      />

      {mailboxMenu.sheets}

      <MailboxPicker
        open={movingTo}
        onOpenChange={setMovingTo}
        mailboxes={destinations}
        accounts={accounts}
        unavailable={
          selectedAccountIds.length > 1
            ? 'These messages are in different accounts, and mail cannot move between accounts.'
            : 'There is nowhere to move these.'
        }
        title={
          selectedMessageIds.length === 1
            ? 'Move message to…'
            : `Move ${String(selectedMessageIds.length)} messages to…`
        }
        onChoose={(mailboxId) => {
          move.mutate({ ids: selectedMessageIds, mailboxId })
          leaveReaderIfRemoving()
        }}
      />
    </div>
  )
}

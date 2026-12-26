import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from 'react'
import { useVirtualizer } from '@tanstack/react-virtual'
import {
  ArrowDownUp,
  Inbox,
  ListFilter,
  AlertTriangle,
  MailCheck,
  MoreHorizontal,
  PanelLeft,
  SearchX,
} from 'lucide-react'

import {
  useArchiveMessages,
  useDeleteMessages,
  useMailboxes,
  useMessages,
  useSmartCount,
  useSmartMessages,
  useToggleRead,
} from '@/app/queries'
import { useBodyPrefetch } from '@/features/reader/useBodyPrefetch'
import type { Density } from '@/lib/appearance'
import { cx } from '@/lib/cx'
import { useAppliedDensity } from '@/app/useAppliedDensity'
import { useToday } from '@/app/useToday'
import { lengthToken } from '@/lib/tokens'
import { useLayoutStore } from '@/store/layout'
import { useMailStore } from '@/store/mail'
import { useSettingsStore } from '@/store/settings'
import {
  Button,
  ContextMenu,
  EmptyState,
  IconButton,
  Menu,
  MenuItem,
  MenuSection,
  MenuSeparator,
  Tooltip,
} from '@/ui'

// Aliased: `MessageRow` in this file is the row *component*, and the generated type of the
// same name would shadow it.
import type { MessageRow as Row } from '@/lib/generated/MessageRow'

import { MessageRow } from './MessageRow'
import { startMessageDrag } from '@/lib/messageDrag'

import { setMessageDragImage } from './dragDeck'
import { listCounts } from './listCounts'
import { buildListItems, rowElementId } from './rows'
import { SORT_LABELS, sortRows, type SortField } from './sort'

import styles from './MessageList.module.css'

/** Only reached when the cascade has not applied; these mirror the authored tokens. */
const ROW_BASE_FALLBACK_PX = 54
const ROW_STEP_FALLBACK_PX = 17
const HEADER_FALLBACK_PX = 26
const OVERSCAN = 8

/**
 * How close to the end the virtualiser must get before the next page is requested.
 *
 * Far enough ahead that the fetch lands before the user reaches the bottom, so scrolling
 * never stops at a spinner — docs/02 §6.10 does not permit one in the list anyway.
 */
const PREFETCH_ROWS = 30

export interface MessageListProps {
  /** True when the sidebar pane is not on screen, so the toggle moves here. */
  showSidebarToggle?: boolean
  /**
   * Search results to show instead of the mailbox.
   *
   * `undefined` means no search is running. An *empty array* means one is and found nothing —
   * a distinction the list has to draw, because "no messages here" and "nothing matched" are
   * different things to be told.
   */
  searchRows?: Row[] | undefined
  /** The search has not answered yet. Ignored when `searchRows` is undefined. */
  searchRunning?: boolean
  /** The search failed, rather than finding nothing. Ignored when `searchRows` is undefined. */
  searchFailed?: boolean
  /** Rendered above the rows while a search is running. */
  scopeBar?: ReactNode
  /**
   * The right-click menu, built from the rows it will act on.
   *
   * A render function rather than a node, because only the list knows which rows are involved
   * — and only the shell knows what the actions are. Inverting it this way keeps the list from
   * growing a dependency on every message action in the app.
   */
  contextMenu?: ((rows: Row[]) => ReactNode) | undefined
}

/**
 * The message list. docs/01 §4 — "the single most important surface".
 *
 * Virtualised with TanStack Virtual over a cursor-paged query. The two work together: the
 * store returns a hundred rows at a time keyed on `(dateReceived, id)`, and the virtualiser
 * asks for the next page as it approaches the end. Neither ever counts or skips, which is
 * what holds the 80ms budget in docs/03 §5 at a hundred thousand messages.
 */
/**
 * Flattens either query's pages into one list of rows.
 *
 * The two shapes differ — the folder query pages a `Page<MessageRow>` with a cursor, the saved
 * search pages a bare `MessageRow[]` by offset — and this is the one place that has to know it.
 */
function flattenPages(data: { pages: (Row[] | { items: Row[] })[] } | undefined): Row[] {
  return (data?.pages ?? []).flatMap((page) => (Array.isArray(page) ? page : page.items))
}

export function MessageList({
  showSidebarToggle = false,
  searchRows,
  searchRunning = false,
  searchFailed = false,
  scopeBar,
  contextMenu,
}: MessageListProps) {
  const selection = useMailStore((state) => state.selection)
  const selectedMessageIds = useMailStore((state) => state.selectedMessageIds)
  const selectMessage = useMailStore((state) => state.selectMessage)
  const toggleMessage = useMailStore((state) => state.toggleMessage)
  const extendSelection = useMailStore((state) => state.extendSelection)
  const moveSelection = useMailStore((state) => state.moveSelection)
  const reconcileSelection = useMailStore((state) => state.reconcileSelection)

  const previewLines = useLayoutStore((state) => state.previewLines)
  const setPreviewLines = useLayoutStore((state) => state.setPreviewLines)
  const toggleSidebar = useLayoutStore((state) => state.toggleSidebar)
  const classicLayout = useLayoutStore((state) => state.classicLayout)
  const toggleClassicLayout = useLayoutStore((state) => state.toggleClassicLayout)
  const sortField = useLayoutStore((state) => state.sortField)
  const sortAscending = useLayoutStore((state) => state.sortAscending)
  const unreadOnly = useLayoutStore((state) => state.unreadOnly)
  const setSort = useLayoutStore((state) => state.setSort)
  const toggleSortDirection = useLayoutStore((state) => state.toggleSortDirection)
  const toggleUnreadOnly = useLayoutStore((state) => state.toggleUnreadOnly)

  const density = useSettingsStore((state) => state.density)
  const setDensity = useSettingsStore((state) => state.setDensity)

  const showPhotos = useLayoutStore((state) => state.showPhotos)
  const toggleShowPhotos = useLayoutStore((state) => state.toggleShowPhotos)
  const [focused, setFocused] = useState(false)

  const scrollRef = useRef<HTMLDivElement>(null)

  const { data: mailboxes = [] } = useMailboxes()
  // Two queries, one of which is always disabled. A saved search and a folder ask the core
  // different questions — one carries a predicate, the other a mailbox list — and hooks cannot
  // be called conditionally, so the row is chosen after both have run rather than before.
  //
  // Both are disabled while a search is running: the rows come from the search instead, and
  // leaving them enabled keeps a mailbox query in flight behind results nobody is looking at.
  const searching = searchRows !== undefined

  const folders = useMessages(
    searching || selection.predicate !== undefined ? [] : selection.mailboxIds,
    unreadOnly,
  )
  const saved = useSmartMessages(searching ? undefined : selection.predicate)
  const { data: smartCount } = useSmartCount(selection.predicate)

  const query = selection.predicate === undefined ? folders : saved
  const { data, fetchNextPage, hasNextPage, isFetchingNextPage, refetch } = query

  // A search's own state, not the mailbox query's. That query is disabled while searching, and
  // a disabled query is pending for ever, so "No messages match that search" could never appear:
  // a search that found nothing showed a blank pane (M36, 2026-11-14 audit).
  const isPending = searching ? searchRunning : query.isPending
  const isError = searching ? searchFailed : query.isError

  // Moves on at midnight, so a window left open overnight does not file yesterday under Today.
  const now = useToday()

  const rows = useMemo(() => {
    // Search results arrive already ranked, and re-sorting them by date would throw the
    // ranking away — which is the whole reason a search is not just a filtered list.
    if (searchRows !== undefined) return searchRows

    return sortRows(flattenPages(data), {
      field: sortField,
      ascending: sortAscending,
    })
  }, [searchRows, data, sortField, sortAscending])

  const order = useMemo(() => rows.map((row) => row.id), [rows])
  const selected = useMemo(() => new Set(selectedMessageIds), [selectedMessageIds])

  // docs/06 Phase 5 §3. Here rather than in the Reader because the prefetch needs the rows
  // *around* the selection, and the visible order lives in this component.
  useBodyPrefetch(selectedMessageIds.length === 1 ? selectedMessageIds[0] : undefined, rows)

  const items = useMemo(
    // Date headers only mean something while the list is in date order; under any other
    // sort they would label runs that are not contiguous in time.
    //
    // Search results are in neither: they are ranked by relevance, whatever the sort says. With
    // headers, "Today" and "Yesterday" repeated down the results, each a new header with the key
    // of the last one, and the duplicate keys left stale headers drawn over the inbox once the
    // search was cleared (M34, 2026-11-14 audit).
    () =>
      buildListItems({
        rows,
        now,
        selected,
        grouped: sortField === 'date' && searchRows === undefined,
      }),
    [rows, now, selected, sortField, searchRows],
  )

  // Select the first row once a mailbox's first page arrives, rather than leaving the reader
  // empty — the flash of "No Message Selected" on every mailbox switch is something Mail
  // never shows.
  const firstId = rows[0]?.id
  useEffect(() => {
    // The app's choice, not the user's: the one-pane layout must not open it (M38).
    if (selectedMessageIds.length === 0 && firstId !== undefined) selectMessage(firstId, 'auto')
  }, [firstId, selectedMessageIds.length, selectMessage])

  // Where the selection sits while it is still in the list, remembered so that when it leaves
  // the row that slid into its place can be selected.
  const selectedAt = useRef(0)
  const firstSelected = selectedMessageIds[0]
  useEffect(() => {
    if (firstSelected === undefined) return
    const at = order.indexOf(firstSelected)
    if (at !== -1) selectedAt.current = at
  }, [order, firstSelected])

  // Follow the list when the selection leaves it.
  //
  // Deleting a message is a **move to Trash**, so the row is still there in the database — the
  // reader asked for it again after the invalidation, got it, and went on rendering the message
  // the user had just deleted. Clearing the query cache could never have fixed that; the
  // selection itself has to move on, which is what every mail client does and what makes Delete
  // usable more than once without reaching for the mouse.
  //
  // Written against "the selection is no longer in the list" rather than against the delete, so
  // archive, move, a rule filing something and a sync removing a message expunged elsewhere all
  // behave the same way.
  useEffect(() => {
    reconcileSelection(order, selectedAt.current)
  }, [order, reconcileSelection])

  // Read once per render rather than per item: getComputedStyle forces a style recalc, and
  // calling it inside estimateSize would do that a hundred times a frame. The density the
  // document is drawn at is in the dependencies because it changes the token — that one, not
  // the setting, which moves a render before the token does. See `useAppliedDensity`.
  const appliedDensity = useAppliedDensity()
  const rowHeight = useMemo(() => {
    const base = lengthToken('--list-row-height-0', ROW_BASE_FALLBACK_PX)
    const step =
      lengthToken('--list-row-height-1', ROW_BASE_FALLBACK_PX + ROW_STEP_FALLBACK_PX) - base
    return base + previewLines * (step > 0 ? step : ROW_STEP_FALLBACK_PX)
    // The density is not read here, but it changes the CSS custom property that is.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- React cannot see that.
  }, [previewLines, appliedDensity])

  const headerHeight = useMemo(
    () => lengthToken('--list-date-header-height', HEADER_FALLBACK_PX),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- as above.
    [appliedDensity],
  )

  const virtualiser = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (index) => (items[index]?.kind === 'header' ? headerHeight : rowHeight),
    overscan: OVERSCAN,
    getItemKey: (index) => items[index]?.key ?? index,
  })

  const virtualItems = virtualiser.getVirtualItems()

  // Fetch ahead of the viewport rather than at the bottom of it.
  const lastVisible = virtualItems[virtualItems.length - 1]?.index ?? 0
  useEffect(() => {
    if (hasNextPage && !isFetchingNextPage && lastVisible >= items.length - PREFETCH_ROWS) {
      void fetchNextPage()
    }
  }, [hasNextPage, isFetchingNextPage, lastVisible, items.length, fetchNextPage])

  /** Whichever section the topmost visible item belongs to, drawn over the list. */
  const stickyLabel = useMemo(() => {
    const first = virtualItems[0]
    if (!first) return null

    for (let index = first.index; index >= 0; index -= 1) {
      const item = items[index]
      if (item?.kind === 'header') return item.label
    }
    return null
  }, [virtualItems, items])

  const onRowSelect = useCallback(
    (id: number, modifiers: { shift: boolean; toggle: boolean }) => {
      if (modifiers.shift) extendSelection(id, order)
      else if (modifiers.toggle) toggleMessage(id)
      else selectMessage(id)
    },
    [extendSelection, toggleMessage, selectMessage, order],
  )

  const archive = useArchiveMessages()
  const toggleRead = useToggleRead()
  const remove = useDeleteMessages()

  // Both act on the swiped row alone, never on the selection. A gesture aimed at one row that
  // silently archived nine others because they happened to be selected is the kind of thing
  // people stop trusting an app over — and unlike a keyboard shortcut, a swipe carries no
  // suggestion that it applies to anything but the thing under the fingers.
  const onSwipeArchive = useCallback(
    (id: number) => {
      archive.mutate([id])
    },
    [archive],
  )

  const onSwipeToggleRead = useCallback(
    (id: number) => {
      toggleRead.mutate([id])
    },
    [toggleRead],
  )

  // The bin on a row the pointer is over. The row alone, like the two above, and to the Trash
  // rather than for good, so Ctrl+Z brings it back.
  const onRowDelete = useCallback(
    (id: number) => {
      remove.mutate({ ids: [id], permanent: false })
    },
    [remove],
  )

  // Published for anything that has to offer the selection a destination — the Move to
  // picker, and the sidebar's drop targets by way of the same rule. Only the list can answer
  // it: the store holds message ids, and an id does not say which account it belongs to.
  const setSelectedAccountIds = useMailStore((state) => state.setSelectedAccountIds)

  useEffect(() => {
    const byId = new Map(rows.map((row) => [row.id, row]))
    const accounts = new Set<number>()
    for (const id of selectedMessageIds) {
      const row = byId.get(id)
      if (row !== undefined) accounts.add(row.accountId)
    }
    setSelectedAccountIds([...accounts].sort((a, b) => a - b))
  }, [rows, selectedMessageIds, setSelectedAccountIds])

  const onDragStart = useCallback(
    (id: number, transfer: DataTransfer) => {
      // Dragging an unselected row drags that row, not the selection — what every list on
      // both platforms does, and what stops a stray drag moving nine messages that were
      // selected earlier.
      const current = useMailStore.getState().selectedMessageIds
      const dragged = current.includes(id) ? current : [id]
      if (dragged.length === 1) selectMessage(id)

      // Described from the rows rather than from the ids alone, because where a message may
      // be dropped depends on the account and mailbox it is in, and only the list has those.
      const byId = new Map(rows.map((row) => [row.id, row]))
      const dragging = dragged
        .map((messageId) => byId.get(messageId))
        .filter((row) => row !== undefined)

      startMessageDrag(
        transfer,
        dragging.map((row) => ({
          id: row.id,
          accountId: row.accountId,
          mailboxId: row.mailboxId,
        })),
      )

      // Built from the same rows the transfer was described from, so what the user sees under
      // the cursor and what the drop will actually move cannot disagree. This is the only
      // scope holding all three: the rows, the count, and the transfer.
      setMessageDragImage(transfer, dragging, id)
    },
    [rows, selectMessage],
  )

  /**
   * The rows a right-click acts on, and the selection it leaves behind.
   *
   * Right-clicking inside the selection keeps it — that is how a menu comes to act on nine
   * messages. Right-clicking *outside* it selects that row first, which is what every list on
   * both platforms does and what stops a menu quietly acting on something off screen.
   */
  const [menuRows, setMenuRows] = useState<Row[]>([])

  const onContextMenuOpen = useCallback(
    (event: ReactMouseEvent<HTMLDivElement>): boolean => {
      const element =
        event.target instanceof Element ? event.target.closest('[data-message-id]') : null

      // The empty space below the last row. Refusing here is what stops a menu appearing that
      // would act on a selection the pointer is nowhere near.
      if (element === null) return false

      const id = Number(element.getAttribute('data-message-id'))
      const byId = new Map(rows.map((row) => [row.id, row]))
      const target = byId.get(id)
      if (target === undefined) return false

      const current = useMailStore.getState().selectedMessageIds
      if (current.includes(id)) {
        setMenuRows(current.map((each) => byId.get(each)).filter((row) => row !== undefined))
      } else {
        selectMessage(id)
        setMenuRows([target])
      }

      return true
    },
    [rows, selectMessage],
  )

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const delta = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0
    if (delta === 0) return

    event.preventDefault()
    moveSelection(delta, order)

    // Moving the selection is state; following it with the viewport is not, and nothing else
    // did it. The highlight walked out of the rendered window and the list sat still, so
    // holding ArrowDown looked like the list had frozen. It also stopped dead partway: the
    // infinite-scroll prefetch below keys off the last *visible* index, which never advanced,
    // so the next page was never requested and the selection hit the end of page one.
    //
    // Read back from the store rather than recomputing the target here, so there is one
    // definition of where the selection went — this cannot drift from moveSelection's own
    // clamping at the ends of the list.
    const moved = useMailStore.getState().selectedMessageIds[0]
    if (moved === undefined) return

    // Searched in `items`, not `order`: the virtualiser counts date headers as rows, so an
    // index into the message ids would land further and further off as the list grows.
    const index = items.findIndex((item) => item.kind === 'row' && item.message.id === moved)
    if (index !== -1) virtualiser.scrollToIndex(index, { align: 'auto' })
  }

  // A unified row spans several mailboxes and belongs to no single account, so the header
  // names the row rather than trying to name an account.
  const counts = listCounts(selection, mailboxes, smartCount)

  return (
    <div className={styles.pane}>
      <header className={styles.header} data-tauri-drag-region>
        {showSidebarToggle && (
          <Tooltip
            content="Show sidebar"
            trigger={
              <IconButton
                icon={PanelLeft}
                label="Show sidebar"
                className={styles.sidebarToggle}
                onClick={toggleSidebar}
              />
            }
          />
        )}

        <div className={styles.titles}>
          <h1 className={styles.title}>{selection.label}</h1>
          <p className={cx(styles.subtitle, 'tabular')}>
            {/* A no-break space while a smart row's count is coming, so the title does not move. */}
            {counts === null ? ' ' : `${String(counts.total)} messages`}
            {counts !== null && counts.unread > 0 ? `, ${String(counts.unread)} unread` : ''}
          </p>
        </div>

        <div className={styles.headerActions}>
          <Tooltip
            content={unreadOnly ? 'Show all messages' : 'Show unread only'}
            trigger={
              <IconButton
                icon={ListFilter}
                label={unreadOnly ? 'Show all messages' : 'Show unread only'}
                size="sm"
                toggled={unreadOnly}
                onClick={toggleUnreadOnly}
              />
            }
          />

          {/* docs/01 §4 — the sort menu at the list header right. */}
          <Menu
            label="Sort messages"
            placement="bottom-end"
            trigger={<IconButton icon={ArrowDownUp} label="Sort" size="sm" />}
          >
            <MenuSection label="Sort by">
              {(Object.keys(SORT_LABELS) as SortField[]).map((field) => (
                <MenuItem
                  key={field}
                  label={SORT_LABELS[field]}
                  checked={sortField === field}
                  onClick={() => {
                    setSort(field)
                  }}
                />
              ))}
            </MenuSection>

            <MenuSeparator />

            <MenuItem
              label={sortAscending ? 'Ascending' : 'Descending'}
              checked
              onClick={toggleSortDirection}
            />
          </Menu>

          <Menu
            label="List options"
            placement="bottom-end"
            trigger={<IconButton icon={MoreHorizontal} label="List options" size="sm" />}
          >
            <MenuItem label="Show Contact Photos" checked={showPhotos} onClick={toggleShowPhotos} />
            <MenuItem
              label="Use Classic Layout"
              checked={classicLayout}
              onClick={toggleClassicLayout}
            />

            <MenuSeparator />

            <MenuSection label="Preview">
              {([0, 1, 2, 3, 4, 5] as const).map((lines) => (
                <MenuItem
                  key={lines}
                  label={lines === 0 ? 'None' : `${String(lines)} Line${lines > 1 ? 's' : ''}`}
                  checked={previewLines === lines}
                  onClick={() => {
                    setPreviewLines(lines)
                  }}
                />
              ))}
            </MenuSection>

            <MenuSeparator />

            <MenuSection label="Density">
              {(['compact', 'default', 'comfortable'] as const).map((mode: Density) => (
                <MenuItem
                  key={mode}
                  label={mode.charAt(0).toUpperCase() + mode.slice(1)}
                  checked={density === mode}
                  onClick={() => {
                    setDensity(mode)
                  }}
                />
              ))}
            </MenuSection>
          </Menu>
        </div>
      </header>

      {scopeBar}

      <div className={styles.listWrap}>
        {stickyLabel !== null && (
          <div className={styles.sticky} aria-hidden="true">
            {stickyLabel}
          </div>
        )}

        {/* A query that failed, which is not an empty mailbox.
            
            This branch did not exist: `isError` was never taken from the query, so a failure
            left `rows` empty and `isPending` false and the pane said "This mailbox is empty —
            New mail will appear here as it arrives." For a mail client that is the worst
            available lie: it reads as *your mail is gone*, and the note below about a blank pane
            being indistinguishable from a broken one was written without this case being
            handled. */}
        {rows.length === 0 && !isPending && isError && !searching && (
          <EmptyState
            icon={AlertTriangle}
            title="This mailbox could not be loaded"
            description="Your mail is still here. Something went wrong reading it."
            action={
              <Button
                variant="bordered"
                onClick={() => {
                  void refetch()
                }}
              >
                Try again
              </Button>
            }
          />
        )}

        {rows.length === 0 && !isPending && isError && searching && (
          <EmptyState
            icon={AlertTriangle}
            title="The search could not be run"
            description="Your mail is still here. Try the search again, or change a word."
          />
        )}

        {/* Every reason the list can be empty, each saying which one it is. A blank pane is
            indistinguishable from a broken one, and the user's next move is to reload. */}
        {rows.length === 0 && !isPending && !isError && (
          <EmptyState
            {...(searching
              ? {
                  icon: SearchX,
                  title: 'No messages match that search',
                  description: 'Try fewer words, or search All Mailboxes instead of just this one.',
                }
              : unreadOnly
                ? {
                    icon: MailCheck,
                    title: 'Nothing unread here',
                    description: 'Everything in this mailbox has been read.',
                    action: (
                      <Button
                        variant="bordered"
                        onClick={() => {
                          toggleUnreadOnly()
                        }}
                      >
                        Show all messages
                      </Button>
                    ),
                  }
                : {
                    icon: Inbox,
                    title: 'This mailbox is empty',
                    description: 'New mail will appear here as it arrives.',
                  })}
          />
        )}

        {/* One menu around every row, not one per row: the list is virtualised, so a menu per
            row would build and tear down a floating tree on every scroll. `onContextMenuOpen`
            works out which row the pointer was over and refuses the empty space below them. */}
        {/* No className. `ContextMenu`'s region is `display: contents` on purpose, so it adds
            no box of its own — the scroller below still sizes against the pane. Giving it one
            put a flex container in between and the virtualiser measured the wrong height. */}
        <ContextMenu
          label="Message actions"
          onOpen={onContextMenuOpen}
          menu={contextMenu?.(menuRows)}
        >
          <div
            ref={scrollRef}
            role="listbox"
            aria-label="Messages"
            aria-multiselectable
            aria-busy={isPending}
            // Focus stays on the list, so it says which row is current. See `rowElementId`.
            {...(selectedMessageIds[0] === undefined
              ? {}
              : { 'aria-activedescendant': rowElementId(selectedMessageIds[0]) })}
            tabIndex={0}
            className={cx(styles.scroll, focused && 'messageListFocused')}
            onKeyDown={onKeyDown}
            onFocus={() => {
              setFocused(true)
            }}
            onBlur={() => {
              setFocused(false)
            }}
          >
            <div
              className={styles.inner}
              style={{ height: `${String(virtualiser.getTotalSize())}px` }}
            >
              {virtualItems.map((virtualItem) => {
                const item = items[virtualItem.index]
                if (!item) return null

                return (
                  <div
                    key={virtualItem.key}
                    className={styles.item}
                    style={{
                      height: `${String(virtualItem.size)}px`,
                      transform: `translateY(${String(virtualItem.start)}px)`,
                    }}
                  >
                    {item.kind === 'header' ? (
                      <div className={styles.sectionHeader}>{item.label}</div>
                    ) : (
                      <MessageRow
                        message={item.message}
                        now={now}
                        selected={selected.has(item.message.id)}
                        runStart={item.runStart}
                        runEnd={item.runEnd}
                        previewLines={previewLines}
                        showPhoto={showPhotos}
                        onSelect={onRowSelect}
                        onDragStart={onDragStart}
                        onSwipeArchive={onSwipeArchive}
                        onSwipeToggleRead={onSwipeToggleRead}
                        onDelete={onRowDelete}
                      />
                    )}
                  </div>
                )
              })}
            </div>
          </div>
        </ContextMenu>
      </div>
    </div>
  )
}

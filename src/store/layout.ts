import { create } from 'zustand'

import { SORT_LABELS, type SortField } from '@/features/messageList/sort'
import { persist, createJSONStorage } from 'zustand/middleware'

/**
 * Window layout the user has arranged. docs/01 §1.
 *
 * Persisted, because Mail remembers all of it across launches and a client that forgets
 * your pane widths every morning is one of the small ways Windows mail apps feel careless.
 * In `localStorage`, because most of it is about this screen. The preview lines, the photos and the
 * sort order are not, and are kept in the database as well; see `layoutPreferences`.
 *
 * Widths are stored in CSS pixels rather than as fractions. A fraction would make the
 * sidebar grow when you maximise the window, which is not what a sidebar does — it stays
 * put and the reader takes the space.
 */

export const SIDEBAR_MIN = 150
export const SIDEBAR_MAX = 400
export const SIDEBAR_DEFAULT = 232

export const LIST_MIN = 260
export const LIST_MAX = 560
export const LIST_DEFAULT = 360

/** docs/01 §4 — View ▸ Preview, 0 to 5 lines. */
export type PreviewLines = 0 | 1 | 2 | 3 | 4 | 5

interface LayoutState {
  sidebarWidth: number
  listWidth: number
  sidebarCollapsed: boolean
  /** docs/01 §1 "Alternate layout" — list on top, reader below. */
  classicLayout: boolean
  previewLines: PreviewLines
  /** docs/01 §4 — View ▸ Show Contact Photos. */
  showPhotos: boolean
  /** Sidebar sections and mailboxes the user has opened, by id. */
  collapsedSections: string[]

  /** docs/01 §4 — the sort menu at the list header right. */
  sortField: SortField
  sortAscending: boolean
  /** The list header's filter button. Applied by the store, not by the client. */
  unreadOnly: boolean

  setSidebarWidth: (width: number) => void
  setListWidth: (width: number) => void
  toggleSidebar: () => void
  toggleClassicLayout: () => void
  setPreviewLines: (lines: PreviewLines) => void
  toggleShowPhotos: () => void
  toggleSection: (id: string) => void
  setSort: (field: SortField) => void
  toggleSortDirection: () => void
  toggleUnreadOnly: () => void
}

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max)

export const useLayoutStore = create<LayoutState>()(
  persist(
    (set) => ({
      sidebarWidth: SIDEBAR_DEFAULT,
      listWidth: LIST_DEFAULT,
      sidebarCollapsed: false,
      classicLayout: false,
      previewLines: 2,
      // On, and remembered. It was a piece of the list's own state, off at every launch, so the
      // menu's tick lasted until the window closed. A face or its initials is the fastest way to
      // tell who a row is from. docs/08 §5.
      showPhotos: true,
      sortField: 'date',
      sortAscending: false,
      unreadOnly: false,
      // The reference has these two closed on a fresh install; leaving every unified row
      // open fills a third of the sidebar with per-account duplicates before the user has
      // touched anything. Flagged for the same reason: seven colours nobody has used yet were
      // the second thing in the sidebar.
      collapsedSections: ['all-drafts', 'all-sent', 'flagged'],

      setSidebarWidth: (width) => {
        set({ sidebarWidth: clamp(width, SIDEBAR_MIN, SIDEBAR_MAX) })
      },
      setListWidth: (width) => {
        set({ listWidth: clamp(width, LIST_MIN, LIST_MAX) })
      },
      toggleSidebar: () => {
        set((state) => ({ sidebarCollapsed: !state.sidebarCollapsed }))
      },
      toggleClassicLayout: () => {
        set((state) => ({ classicLayout: !state.classicLayout }))
      },
      setPreviewLines: (previewLines) => {
        set({ previewLines })
      },
      toggleShowPhotos: () => {
        set((state) => ({ showPhotos: !state.showPhotos }))
      },
      // Choosing the field you are already sorted by flips the direction, which is what
      // every list on both platforms does and saves a second menu trip.
      setSort: (field) => {
        set((state) =>
          state.sortField === field
            ? { sortAscending: !state.sortAscending }
            : { sortField: field, sortAscending: field === 'from' || field === 'subject' },
        )
      },
      toggleSortDirection: () => {
        set((state) => ({ sortAscending: !state.sortAscending }))
      },
      toggleUnreadOnly: () => {
        set((state) => ({ unreadOnly: !state.unreadOnly }))
      },
      // Stored as the collapsed set rather than the expanded one, so a mailbox added later
      // starts open — which is what you want from a tree you have never touched.
      toggleSection: (id) => {
        set((state) => ({
          collapsedSections: state.collapsedSections.includes(id)
            ? state.collapsedSections.filter((entry) => entry !== id)
            : [...state.collapsedSections, id],
        }))
      },
    }),
    {
      name: 'halcyon.settings.layout',
      storage: createJSONStorage(() => localStorage),
    },
  ),
)

/**
 * The part of the layout that is shared with the user's other computers: how the message list
 * looks, and nothing about the size of anything on this screen. Kept in the database by
 * `useLayoutHandover`, where the core can read it.
 */
export type LayoutPreferences = Pick<
  LayoutState,
  'previewLines' | 'showPhotos' | 'sortField' | 'sortAscending'
>

export function layoutPreferences(state: LayoutPreferences): LayoutPreferences {
  return {
    previewLines: state.previewLines,
    showPhotos: state.showPhotos,
    sortField: state.sortField,
    sortAscending: state.sortAscending,
  }
}

const isPreviewLines = (value: unknown): value is PreviewLines =>
  typeof value === 'number' && [0, 1, 2, 3, 4, 5].includes(value)

const isSortField = (value: unknown): value is SortField =>
  typeof value === 'string' && Object.hasOwn(SORT_LABELS, value)

/** Shows stored preferences. Whatever is missing or makes no sense stays as it is. */
export function applyLayoutPreferences(stored: unknown): void {
  if (typeof stored !== 'object' || stored === null) return
  const { previewLines, showPhotos, sortField, sortAscending } = stored as Record<string, unknown>

  useLayoutStore.setState({
    ...(isPreviewLines(previewLines) && { previewLines }),
    ...(typeof showPhotos === 'boolean' && { showPhotos }),
    ...(isSortField(sortField) && { sortField }),
    ...(typeof sortAscending === 'boolean' && { sortAscending }),
  })
}

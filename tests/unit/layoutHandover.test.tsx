import { renderHook, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { useLayoutHandover } from '@/app/useCarriedSettings'
import * as carry from '@/lib/carry'
import { applyLayoutPreferences, layoutPreferences, useLayoutStore } from '@/store/layout'

/**
 * Preview lines, photos and the sort order, between the window and the database.
 *
 * The database is believed. What must not happen is the window writing what it started with over
 * what another computer has just put there.
 */

vi.mock('@/lib/carry')

const core = vi.mocked(carry)
const usual = {
  previewLines: 2,
  showPhotos: true,
  sortField: 'date',
  sortAscending: false,
} as const

let carried: () => void = () => undefined

beforeEach(() => {
  useLayoutStore.setState(usual)
  core.layoutPreferencesSet.mockResolvedValue()
  core.onSettingsCarried.mockImplementation((handler) => {
    carried = handler
    return Promise.resolve(() => undefined)
  })
})

afterEach(() => {
  vi.resetAllMocks()
})

const shown = () => layoutPreferences(useLayoutStore.getState())

describe('handing the layout over', () => {
  it('takes what is stored over what the window started with, and writes nothing', async () => {
    core.layoutPreferencesGet.mockResolvedValue({ previewLines: 4, showPhotos: false })
    renderHook(() => {
      useLayoutHandover()
    })

    await waitFor(() => {
      expect(shown()).toEqual({ ...usual, previewLines: 4, showPhotos: false })
    })
    expect(core.layoutPreferencesSet).not.toHaveBeenCalled()
  })

  it('hands over what the window has where nothing is stored yet, and every change after', async () => {
    core.layoutPreferencesGet.mockResolvedValue(null)
    renderHook(() => {
      useLayoutHandover()
    })
    await waitFor(() => {
      expect(core.layoutPreferencesSet).toHaveBeenCalledExactlyOnceWith(usual)
    })

    useLayoutStore.getState().setPreviewLines(5)
    expect(core.layoutPreferencesSet).toHaveBeenLastCalledWith({ ...usual, previewLines: 5 })

    // The width of a pane is this screen's own business.
    useLayoutStore.getState().setSidebarWidth(300)
    expect(core.layoutPreferencesSet).toHaveBeenCalledTimes(2)
  })

  it('shows what another computer has changed without announcing it again', async () => {
    core.layoutPreferencesGet.mockResolvedValue(usual)
    renderHook(() => {
      useLayoutHandover()
    })
    await waitFor(() => {
      expect(core.onSettingsCarried).toHaveBeenCalled()
    })

    core.layoutPreferencesGet.mockResolvedValue({
      ...usual,
      sortField: 'from',
      sortAscending: true,
    })
    carried()
    await waitFor(() => {
      expect(shown()).toEqual({ ...usual, sortField: 'from', sortAscending: true })
    })
    for (const [written] of core.layoutPreferencesSet.mock.calls) {
      expect(written).toEqual({ ...usual, sortField: 'from', sortAscending: true })
    }
  })
})

describe('reading a stored layout', () => {
  it.each([
    [null],
    ['dark'],
    [{ previewLines: 9, showPhotos: 'yes', sortField: 'mood', sortAscending: 1 }],
    [{ previewLines: 2.5 }],
  ])('leaves alone what makes no sense: %j', (stored) => {
    applyLayoutPreferences(stored)
    expect(shown()).toEqual(usual)
  })
})

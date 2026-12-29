import { useEffect } from 'react'
import { useQueryClient } from '@tanstack/react-query'

import { layoutPreferencesGet, layoutPreferencesSet, onSettingsCarried } from '@/lib/carry'
import { applyLayoutPreferences, layoutPreferences, useLayoutStore } from '@/store/layout'

/**
 * Shows what another computer has changed, in every window that may have it on screen.
 *
 * Everything the core answers from its store is asked again. Which settings came is not looked
 * at: it happens a few times a day at most, and a list of keys to refresh would be wrong as soon
 * as a page was added. Message bodies are left out, because rendering one fetches its pictures.
 */
export function useCarriedSettings(): void {
  const client = useQueryClient()

  useEffect(() => {
    let cancelled = false
    let stop: (() => void) | undefined

    void onSettingsCarried(() => {
      void client.invalidateQueries({
        predicate: (query) => query.queryKey[0] !== 'messageBody',
      })
    }).then((unlisten) => {
      if (cancelled) unlisten()
      else stop = unlisten
    })

    return () => {
      cancelled = true
      stop?.()
    }
  }, [client])
}

/**
 * Keeps the preview lines, the photos and the sort order of the message list in the database.
 *
 * They lived in `localStorage` alone, where the core cannot see them, so they could not be shared
 * with another computer. The database is the one that is believed, as it is for the theme; see
 * `store/settings.ts` for why. For the main window only: it is the one that has a message list.
 */
export function useLayoutHandover(): void {
  useEffect(() => {
    let cancelled = false
    let stop: (() => void) | undefined
    let known: string | null = null

    const handOver = () => {
      const preferences = layoutPreferences(useLayoutStore.getState())
      const text = JSON.stringify(preferences)
      if (text === known) return
      known = text
      void layoutPreferencesSet(preferences)
    }

    const takeOver = async () => {
      const stored = await layoutPreferencesGet()
      if (cancelled) return

      if (stored === null) {
        // Never handed over: an install from before this. The core tells a default from a choice.
        handOver()
        return
      }
      applyLayoutPreferences(stored)
      known = JSON.stringify(layoutPreferences(useLayoutStore.getState()))
    }

    // Subscribed only once the stored ones are in, or the first thing written would be whatever
    // the window started with.
    let unsubscribe: (() => void) | undefined
    void takeOver().then(() => {
      if (!cancelled) unsubscribe = useLayoutStore.subscribe(handOver)
    })

    void onSettingsCarried(() => {
      void takeOver()
    }).then((unlisten) => {
      if (cancelled) unlisten()
      else stop = unlisten
    })

    return () => {
      cancelled = true
      unsubscribe?.()
      stop?.()
    }
  }, [])
}

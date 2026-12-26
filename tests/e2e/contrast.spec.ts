import { expect, test } from '@playwright/test'

import { ACCENT_PALETTE } from '../../src/lib/appearance'

/**
 * Text that has to be read can be, on every ground it is drawn on. docs/08 §2.
 *
 * scaling.spec.ts measures one pair, --label-2 on --bg-content, because docs/02 §8 names it. The
 * redesign put that colour on more grounds — the canvas, a raised surface, a menu, and the
 * selection tint, which is a different colour for each of the eleven accents — and the message
 * preview, which had been in --label-3 at 1.9:1 and in no test at all, is why this exists.
 */

const FLOOR = 4.5

for (const theme of ['light', 'dark'] as const) {
  test(`secondary text clears ${String(FLOOR)}:1 on every ground, ${theme}`, async ({ page }) => {
    await page.goto('/')
    await expect(page.getByRole('listbox', { name: 'Messages' })).toBeVisible()

    const accents = Object.entries(ACCENT_PALETTE).map(
      ([name, pair]) => [name, pair[theme]] as const,
    )

    const measured = await page.evaluate(
      ([mode, list]) => {
        const root = document.documentElement
        root.dataset.theme = mode

        // A canvas does the reading and the compositing: it takes any colour the browser can
        // parse, color-mix included, and lays one over another the way the page does.
        const canvas = document.createElement('canvas')
        canvas.width = canvas.height = 1
        const context = canvas.getContext('2d', { willReadFrequently: true })
        if (context === null) throw new Error('no canvas')

        const probe = document.createElement('span')
        document.body.append(probe)
        const resolve = (token: string) => {
          probe.style.color = `var(${token})`
          return getComputedStyle(probe).color
        }

        const luminance = (layers: string[]) => {
          for (const layer of layers) {
            context.fillStyle = layer
            context.fillRect(0, 0, 1, 1)
          }
          const [r = 0, g = 0, b = 0] = context.getImageData(0, 0, 1, 1).data
          const [lr = 0, lg = 0, lb = 0] = [r, g, b].map((channel) => {
            const c = channel / 255
            return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4)
          })
          return 0.2126 * lr + 0.7152 * lg + 0.0722 * lb
        }

        const ratio = (ground: string[], ink: string) => {
          const a = luminance(ground)
          const b = luminance([...ground, ink])
          return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
        }

        const out: Record<string, number> = {}
        const ink = resolve('--label-2')

        for (const ground of [
          '--bg-content',
          '--bg-canvas-opaque',
          '--bg-raised',
          '--bg-menu-opaque',
        ]) {
          out[ground] = ratio([resolve(ground)], ink)
        }

        for (const [name, hex] of list) {
          root.style.setProperty('--accent-system', hex)
          for (const ground of ['--bg-content', '--bg-menu-opaque']) {
            out[`${name} selection on ${ground}`] = ratio(
              [resolve(ground), resolve('--fill-selected')],
              ink,
            )
          }
        }

        probe.remove()
        return out
      },
      [theme, accents] as const,
    )

    const worst = Object.entries(measured).sort((a, b) => a[1] - b[1])[0]
    console.log(`${theme}, tightest: ${worst?.[0] ?? ''} ${worst?.[1].toFixed(2) ?? ''}:1`)

    for (const [ground, ratio] of Object.entries(measured)) {
      expect(ratio, `${theme}: --label-2 on ${ground}`).toBeGreaterThanOrEqual(FLOOR)
    }
  })
}

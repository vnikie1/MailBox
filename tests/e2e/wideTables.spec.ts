import { expect, test, type Page } from '@playwright/test'

/**
 * Tables of figures in a message. `src/features/reader/wideTables.ts`.
 *
 * Measured in a real frame, as messageStylesheet.spec.ts does and for its reasons: jsdom has no
 * layout, and whether a figure is broken across two lines is nothing but layout.
 */

const row = (cells: string[], tag = 'td') =>
  `<tr>${cells.map((cell) => `<${tag}>${cell}</${tag}>`).join('')}</tr>`

const figures = (columns: number) => {
  const cells = Array.from({ length: columns }, (_, index) => `${String(10960 + index)}.00`)
  return `<table cellpadding="8">${row(cells)}${row(cells)}${row(cells)}</table>`
}

/** Lays the message out at 600px, fits its tables, and says how the first one came out. */
async function fitted(page: Page, html: string) {
  await page.goto('/dev/gallery')

  return page.evaluate(async (message) => {
    const builder = '/src/features/reader/frameDocument.ts'
    const fitter = '/src/features/reader/wideTables.ts'
    const { frameDocument } = (await import(/* @vite-ignore */ builder)) as {
      frameDocument: (html: string, plainText: boolean, css: string) => string
    }
    const { fitWideTables } = (await import(/* @vite-ignore */ fitter)) as {
      fitWideTables: (doc: Document) => void
    }

    const element = document.createElement('iframe')
    element.setAttribute('sandbox', 'allow-same-origin')
    element.style.cssText = 'width:600px;height:400px;border:0'
    const loaded = new Promise((resolve) => {
      element.addEventListener('load', resolve, { once: true })
    })
    element.srcdoc = frameDocument(message, false, '')
    document.body.append(element)
    await loaded

    const doc = element.contentDocument
    if (doc === null) throw new Error('no document in the frame')
    fitWideTables(doc)

    // How many lines the first cell's text takes: one rectangle for each.
    const range = doc.createRange()
    const cell = doc.querySelector('td')
    if (cell === null) throw new Error('no cell')
    range.selectNodeContents(cell)

    const box = doc.querySelector('.halcyon-scroll')
    const result = {
      lines: range.getClientRects().length,
      boxed: box !== null,
      scrolls: box !== null && box.scrollWidth > box.clientWidth,
      page: doc.documentElement.scrollWidth,
    }
    element.remove()
    return result
  }, html)
}

test('a wide table keeps its figures whole and scrolls in its own box', async ({ page }) => {
  expect(await fitted(page, figures(14))).toEqual({
    lines: 1,
    boxed: true,
    scrolls: true,
    // The message itself stays the width of the frame.
    page: 600,
  })
})

test('a table that fits is not put in a box', async ({ page }) => {
  expect(await fitted(page, figures(5))).toMatchObject({ lines: 1, boxed: false })
})

test('a short word is not broken in a table of a few columns', async ({ page }) => {
  // From a real report: the last column's word fitted easily, and was split all the same, because
  // the column beside it had a long one and nothing said a word had a least width.
  const cells = ['upgraded', 'ghcr.io/example/immich-machine-learning:release', '73915f07e1']
  const table = `<table width="100%"><tr>${cells.map((c) => `<td style="padding:14px">${c}</td>`).join('')}</tr></table>`
  expect(await fitted(page, table)).toMatchObject({ lines: 1, boxed: false, page: 600 })
})

test('a wide table inside a layout never makes the message wider', async ({ page }) => {
  // It fits its own cell, because the cell grows with it. The message is what must not.
  const nested = `<table width="100%"><tr><td>${figures(14)}</td></tr></table>`
  expect(await fitted(page, nested)).toMatchObject({ page: 600 })
})

test('a layout table still breaks a long link instead of growing', async ({ page }) => {
  // The mail the frame's break-anywhere rule is for. Two columns, so not a table of figures.
  const link = `https://example.com/${'a'.repeat(300)}`
  const layout = `<table><tr><td>${link}</td><td>Track it</td></tr></table>`
  expect(await fitted(page, layout)).toMatchObject({ boxed: false, page: 600 })
})

test('a row of icons in a newsletter is a layout, however many columns', async ({ page }) => {
  const cell = '<img alt="" width="20" height="20" src="data:,">'
  const icons = `<table><tr>${`<td>${cell}${'x'.repeat(40)}</td>`.repeat(8)}</tr></table>`
  expect(await fitted(page, icons)).toMatchObject({ boxed: false })
})

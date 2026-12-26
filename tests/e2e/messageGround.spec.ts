import { expect, test, type Page } from '@playwright/test'

/**
 * The colour of the paper round a message that brings its own. `src/features/reader/messageGround.ts`.
 *
 * In a real frame, for the reasons messageStylesheet.spec.ts gives: the question is how wide things
 * are and what colour they came out, and jsdom knows neither.
 */
async function groundOf(page: Page, html: string, css = ''): Promise<string | null> {
  await page.goto('/dev/gallery')

  return page.evaluate(
    async ([message, sheet]) => {
      const builder = '/src/features/reader/frameDocument.ts'
      const finder = '/src/features/reader/messageGround.ts'
      const { frameDocument } = (await import(/* @vite-ignore */ builder)) as {
        frameDocument: (html: string, plainText: boolean, css: string) => string
      }
      const { messageGround } = (await import(/* @vite-ignore */ finder)) as {
        messageGround: (doc: Document) => string | null
      }

      const element = document.createElement('iframe')
      element.setAttribute('sandbox', 'allow-same-origin')
      element.style.cssText = 'width:800px;height:400px;border:0'
      const loaded = new Promise((resolve) => {
        element.addEventListener('load', resolve, { once: true })
      })
      element.srcdoc = frameDocument(message, false, sheet)
      document.body.append(element)
      await loaded

      const doc = element.contentDocument
      if (doc === null) throw new Error('no document in the frame')
      const ground = messageGround(doc)
      element.remove()
      return ground
    },
    [html, css] as const,
  )
}

const NIGHT = 'rgb(11, 16, 32)'
const card = '<table width="600" align="center"><tr><td style="color:#fff">Hello</td></tr></table>'

test('finds the ground of a newsletter wrapped in one coloured block', async ({ page }) => {
  expect(await groundOf(page, `<div style="background:#0b1020">${card}</div>`)).toBe(NIGHT)
})

test('finds it through wrappers that have no colour, and in a table', async ({ page }) => {
  const table = `<table width="100%" bgcolor="#0b1020"><tr><td>${card}</td></tr></table>`
  expect(await groundOf(page, `<div><center>${table}</center></div>`)).toBe(NIGHT)
})

test('takes the page colour a stylesheet gives', async ({ page }) => {
  expect(await groundOf(page, '<p>Hello</p>', 'body{background:#0b1020}')).toBe(NIGHT)
})

test('leaves the paper white when anything is written outside the block', async ({ page }) => {
  // Dark small print under a dark newsletter: coloured, the paper would swallow it.
  const block = `<div style="background:#0b1020">${card}</div>`
  expect(await groundOf(page, `${block}<p>Unsubscribe</p>`)).toBeNull()
  expect(await groundOf(page, `${block}Unsubscribe`)).toBeNull()
})

test('leaves it white round a card that is not the full width', async ({ page }) => {
  expect(
    await groundOf(page, '<div style="background:#0b1020;width:500px;color:#fff">Hello</div>'),
  ).toBeNull()
})

test('leaves an ordinary letter alone', async ({ page }) => {
  expect(await groundOf(page, '<p>Hello,</p><p>See you on Thursday.</p>')).toBeNull()
})

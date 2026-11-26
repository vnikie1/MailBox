/**
 * The pictures in the Gmail guides, as image files for the website.
 *
 * The assistant draws Google's screens itself (`src/features/accounts/GuidePictures.tsx`), with
 * the thing to press marked. The site's "Adding a Gmail account" page shows the same pictures
 * beside the same steps, and a page with no scripts needs them as files. This makes the files
 * from the drawings, so that the two cannot drift: redraw one in the app, run this, and the
 * site has it too.
 *
 * ## How
 *
 * The browser build, not the real app: the pictures are plain markup, and a browser can be told
 * its colour scheme and its pixel density, which the app's window cannot. It walks the account
 * assistant through both guides and photographs each picture as it comes up, in light and in
 * dark, at twice the size it is shown. It also takes the two steps themselves, whole, so that
 * the page can show what Halcyon looks like at the moment it is talking about.
 *
 * Nothing in the pictures is anybody's: the address typed is the one from the tests, and no
 * step it photographs shows it.
 *
 * ## Running it
 *
 * With the browser build serving, from the repository root:
 *
 *   npm run dev
 *   node tools/guide-pictures.cjs <folder to write into>
 *
 * The folder is the `img` folder of a checkout of the site (`vnikie1/halcyon-mail`). Commit
 * what changes there.
 */
const fs = require('node:fs')
const path = require('node:path')

const { chromium } = require('playwright')

const BASE = process.env.HALCYON_DEV_URL ?? 'http://localhost:1420'
const out = process.argv[2]

if (!out) {
  console.error('usage: node tools/guide-pictures.cjs <folder to write into>')
  process.exit(2)
}

/** `googleAppPasswordCreate` to `google-app-password-create`. */
function fileName(picture) {
  return picture.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)
}

/** Photographs the picture on the screen showing, and returns which one it was. */
async function shootPicture(dialog, theme) {
  const frame = dialog.locator('[data-picture]')
  if ((await frame.count()) === 0) return null

  const picture = await frame.getAttribute('data-picture')
  await frame.screenshot({ path: path.join(out, `${fileName(picture)}-${theme}.png`) })
  return picture
}

async function shootSheet(dialog, name, theme) {
  await dialog.screenshot({ path: path.join(out, `${name}-${theme}.png`) })
}

async function run(browser, theme) {
  const page = await browser.newPage({
    viewport: { width: 1100, height: 900 },
    deviceScaleFactor: 2,
    colorScheme: theme,
  })
  const made = []

  // The build that ships: its own sign-in application, so the warning has a guide.
  await page.goto(`${BASE}/?settings=1&pane=accounts&builtin-clients=google`)
  await page.getByRole('button', { name: 'Add Account' }).click()
  await page.getByRole('radio', { name: /Google/ }).click()

  const dialog = page.getByRole('dialog').last()
  await dialog.getByRole('button', { name: 'Continue' }).click()
  await dialog.getByLabel('Email Address').fill('ada@gmail.com')
  await dialog.getByRole('button', { name: 'Continue' }).click()
  await dialog.getByRole('heading', { name: /Before You Sign In/ }).waitFor()

  // Each screen of the warning, until the button stops being Next.
  for (;;) {
    await page.waitForTimeout(250)
    const picture = await shootPicture(dialog, theme)
    if (picture !== null) made.push(picture)
    // The warning itself is the screen worth showing whole.
    if (picture === 'googleWarning') await shootSheet(dialog, 'halcyon-before-you-sign-in', theme)

    const next = dialog.getByRole('button', { name: 'Next', exact: true })
    if ((await next.count()) === 0) break
    await next.click()
  }

  // Each screen of the app password, the last of which is the box.
  await dialog.getByRole('button', { name: 'Use an App Password Instead' }).click()
  await dialog.getByRole('heading', { name: 'Sign In with an App Password' }).waitFor()

  for (;;) {
    await page.waitForTimeout(250)
    const picture = await shootPicture(dialog, theme)
    if (picture !== null) made.push(picture)

    const next = dialog.getByRole('button', { name: 'Next', exact: true })
    if ((await next.count()) === 0) break
    await next.click()
  }
  await shootSheet(dialog, 'halcyon-app-password', theme)

  await page.close()
  return made
}

async function main() {
  fs.mkdirSync(out, { recursive: true })

  const browser = await chromium.launch()
  try {
    for (const theme of ['light', 'dark']) {
      const made = await run(browser, theme)
      console.log(`${theme}: ${String(made.length)} pictures (${made.join(', ')}) and 2 steps`)
    }
  } finally {
    await browser.close()
  }
}

main().catch((error) => {
  console.error(error instanceof Error ? error.message : String(error))
  process.exitCode = 1
})

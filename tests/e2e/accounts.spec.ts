import { expect, test, type Page } from '@playwright/test'

/**
 * The account assistant and the accounts pane, driven end to end.
 *
 * These exist partly because the visual baselines cannot be trusted to catch this:
 * `maxDiffPixelRatio: 0.002` allows about 2,500 differing pixels on a 1400×900 frame, and a
 * whole 28px control fits inside that. Adding the Settings button to the sidebar header did
 * not fail a single baseline. Chrome that matters gets an assertion, not a screenshot.
 *
 * Everything here runs against `src/mock/browserStore.ts`, which answers the provider table
 * and the known-domain lookups for real and refuses the two commands a browser genuinely
 * cannot serve — writing to Credential Manager and opening a TLS socket to port 993.
 */

/**
 * Opens Settings on the Accounts pane.
 *
 * Since Phase 11 the sidebar button opens a **window**, not a sheet — in the browser that is a
 * second tab, so the button's job is now tested once, in settings.spec.ts, and everything else
 * navigates straight to the pane. Going through the button in every test here would mean
 * juggling two pages for no extra coverage.
 */
async function openSettings(page: Page) {
  await page.goto('/?settings=1&pane=accounts')
  // Level 1: the pane's own title. 'Mail accounts' is the section heading under it, and an
  // unqualified name match finds both.
  await expect(page.getByRole('heading', { level: 1, name: 'Accounts' })).toBeVisible()
}

test.describe('accounts settings', () => {
  test('opens from the sidebar and lists every account', async ({ page }) => {
    await openSettings(page)

    // The three seeded accounts, by address rather than by row count — a count passes
    // just as well when the list renders the same account three times.
    await expect(page.getByText('vishal@northgate.example')).toBeVisible()
    await expect(page.getByText('vishal@icloud.example')).toBeVisible()
    await expect(page.getByText('vishal.singh@gmail.example')).toBeVisible()
  })

  test('reorders accounts, and the first cannot move up', async ({ page }) => {
    await openSettings(page)

    const first = page.getByRole('button', { name: /^Move .* up$/ }).first()
    await expect(first).toBeDisabled()

    await page
      .getByRole('button', { name: /^Move .* down$/ })
      .first()
      .click()

    // The whole order, asserted with a retrying matcher rather than a one-shot
    // `allTextContents()`. The reorder round-trips through the store and an invalidation,
    // so a plain read races the refetch — which it lost about two runs in three.
    await expect(page.locator('li').getByText(/@.*\.example$/)).toHaveText([
      'vishal@icloud.example',
      'vishal@northgate.example',
      'vishal.singh@gmail.example',
    ])
  })

  test('says what removing an account actually does before doing it', async ({ page }) => {
    // "Remove account" on its own does not tell anyone their downloaded mail is about to
    // be deleted, and it is not recoverable from here.
    await openSettings(page)

    await page
      .getByRole('button', { name: /^Remove / })
      .first()
      .click()

    const dialog = page.getByRole('dialog').last()
    await expect(dialog).toContainText('deleted from this computer')
    await expect(dialog).toContainText('Credential Manager')
    await expect(dialog).toContainText('Nothing is deleted from the mail server')
  })
})

test.describe('the account assistant', () => {
  async function openAssistant(page: Page) {
    await openSettings(page)
    await page.getByRole('button', { name: 'Add Account' }).click()
    await expect(
      page.getByRole('heading', { name: /Choose a Mail Account Provider/ }),
    ).toBeVisible()
  }

  test('offers every provider, Yahoo included', async ({ page }) => {
    await openAssistant(page)

    for (const name of ['Google', 'Microsoft', 'iCloud', 'Yahoo', 'Other Mail Account']) {
      await expect(page.getByRole('radio', { name: new RegExp(name) })).toBeVisible()
    }
  })

  test('cannot continue until a provider is chosen', async ({ page }) => {
    await openAssistant(page)

    const dialog = page.getByRole('dialog').last()
    await expect(dialog.getByRole('button', { name: 'Continue' })).toBeDisabled()

    await page.getByRole('radio', { name: /iCloud/ }).click()
    await expect(dialog.getByRole('button', { name: 'Continue' })).toBeEnabled()
  })

  test('tells an iCloud user they need an app-specific password, with a way to get one', async ({
    page,
  }) => {
    // docs/05 §4 calls this the single most common support issue for third-party clients.
    await openAssistant(page)
    await page.getByRole('radio', { name: /iCloud/ }).click()

    const dialog = page.getByRole('dialog').last()
    await expect(dialog).toContainText('app-specific password')
    await expect(dialog).toContainText('two-factor authentication')
    await expect(dialog.getByRole('button', { name: /Open in browser/ })).toBeVisible()
  })

  test('tells a Yahoo user about app passwords, not about iCloud', async ({ page }) => {
    await openAssistant(page)
    await page.getByRole('radio', { name: /Yahoo/ }).click()

    const dialog = page.getByRole('dialog').last()
    await expect(dialog).toContainText('app password')
    await expect(dialog).toContainText('Account Security')
    await expect(dialog).not.toContainText('appleid.apple.com')
  })

  test('blocks Google until a sign-in application is registered, and says so on the tile', async ({
    page,
  }) => {
    // Nothing is compiled in (docs/05 §2, bring your own OAuth client), so on a fresh
    // install Google cannot sign anyone in. Letting the user continue would open a browser
    // onto a Google error page, which reads as the app being broken rather than
    // unconfigured.
    await openAssistant(page)
    await page.getByRole('radio', { name: /Google/ }).click()

    const dialog = page.getByRole('dialog').last()
    await expect(dialog).toContainText('Needs setting up in Settings first')
    await expect(dialog.getByRole('button', { name: 'Continue' })).toBeDisabled()
  })

  test('offers no password box once a sign-in application is registered', async ({ page }) => {
    // A password field here would invite the user to type their Google password into an
    // app that must never see it. docs/05 §2.
    await openSettings(page)

    await page.getByLabel('Google client ID').fill('1234.apps.googleusercontent.com')
    await page.getByRole('button', { name: 'Save' }).first().click()

    await page.getByRole('button', { name: 'Add Account' }).click()
    await page.getByRole('radio', { name: /Google/ }).click()

    const dialog = page.getByRole('dialog').last()
    // Scoped to the Google tile — Microsoft still has no client, and correctly still warns.
    await expect(page.getByRole('radio', { name: /Google/ })).not.toContainText('Needs setting up')
    await dialog.getByRole('button', { name: 'Continue' }).click()

    await expect(dialog.getByLabel('Email Address')).toBeVisible()
    await expect(dialog.getByLabel(/password/i)).toHaveCount(0)
    await expect(dialog).toContainText('never sees your Google password')
  })

  test('offers Google an app password, with no server form and no way to mistake it', async ({
    page,
  }) => {
    // docs/05 §2's third mitigation. Google caps an unverified application at a hundred users,
    // and every Gmail address used to be sent to that sign-in with no other way in.
    await openSettings(page)

    await page.getByLabel('Google client ID').fill('1234.apps.googleusercontent.com')
    await page.getByRole('button', { name: 'Save' }).first().click()

    await page.getByRole('button', { name: 'Add Account' }).click()
    await page.getByRole('radio', { name: /Google/ }).click()

    const dialog = page.getByRole('dialog').last()
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await dialog.getByRole('button', { name: 'Use an App Password Instead' }).click()

    // Still their Google account. The password is not asked for yet: it has a step of its own.
    await expect(dialog.getByRole('heading', { name: 'Add Your Google Account' })).toBeVisible()
    await expect(dialog.getByLabel(/password/i)).toHaveCount(0)

    // A Gmail address is what the lookup switches to the browser sign-in. Not from here.
    await dialog.getByLabel('Email Address').fill('ada@gmail.com')
    await page.waitForTimeout(700)
    await dialog.getByRole('button', { name: 'Continue' }).click()

    // How to make one, a screen at a time, each with a picture of Google's page and a door to
    // it, and told first which password this is not.
    await expect(
      dialog.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeVisible()
    await expect(dialog).toContainText('not your Google password')

    await expect(dialog).toContainText('Step 1 of 4')
    await expect(dialog).toContainText('Turn on 2-Step Verification for your Google account')
    await expect(dialog.locator('[data-picture="googleTwoStep"]')).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'Open 2-Step Verification' })).toBeVisible()
    await expect(dialog.getByLabel('App Password', { exact: true })).toHaveCount(0)

    await dialog.getByRole('button', { name: 'Next' }).click()
    await expect(dialog).toContainText('Step 2 of 4')
    await expect(dialog.locator('[data-picture="googleAppPasswordCreate"]')).toContainText('Create')
    await expect(dialog.getByRole('button', { name: 'Open App Passwords' })).toBeVisible()
    // What it means when Google has no such page, on the screen about that page.
    await expect(dialog).toContainText('Advanced Protection')

    await dialog.getByRole('button', { name: 'Next' }).click()
    await expect(dialog).toContainText('Step 3 of 4')
    await expect(dialog.locator('[data-picture="googleAppPasswordShown"]')).toContainText(
      'abcd efgh ijkl mnop',
    )

    // The last screen is the box. Straight from it to the test: Google's servers are not a
    // question to ask anyone.
    await dialog.getByRole('button', { name: 'Next' }).click()
    await expect(dialog).toContainText('Step 4 of 4')
    await expect(dialog.locator('[data-picture]')).toHaveCount(0)
    await dialog.getByLabel('App Password', { exact: true }).fill('abcd efgh ijkl mnop')
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await expect(dialog.getByRole('heading', { name: 'Could Not Connect' })).toBeVisible()
    await expect(dialog.getByText('Incoming (IMAP)')).toHaveCount(0)

    // Back to the box, not to the first picture, with what was typed still in it.
    await dialog.getByRole('button', { name: 'Try Again' }).click()
    await expect(dialog.getByLabel('App Password', { exact: true })).toHaveValue(
      'abcd efgh ijkl mnop',
    )

    // And back again to the browser sign-in, which has no password box.
    await dialog.getByRole('button', { name: 'Sign In with Google Instead' }).click()
    await expect(dialog.getByLabel(/password/i)).toHaveCount(0)
    await expect(dialog).toContainText('never sees your Google password')
  })

  test('gives a build with no sign-in application the app password as a way in', async ({
    page,
  }) => {
    // Continue is disabled for Google until an application is registered, so the address step
    // cannot be reached. An app password needs no application, and this is where it is offered.
    await openAssistant(page)
    await page.getByRole('radio', { name: /Google/ }).click()

    const dialog = page.getByRole('dialog').last()
    await expect(dialog.getByRole('button', { name: 'Continue' })).toBeDisabled()
    await dialog.getByRole('button', { name: 'Use an App Password Instead' }).click()

    await dialog.getByLabel('Email Address').fill('ada@gmail.com')
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await expect(dialog).toContainText('Step 1 of 4')
    await expect(dialog.getByRole('button', { name: 'Sign In with Google Instead' })).toHaveCount(0)

    // Somebody who already has one need not be shown how to make it.
    await dialog.getByRole('button', { name: 'I Already Have One' }).click()
    await expect(dialog.getByLabel('App Password', { exact: true })).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'I Already Have One' })).toHaveCount(0)

    // Microsoft has no such route: basic authentication is switched off there. Back through
    // the guide's screens to the address, and from the address to the tiles.
    for (let screen = 4; screen >= 1; screen -= 1) {
      await dialog.getByRole('button', { name: 'Back' }).click()
    }
    await expect(dialog.getByLabel('Email Address')).toHaveValue('ada@gmail.com')
    await dialog.getByRole('button', { name: 'Back' }).click()
    await page.getByRole('radio', { name: /Microsoft/ }).click()
    await expect(dialog.getByRole('button', { name: 'Use an App Password Instead' })).toHaveCount(0)
  })

  test('shows what Google will show before the browser opens, in the build that ships', async ({
    page,
  }) => {
    // The build that ships carries its own sign-in application, which Google has not verified
    // and, the assessment having been declined on 2026-11-26, never will. So every browser
    // sign-in meets "Google hasn't verified this app", with the way past it behind a link
    // marked "unsafe". Shown first, a screen at a time with the thing to press marked, it is
    // four pictures. Met cold, it is a reason to leave.
    await page.goto('/?settings=1&pane=accounts&builtin-clients=google')
    await page.getByRole('button', { name: 'Add Account' }).click()
    await page.getByRole('radio', { name: /Google/ }).click()

    const dialog = page.getByRole('dialog').last()
    await dialog.getByRole('button', { name: 'Continue' }).click()

    // The address step leaves the choice of route to the step that explains it.
    await expect(dialog.getByRole('button', { name: 'Use an App Password Instead' })).toHaveCount(0)
    await dialog.getByLabel('Email Address').fill('ada@gmail.com')
    await dialog.getByRole('button', { name: 'Continue' }).click()

    await expect(
      dialog.getByRole('heading', { name: 'Before You Sign In to Google' }),
    ).toBeVisible()
    await expect(dialog).toContainText("shows a warning: “Google hasn't verified this app”")
    await expect(dialog).toContainText('That is expected')

    // Google's four screens, in the order they come, each with what to press.
    const screens = [
      { picture: 'googleAccount', says: 'accounts.google.com', drawn: 'Choose an account' },
      { picture: 'googleWarning', says: 'Click Advanced', drawn: 'BACK TO SAFETY' },
      { picture: 'googleAdvanced', says: 'Go to Halcyon (unsafe)', drawn: 'Hide Advanced' },
      { picture: 'googleConsent', says: 'Click Continue', drawn: 'email from Gmail' },
    ]

    for (const [index, screen] of screens.entries()) {
      await expect(dialog).toContainText(`Step ${String(index + 1)} of 4`)
      await expect(dialog).toContainText(screen.says)
      await expect(dialog.locator(`[data-picture="${screen.picture}"]`)).toContainText(screen.drawn)
      // The way in with no warning, and the page of instructions, on every one of them.
      await expect(
        dialog.getByRole('button', { name: 'Use an App Password Instead' }),
      ).toBeVisible()
      await expect(dialog.getByRole('button', { name: 'Full Instructions' })).toBeVisible()

      if (index < screens.length - 1) {
        // Not yet: the browser opens after the last screen and not before.
        await expect(dialog.getByRole('button', { name: 'Continue to Google' })).toHaveCount(0)
        await dialog.getByRole('button', { name: 'Next' }).click()
      }
    }

    // The one Continue that leaves the app says where it goes.
    await expect(dialog.getByRole('button', { name: 'Continue to Google' })).toBeEnabled()

    // The other way in starts at its own beginning. The way back from it comes here, not to
    // the browser, and to the last screen, since the pictures have been seen.
    await dialog.getByRole('button', { name: 'Use an App Password Instead' }).click()
    await expect(
      dialog.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeVisible()
    await expect(dialog).toContainText('Step 1 of 4')
    await dialog.getByRole('button', { name: 'Sign In with Google Instead' }).click()
    await expect(
      dialog.getByRole('heading', { name: 'Before You Sign In to Google' }),
    ).toBeVisible()
    await expect(dialog).toContainText('Step 4 of 4')

    // Back turns the pages the other way, and then is the address, with what was typed.
    for (let screen = 4; screen >= 1; screen -= 1) {
      await dialog.getByRole('button', { name: 'Back' }).click()
    }
    await expect(dialog.getByLabel('Email Address')).toHaveValue('ada@gmail.com')
  })

  test('offers Google the app password first once the switch is thrown', async ({ page }) => {
    // `GOOGLE_OFFERS_FIRST` in the core: the position that ships when Google's count of people
    // signed in through the browser nears its cap of a hundred. Walked here so that it is not
    // met for the first time by the people it ships to.
    await page.goto('/?settings=1&pane=accounts&builtin-clients=google&app-password-first=1')
    await page.getByRole('button', { name: 'Add Account' }).click()
    await page.getByRole('radio', { name: /Google/ }).click()

    const dialog = page.getByRole('dialog').last()
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await expect(dialog).toContainText('shows how to make an app password')
    await dialog.getByLabel('Email Address').fill('ada@gmail.com')
    await dialog.getByRole('button', { name: 'Continue' }).click()

    await expect(
      dialog.getByRole('heading', { name: 'Sign In with an App Password' }),
    ).toBeVisible()
    await expect(dialog).toContainText('Step 1 of 4')

    // The browser sign-in is second, not gone, and still behind its warning, from the start.
    await dialog.getByRole('button', { name: 'Sign In with Google Instead' }).click()
    await expect(
      dialog.getByRole('heading', { name: 'Before You Sign In to Google' }),
    ).toBeVisible()
    await expect(dialog).toContainText('Step 1 of 4')
    await expect(dialog.getByRole('button', { name: 'Next' })).toBeEnabled()
  })

  test('asks an Other account for its servers, and a known provider for none', async ({ page }) => {
    await openAssistant(page)
    await page.getByRole('radio', { name: /Other Mail Account/ }).click()

    const dialog = page.getByRole('dialog').last()
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await dialog.getByLabel('Email Address').fill('ada@example.test')
    await dialog.getByLabel('Password').fill('correct-horse')
    await dialog.getByRole('button', { name: 'Continue' }).click()

    await expect(dialog.getByText('Incoming (IMAP)')).toBeVisible()
    await expect(dialog.getByText('Outgoing (SMTP)')).toBeVisible()
    // Prefilled with the conventional ports rather than left blank.
    await expect(dialog.getByLabel('Port').first()).toHaveValue('993')
  })

  test('rejects an address that is not one', async ({ page }) => {
    await openAssistant(page)
    await page.getByRole('radio', { name: /iCloud/ }).click()

    const dialog = page.getByRole('dialog').last()
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await dialog.getByLabel('Email Address').fill('not-an-address')

    await expect(dialog).toContainText('does not look like an email address')
    await expect(dialog.getByRole('button', { name: 'Continue' })).toBeDisabled()
  })

  test('says plainly that a browser cannot test a mail connection', async ({ page }) => {
    // Standing rule 18 — the browser path refuses rather than returning a shape that looks
    // like success. This asserts the refusal is legible, not that it is absent.
    await openAssistant(page)
    await page.getByRole('radio', { name: /iCloud/ }).click()

    const dialog = page.getByRole('dialog').last()
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await dialog.getByLabel('Email Address').fill('ada@icloud.com')
    await dialog.getByLabel('App Password').fill('abcd-efgh-ijkl-mnop')
    await dialog.getByRole('button', { name: 'Continue' }).click()

    await expect(dialog.getByRole('heading', { name: 'Could Not Connect' })).toBeVisible()
    await expect(dialog).toContainText('cannot open a mail connection')

    // Every step is listed rather than the report stopping at the failure.
    await expect(dialog.getByText('Open Inbox')).toBeVisible()
    await expect(dialog.getByRole('heading', { name: 'Outgoing mail' })).toBeVisible()
  })
})

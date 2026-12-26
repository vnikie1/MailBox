import { expect, test, type Page } from '@playwright/test'

/** The command palette. docs/08 §7. */

async function open(page: Page) {
  await page.goto('/')
  await expect(page.getByRole('option').first()).toBeVisible()
  // Focus in the list, so Ctrl+K is pressed from where it will be.
  await page.getByRole('option').nth(1).click()
  await page.keyboard.press('Control+k')
  await expect(page.getByRole('combobox', { name: 'Command or mailbox' })).toBeFocused()
}

const rows = (page: Page) => page.getByRole('listbox', { name: 'Commands' }).getByRole('option')

test('goes to a mailbox by name', async ({ page }) => {
  await open(page)
  await page.keyboard.type('trav')

  await expect(rows(page).first()).toContainText('Travel')
  await page.keyboard.press('Enter')

  await expect(page.getByRole('dialog')).toBeHidden()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Travel')
})

test('runs an action, and shows its shortcut', async ({ page }) => {
  await open(page)
  await page.keyboard.type('keyboard')

  await expect(rows(page).first()).toContainText('F1')
  await page.keyboard.press('Enter')
  await expect(page.getByRole('dialog', { name: 'Keyboard Shortcuts' })).toBeVisible()
})

test('Enter on nothing does nothing', async ({ page }) => {
  await open(page)
  await page.keyboard.type('zzzz')

  await expect(page.getByText('Nothing matches that.')).toBeVisible()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('dialog')).toBeVisible()
})

test('the arrows move the row the field points at, and wrap', async ({ page }) => {
  await open(page)
  const field = page.getByRole('combobox', { name: 'Command or mailbox' })
  const first = await field.getAttribute('aria-activedescendant')

  await page.keyboard.press('ArrowUp')
  const last = rows(page).last()
  await expect(last).toHaveAttribute('aria-selected', 'true')
  await expect(last).toBeInViewport()

  await page.keyboard.press('ArrowDown')
  await expect(field).toHaveAttribute('aria-activedescendant', first ?? '')
})

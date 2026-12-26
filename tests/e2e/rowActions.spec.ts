import { expect, test, type Page } from '@playwright/test'

/**
 * The quick actions on a message row. docs/08 §6.
 *
 * Found by title: they are hidden from the accessibility tree, because each has a shortcut that
 * acts on the selection and a listbox option may not contain buttons.
 */

async function ready(page: Page) {
  await page.goto('/')
  await expect(page.getByRole('option').first()).toBeVisible()
}

test('appear under the pointer without moving anything in the row', async ({ page }) => {
  await ready(page)
  const row = page.getByRole('option').nth(2)
  const subject = row.locator('span').filter({ hasText: /\w/ }).last()
  const before = await subject.boundingBox()

  await expect(page.getByTitle('Archive', { exact: true })).toHaveCount(0)
  await row.hover()
  await expect(page.getByTitle('Archive', { exact: true })).toBeVisible()

  expect(await subject.boundingBox()).toEqual(before)
})

test('act on that row, and leave the selection alone', async ({ page }) => {
  await ready(page)
  await page.getByRole('option').first().click()
  const selected = await page.locator('[role="option"][aria-selected="true"]').getAttribute('id')

  const row = page.getByRole('option').nth(3)
  const id = await row.getAttribute('id')
  await row.hover()
  await page.getByTitle('Move to Trash').click()

  await expect(page.locator(`[id="${id ?? ''}"]`)).toHaveCount(0)
  await expect(page.locator('[role="option"][aria-selected="true"]')).toHaveAttribute(
    'id',
    selected ?? '',
  )

  // And the keyboard is still in the list.
  await expect(page.getByRole('listbox', { name: 'Messages' })).toBeFocused()
})

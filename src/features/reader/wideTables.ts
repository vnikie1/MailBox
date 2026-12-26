/**
 * Keeps the words in a message's tables whole.
 *
 * The frame lets any word break anywhere, which is what keeps one long URL from forcing a whole
 * message sideways. In a table it does harm: a cell that may break anywhere has a least width of
 * one letter, so a table was always "able" to fit, and a figure came out as `1096.0` over `0`, or
 * a status as `upgrade` over `d`. The widest were meant to scroll instead — docs/03 §6.7 — and
 * never did, because the class that said so went on the `<table>`, and `overflow` does nothing on
 * a table box.
 *
 * So every table is tried with its words whole. One that still fits stays that way. One that does
 * not either gets a box of its own to scroll in, if it is a table of figures, or goes back to
 * breaking, if it is anything else.
 *
 * ## What is left alone
 *
 * Mail is laid out in tables too, so a table with another table or a picture inside it is not
 * touched. And nothing done here may make the message wider than it was: a table can sit in a
 * cell of a layout and push that out instead, where asking whether it fits its own cell says yes.
 * If the message grew, all of it is undone.
 */

/** From this many columns a table is one of figures, and worth scrolling sideways to read. */
const DATA_COLUMNS = 5

/** The most cells in any of the first few rows, which settle it: there can be 100,000. */
function columnsOf(table: HTMLTableElement): number {
  const rows = table.querySelectorAll<HTMLTableRowElement>('tr:nth-child(-n + 3)')
  return Array.from(rows).reduce((most, row) => Math.max(most, row.cells.length), 0)
}

function fits(table: HTMLTableElement): boolean {
  return table.scrollWidth <= (table.parentElement?.clientWidth ?? Infinity)
}

function box(table: HTMLTableElement): void {
  const scroller = table.ownerDocument.createElement('div')
  scroller.className = 'halcyon-scroll'
  table.replaceWith(scroller)
  scroller.append(table)
}

function restore(table: HTMLTableElement): void {
  table.classList.remove('halcyon-data')
  const parent = table.parentElement
  if (parent?.classList.contains('halcyon-scroll')) parent.replaceWith(table)
}

export function fitWideTables(doc: Document): void {
  const tables = Array.from(doc.querySelectorAll('table')).filter(
    (table) => table.querySelector('table, img') === null && columnsOf(table) > 1,
  )
  if (tables.length === 0) return

  const page = doc.documentElement
  const widest = Math.max(page.scrollWidth, page.clientWidth)

  // All of them at once, then all the reading, then the changes: a newsletter can hold a couple
  // of hundred tables, and taking them one at a time would lay the message out again for each.
  for (const table of tables) table.classList.add('halcyon-data')

  for (const table of tables.filter((each) => !fits(each))) {
    if (columnsOf(table) >= DATA_COLUMNS) box(table)
    else restore(table)
  }

  if (page.scrollWidth > widest) tables.forEach(restore)
}
